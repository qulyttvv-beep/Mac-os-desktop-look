// Neon Dancers, after the music video the user picked: magenta wireframe dancers (a
// decimated scan of a person, human.rs, moving to moves.rs) in worlds of cyan wireframe
// boxes on black. The worlds are the video's own:
//   - a city of loose boxes, near and far, standing and floating;
//   - terraces: stacked floors with a wall of jutting boxes behind each, and a dancer on
//     every cube pedestal;
//   - a long corridor, boxes jutting from both walls and the ceiling, a floor of blocks;
//   - a room walled with cubes, with a grid for a floor;
//   - a shaft of boxes to fall down;
//   - a forest of pillars, a dancer on top of one.
// Which world, how it is laid out, who dances where and how, and the camera (each display
// has its own) are random; the cuts land on the beat when music plays.
//
// Drawing: the bodies are solid black, so they hide what is behind them and their own far
// side; their edges are drawn as lines on top. Boxes are bare edges. A line has a width in
// the world (thick up close, a pixel far away, and fainter still beyond that), then a soft
// bloom. Depth is reversed (1 near, 0 at infinity).
use std::f32::consts::{PI, TAU};

use windows::core::Result;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::audio::{Ears, Snap};
use super::flux::Disp;
use super::gpu::{Post, Tex, G};
use super::human::{self, smooth, v3, Tgt, M3, NJ, UP, V3};
use super::moves::{self, Style};
use super::Music;
use crate::util::Rng;

type M4 = [[f32; 4]; 4];
fn look_at(eye: V3, at: V3, up: V3, roll: f32) -> M4 {
    let z = (at - eye).norm();
    let mut x = z.cross(up);
    if x.len() < 1e-4 {
        x = z.cross(v3(0.0, 0.0, 1.0));
        if x.len() < 1e-4 {
            x = z.cross(v3(1.0, 0.0, 0.0));
        }
    }
    let x = x.norm();
    let y = x.cross(z);
    let (sr, cr) = roll.sin_cos();
    let x2 = x * cr + y * sr;
    let y2 = y * cr - x * sr;
    [[x2.x, y2.x, z.x, 0.0], [x2.y, y2.y, z.y, 0.0], [x2.z, y2.z, z.z, 0.0], [-x2.dot(eye), -y2.dot(eye), -z.dot(eye), 1.0]]
}
/// Perspective with reversed, infinite depth: z = near / view depth.
fn persp(fovy: f32, aspect: f32, near: f32) -> M4 {
    let ys = 1.0 / (fovy * 0.5).tan();
    [[ys / aspect, 0.0, 0.0, 0.0], [0.0, ys, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0], [0.0, 0.0, near, 0.0]]
}
fn mul(a: &M4, b: &M4) -> M4 {
    let mut m = [[0.0; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            m[i][j] = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    m
}

// ------------------------------------------------------------------ GPU side
const HLSL: &str = r#"
cbuffer DCb : register(b0) {
  row_major float4x4 vp;
  float4 cam;    // eye xyz, time
  float4 res;    // viewport w, h, focal length (px), near
  float4 colA;   // box colour, intensity
  float4 colB;   // body colour, intensity
  float4 lw;     // box line width, body line width (px three metres away), thinnest line (px), fog distance
  float4 au;     // box swell, flash, glitter amount, glitter seed
  float4 wave;   // ripple centre x, z, radius, strength
  float4 scr;    // scroll direction, distance scrolled
  float4 scr2;   // scroll wrap length, the eye along the scroll, edges per body, body fill
};
struct Line { float3 a; float id; float3 b; float kind; float3 c; float bright; };
struct SkinV { float3 p; uint bones; float4 w; };
StructuredBuffer<Line> lines : register(t0);
StructuredBuffer<SkinV> verts : register(t1);
StructuredBuffer<uint> tri : register(t2);
StructuredBuffer<uint2> edges : register(t3);
StructuredBuffer<float4> bones : register(t4);

float3 skin(uint vi, uint d) {
  SkinV v = verts[vi];
  float4 h = float4(v.p, 1.0);
  float3 p = 0;
  [unroll] for (uint k = 0; k < 4; k++) {
    float w = v.w[k];
    if (w > 0.0) {
      uint o = d * 64 + ((v.bones >> (8 * k)) & 255) * 3;
      p += w * float3(dot(bones[o], h), dot(bones[o + 1], h), dot(bones[o + 2], h));
    }
  }
  return p;
}

struct LO { float4 pos : SV_Position; float3 col : COLOR0; float4 lc : TEXCOORD0; };
// a line from a to b as a screen quad, W metres wide (never under the thinnest line: a
// thinner one just gets fainter), fading into the fog
LO quad(float3 a, float3 b, uint vid, float W, float3 col) {
  LO o;
  o.pos = float4(-9, -9, 0, 1); o.col = 0; o.lc = 0;
  float4 pa = mul(float4(a, 1), vp), pb = mul(float4(b, 1), vp);
  float n = res.w;
  if (pa.w < n && pb.w < n) return o;
  if (pa.w < n) pa = lerp(pa, pb, (n - pa.w) / (pb.w - pa.w));
  else if (pb.w < n) pb = lerp(pb, pa, (n - pb.w) / (pa.w - pb.w));
  float2 sa = (pa.xy / pa.w * float2(0.5, -0.5) + 0.5) * res.xy;
  float2 sb = (pb.xy / pb.w * float2(0.5, -0.5) + 0.5) * res.xy;
  float2 dv = sb - sa;
  float len = length(dv);
  if (len > 40000.0) return o;
  float2 t = len > 1e-3 ? dv / len : float2(1, 0);
  float2 nr = float2(-t.y, t.x);
  bool endB = (vid & 1) != 0;
  float wd = endB ? pb.w : pa.w;
  // W pixels (at 1080 lines) three metres away, growing gently nearer, thinning farther
  float px = W * pow(3.0 / max(wd, 0.05), 0.45);
  float k = saturate(px / lw.z);
  px = clamp(px, lw.z, W * 2.2);
  float r = px * 0.5 + 0.75;
  float along = endB ? len + r : -r;
  float side = (vid & 2) ? r : -r;
  float2 pp = (endB ? sb : sa) + t * (endB ? r : -r) + nr * side;
  float z = endB ? pb.z / pb.w : pa.z / pa.w;
  o.pos = float4(pp.x / res.x * 2.0 - 1.0, 1.0 - pp.y / res.y * 2.0, z, 1.0);
  o.lc = float4(along, side, len, r);
  o.col = col * k * exp(-wd / lw.w);
  return o;
}
float4 psLine(LO i) : SV_Target {
  float dx = max(-i.lc.x, 0.0) + max(i.lc.x - i.lc.z, 0.0);
  float d = length(float2(dx, i.lc.y));
  float a = saturate(i.lc.w - 0.15 - d);
  return float4(i.col * a, 0.0);
}

LO vsSet(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
  Line L = lines[iid];
  float3 a = L.a, b = L.b;
  if (L.kind > 1.5) {
    // boxes streaming past wrap around the eye
    float along = dot(L.c, scr.xyz);
    float rel = along + scr.w - scr2.y;
    float wrapped = rel - scr2.x * floor(rel / scr2.x + 0.5);
    float3 off = scr.xyz * (scr2.y + wrapped - along);
    a += off; b += off;
  }
  float3 c = L.c;
  float sw = 1.0 + au.x * (0.015 + 0.03 * hash11(L.id * 13.7 + 0.3));
  a = c + (a - c) * sw; b = c + (b - c) * sw;
  float3 mid = (a + b) * 0.5;
  float g = step(0.96, hash11(L.id * 7.31 + au.w * 3.17)) * au.z;
  float rd = length(mid.xz - wave.xy);
  float rx = (rd - wave.z) * 0.7;
  float rw = exp(-rx * rx) * wave.w;
  float k = L.bright * (1.0 + au.y * 0.3 + g * 0.9 + rw * 0.7);
  bool grid = L.kind > 0.5 && L.kind < 1.5;
  return quad(a, b, vid, lw.x * (grid ? 0.55 : 1.0), colA.rgb * colA.w * k);
}

LO vsBodyLine(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
  uint ne = (uint)scr2.z;
  uint d = iid / ne;
  uint2 e = edges[iid - d * ne];
  float3 a = skin(e.x, d), b = skin(e.y, d);
  float4 info = bones[d * 64 + 63];
  // a hair toward the eye, so edges on the skin win against the skin itself
  a += normalize(cam.xyz - a) * (0.006 + 0.0025 * length(cam.xyz - a));
  b += normalize(cam.xyz - b) * (0.006 + 0.0025 * length(cam.xyz - b));
  return quad(a, b, vid, lw.y, colB.rgb * colB.w * info.x);
}

struct BO { float4 pos : SV_Position; float fog : TEXCOORD0; };
BO vsBody(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
  BO o;
  o.pos = mul(float4(skin(tri[vid], iid), 1), vp);
  o.fog = exp(-o.pos.w / lw.w) * bones[iid * 64 + 63].x;
  return o;
}
// black, with the faint glow the lines leave inside a body
float4 psBody(BO i) : SV_Target { return float4(colB.rgb * scr2.w * i.fog, 0.0); }
"#;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Line {
    a: [f32; 3],
    id: f32,
    b: [f32; 3],
    kind: f32, // 0 box edge, 1 floor grid, 2 a box streaming past (wraps)
    c: [f32; 3],
    bright: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SkinV {
    p: [f32; 3],
    bones: u32,
    w: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DCb {
    vp: M4,
    cam: [f32; 4],
    res: [f32; 4],
    col_a: [f32; 4],
    col_b: [f32; 4],
    lw: [f32; 4],
    au: [f32; 4],
    wave: [f32; 4],
    scr: [f32; 4],
    scr2: [f32; 4],
}

const MAX_LINES: usize = 60000;
const MAX_D: usize = 16;
/// The video's colours (linear, before the tone map): cyan boxes, magenta bodies.
const BOX_RGB: [f32; 3] = [0.07, 0.8, 0.52];
const BODY_RGB: [f32; 3] = [0.66, 0.022, 0.8];
/// Line widths in pixels (on 1080 lines) three metres away.
const BOX_W: f32 = 3.0;
const BODY_W: f32 = 2.9;

fn sbuf(g: &G, stride: usize, count: usize, init: Option<&[u8]>) -> Result<(ID3D11Buffer, ID3D11ShaderResourceView)> {
    unsafe {
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: (stride * count) as u32,
            Usage: if init.is_some() { D3D11_USAGE_IMMUTABLE } else { D3D11_USAGE_DYNAMIC },
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: if init.is_some() { 0 } else { D3D11_CPU_ACCESS_WRITE.0 as u32 },
            MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
            StructureByteStride: stride as u32,
        };
        let data = init.map(|d| D3D11_SUBRESOURCE_DATA { pSysMem: d.as_ptr() as _, SysMemPitch: 0, SysMemSlicePitch: 0 });
        let mut b = None;
        g.dev.CreateBuffer(&desc, data.as_ref().map(|d| d as *const _), Some(&mut b))?;
        let b = b.unwrap();
        let mut v = None;
        g.dev.CreateShaderResourceView(&b, None, Some(&mut v))?;
        Ok((b, v.unwrap()))
    }
}
fn bytes<T: Copy>(v: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

fn write<T: Copy>(g: &G, b: &ID3D11Buffer, data: &[T], max: usize) -> usize {
    let n = data.len().min(max);
    unsafe {
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        if g.ctx.Map(b, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m)).is_ok() {
            std::ptr::copy_nonoverlapping(data.as_ptr(), m.pData as *mut T, n);
            g.ctx.Unmap(b, 0);
            return n;
        }
    }
    0
}

// ------------------------------------------------------------------ the worlds
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    City,
    Shelves,
    Corridor,
    Room,
    Shaft,
    Forest,
}
const KINDS: [Kind; 6] = [Kind::City, Kind::Shelves, Kind::Corridor, Kind::Room, Kind::Shaft, Kind::Forest];

struct SetB {
    lines: Vec<Line>,
    id: f32,
}
impl SetB {
    fn line(&mut self, a: V3, b: V3, c: V3, kind: f32, br: f32) {
        self.lines.push(Line { a: a.a(), id: self.id, b: b.a(), kind, c: c.a(), bright: br });
    }
    /// The twelve edges of a box, corners lo and hi.
    fn bx(&mut self, lo: V3, hi: V3, kind: f32, br: f32) {
        self.id += 1.0;
        let c = (lo + hi) * 0.5;
        let p = |i: usize| v3(if i & 1 != 0 { hi.x } else { lo.x }, if i & 2 != 0 { hi.y } else { lo.y }, if i & 4 != 0 { hi.z } else { lo.z });
        for (a, b) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
            self.line(p(a), p(b), c, kind, br);
        }
    }
}

#[derive(Clone, Copy)]
struct Spot {
    p: V3,
    yaw: f32,
}

struct Set {
    kind: Kind,
    lines: Vec<Line>,
    spots: Vec<Spot>,
    /// boxes stream past along this direction (unit), this fast (m/s), wrapping this long
    scroll: Option<(V3, f32, f32)>,
    walk: bool,
    fog: f32,
    tier: f32,
    z0: f32,
}

fn r2(rng: &mut Rng, a: f32) -> f32 {
    rng.range(-a, a)
}

fn make_set(rng: &mut Rng, kind: Kind, nd: usize) -> Set {
    let mut b = SetB { lines: vec![], id: 0.0 };
    let mut set = Set { kind, lines: vec![], spots: vec![], scroll: None, walk: false, fog: 45.0, tier: 0.0, z0: 0.0 };
    match kind {
        Kind::City => {
            // one to three dancers in a clearing, boxes of every size all around; now and
            // then they walk toward us and the boxes stream past
            set.walk = rng.chance(0.35);
            let n = nd.clamp(1, 3);
            for i in 0..n {
                let x = if n == 1 { r2(rng, 0.3) } else { -0.9 + 1.8 * i as f32 / (n - 1) as f32 + r2(rng, 0.2) };
                set.spots.push(Spot { p: v3(x, 0.0, rng.range(-1.6, 0.4)), yaw: r2(rng, 0.25) });
            }
            let kind_l = if set.walk { 2.0 } else { 0.0 };
            let mut placed = 0;
            let mut tries = 0;
            while placed < 125 && tries < 3000 {
                tries += 1;
                let tall = rng.chance(0.15);
                let h = if tall { rng.range(3.5, 9.0) } else { rng.range(0.4, 3.6) };
                let w = rng.range(0.6, 3.8);
                let d = rng.range(0.6, 3.8);
                let x = rng.range(-15.0, 15.0);
                let z = rng.range(-46.0, 14.0);
                let y0 = if rng.chance(0.55) { if rng.chance(0.7) { 0.0 } else { rng.range(0.4, 3.0) } } else { rng.range(-2.5, 9.0) };
                // keep the dancers' space (and in walk mode their whole path) clear
                let near_z = set.walk || (z + d * 0.5 > -3.4 && z - d * 0.5 < 2.8);
                if y0 < 2.5 && near_z && (x.abs() - w * 0.5) < 1.7 {
                    continue;
                }
                b.bx(v3(x - w * 0.5, y0, z - d * 0.5), v3(x + w * 0.5, y0 + h, z + d * 0.5), kind_l, 1.0);
                // now and then a box inside a box, or a stack
                if rng.chance(0.14) {
                    let k = rng.range(0.55, 0.85);
                    b.bx(v3(x - w * 0.5 * k, y0 + h * (1.0 - k) * 0.5, z - d * 0.5 * k), v3(x + w * 0.5 * k, y0 + h * (1.0 + k) * 0.5, z + d * 0.5 * k), kind_l, 0.9);
                } else if rng.chance(0.2) {
                    let w2 = w * rng.range(0.5, 0.9);
                    let d2 = d * rng.range(0.5, 0.9);
                    let h2 = rng.range(0.3, 1.6);
                    b.bx(v3(x - w2 * 0.5, y0 + h, z - d2 * 0.5), v3(x + w2 * 0.5, y0 + h + h2, z + d2 * 0.5), kind_l, 1.0);
                }
                placed += 1;
            }
            if set.walk {
                set.scroll = Some((v3(0.0, 0.0, 1.0), 0.0, 64.0));
            }
            set.fog = 42.0;
        }
        Kind::Shelves => {
            // floors stacked T apart; on each a ledge of low boxes, cube pedestals with a
            // dancer apiece, and behind them a wall of boxes hanging from the floor above
            let t = rng.range(3.6, 4.3);
            set.tier = t;
            let x0 = -34.0;
            let x1 = 34.0;
            let back = -rng.range(1.6, 2.2);
            let mut peds: Vec<V3> = vec![];
            for k in -3..=3 {
                let y0 = k as f32 * t;
                // pedestals first, so the ledge leaves room under them
                let mut x = x0 + rng.range(0.0, 3.0);
                let mut ped_x: Vec<f32> = vec![];
                while x < x1 {
                    if rng.chance(0.8) {
                        ped_x.push(x);
                    }
                    x += rng.range(2.6, 5.4);
                }
                let ph = rng.range(0.95, 1.25);
                for &px in &ped_x {
                    b.bx(v3(px - 0.5, y0, -0.3), v3(px + 0.5, y0 + ph, 0.7), 0.0, 1.0);
                    peds.push(v3(px, y0 + ph, 0.2));
                }
                // the ledge
                let mut x = x0;
                while x < x1 {
                    let w = rng.range(0.5, 2.4);
                    let under = ped_x.iter().any(|&p| p + 0.5 > x && p - 0.5 < x + w);
                    let top = if under { 0.0 } else { rng.range(0.0, 0.34) };
                    let front = rng.range(0.9, 2.6);
                    b.bx(v3(x, y0 - rng.range(0.25, 0.45), back), v3(x + w - 0.04, y0 + top, front), 0.0, 1.0);
                    x += w;
                }
                // the wall: columns of boxes hanging from the floor above, ragged below
                let top = y0 + t - 0.45;
                let bottom = y0 + rng.range(1.15, 1.4);
                let mut x = x0;
                while x < x1 {
                    let w = rng.range(0.25, 1.6);
                    let mut y = top;
                    let n = 1 + rng.pick(4);
                    for _ in 0..n {
                        if y <= bottom + 0.15 {
                            break;
                        }
                        let h = rng.range(0.25, 1.3).min(y - bottom);
                        let depth = rng.range(0.25, 2.1);
                        b.bx(v3(x, y - h, back), v3(x + w - 0.03, y, back + depth), 0.0, 1.0);
                        if rng.chance(0.25) {
                            // a smaller box set into it
                            let i = rng.range(0.1, 0.3);
                            b.bx(v3(x + w * i, y - h * (1.0 - i), back + depth), v3(x + w * (1.0 - i), y - h * i, back + depth + rng.range(0.15, 0.6)), 0.0, 1.0);
                        }
                        y -= h;
                    }
                    x += w;
                }
            }
            // the dancers take the pedestals nearest the middle
            peds.sort_by(|a, b| (a.x.abs() + a.y.abs() * 1.6).partial_cmp(&(b.x.abs() + b.y.abs() * 1.6)).unwrap());
            for p in peds.iter().take(nd.max(6).min(MAX_D)) {
                set.spots.push(Spot { p: *p, yaw: r2(rng, 0.35) });
            }
            set.fog = 55.0;
        }
        Kind::Corridor => {
            let w = rng.range(2.3, 3.0);
            let wall = w + 0.35;
            // the floor: rows of blocks, tops level
            let mut z = 40.0;
            while z > -95.0 {
                let len = rng.range(0.9, 2.3);
                let mut x = -w;
                while x < w - 0.2 {
                    let bw = rng.range(0.55, 1.1).min(w - x);
                    b.bx(v3(x + 0.05, -rng.range(0.22, 0.55), z - len + 0.05), v3(x + bw - 0.05, 0.0, z - 0.05), 0.0, 1.0);
                    x += bw;
                }
                z -= len;
            }
            // boxes jutting from both walls (only a little near the floor) and the ceiling
            for side in [-1.0f32, 1.0] {
                for _ in 0..240 {
                    let y = rng.range(-1.0, 8.5);
                    let sy = rng.range(0.25, 0.9);
                    let sz = rng.range(0.6, 3.6);
                    let z = rng.range(-98.0, 42.0);
                    let jut = if y < 2.7 { rng.range(0.1, 0.45) } else { rng.range(0.3, 1.0) + rng.f().powi(3) * 1.8 };
                    let inner = (wall - jut) * side;
                    let outer = (wall + rng.range(0.4, 2.5)) * side;
                    b.bx(v3(inner.min(outer), y, z - sz * 0.5), v3(inner.max(outer), y + sy, z + sz * 0.5), 0.0, 1.0);
                }
            }
            for _ in 0..70 {
                let x = rng.sign() * rng.range(wall * 0.55, wall + 2.0);
                let z = rng.range(-98.0, 42.0);
                let h = rng.range(0.4, 4.0);
                let sx = rng.range(0.3, 1.5);
                let sz = rng.range(0.3, 1.8);
                let top = rng.range(10.0, 11.5);
                b.bx(v3(x - sx * 0.5, top - h, z - sz * 0.5), v3(x + sx * 0.5, top + 1.0, z + sz * 0.5), 0.0, 1.0);
            }
            let n = nd.clamp(1, 3);
            for i in 0..n {
                let x = if n == 1 { r2(rng, 0.6) } else { -1.1 + 2.2 * i as f32 / (n - 1) as f32 };
                set.spots.push(Spot { p: v3(x - 0.5, 0.0, rng.range(-7.0, -2.0)), yaw: if rng.chance(0.7) { 0.0 } else { PI * 0.5 } });
            }
            set.fog = 38.0;
            set.tier = w;
        }
        Kind::Room => {
            let c = rng.range(0.8, 1.1);
            let nx = (rng.range(5.0, 8.0) / c).round() as i32;
            let ny = (rng.range(7.0, 10.0) / c).round() as i32;
            let z0 = -rng.range(2.6, 3.8);
            let half = nx as f32 * c;
            let top = ny as f32 * c;
            let deep = rng.range(9.0, 13.0);
            set.z0 = z0;
            // the back wall: a lattice one cube deep
            for i in 0..=2 * nx {
                let x = -half + i as f32 * c;
                for zz in [z0, z0 - c] {
                    b.line(v3(x, 0.0, zz), v3(x, top, zz), v3(x, top * 0.5, zz), 0.0, 1.0);
                }
                for j in 0..=ny {
                    let y = j as f32 * c;
                    b.line(v3(x, y, z0), v3(x, y, z0 - c), v3(x, y, z0 - c * 0.5), 0.0, 1.0);
                }
            }
            for j in 0..=ny {
                let y = j as f32 * c;
                for zz in [z0, z0 - c] {
                    b.line(v3(-half, y, zz), v3(half, y, zz), v3(0.0, y, zz), 0.0, 1.0);
                }
            }
            // cubes standing out of it
            for i in 0..2 * nx {
                for j in 1..ny {
                    if rng.chance(0.09) {
                        let x = -half + i as f32 * c;
                        let y = j as f32 * c;
                        b.bx(v3(x, y, z0), v3(x + c, y + c, z0 + c), 0.0, 1.0);
                    }
                }
            }
            // side walls, the same lattice, running toward us
            let nz = (deep / c) as i32;
            for side in [-1.0f32, 1.0] {
                let xi = half * side;
                let xo = (half + c) * side;
                for k in 0..=nz {
                    let z = z0 + k as f32 * c;
                    for xx in [xi, xo] {
                        b.line(v3(xx, 0.0, z), v3(xx, top, z), v3(xx, top * 0.5, z), 0.0, 1.0);
                    }
                    for j in 0..=ny {
                        let y = j as f32 * c;
                        b.line(v3(xi, y, z), v3(xo, y, z), v3((xi + xo) * 0.5, y, z), 0.0, 1.0);
                    }
                }
                for j in 0..=ny {
                    let y = j as f32 * c;
                    for xx in [xi, xo] {
                        b.line(v3(xx, y, z0), v3(xx, y, z0 + nz as f32 * c), v3(xx, y, z0), 0.0, 1.0);
                    }
                }
            }
            // a grid for a floor
            for i in 0..=2 * nx {
                let x = -half + i as f32 * c;
                b.line(v3(x, 0.0, z0), v3(x, 0.0, z0 + nz as f32 * c), v3(x, 0.0, z0), 1.0, 1.0);
            }
            for k in 0..=nz {
                let z = z0 + k as f32 * c;
                b.line(v3(-half, 0.0, z), v3(half, 0.0, z), v3(0.0, 0.0, z), 1.0, 1.0);
            }
            let n = nd.clamp(1, 3);
            let gap = rng.range(1.4, 2.0);
            for i in 0..n {
                let x = (i as f32 - (n - 1) as f32 * 0.5) * gap;
                set.spots.push(Spot { p: v3(x, 0.0, z0 + rng.range(1.6, 2.6)), yaw: r2(rng, 0.2) });
            }
            set.fog = 32.0;
        }
        Kind::Shaft => {
            // falling down a square shaft: the boxes on its walls rush up past us
            let s = rng.range(2.4, 3.4);
            let len = 70.0;
            for wall in 0..4 {
                for _ in 0..120 {
                    let u = rng.range(-s - 1.0, s + 1.0);
                    let y = rng.range(-len * 0.5, len * 0.5);
                    let jut = rng.range(0.3, 2.3);
                    let a = rng.range(0.3, 1.4);
                    let hh = rng.range(0.3, 1.6);
                    let (lo, hi) = match wall {
                        0 => (v3(s - jut, y, u - a * 0.5), v3(s + 2.0, y + hh, u + a * 0.5)),
                        1 => (v3(-s - 2.0, y, u - a * 0.5), v3(-s + jut, y + hh, u + a * 0.5)),
                        2 => (v3(u - a * 0.5, y, s - jut), v3(u + a * 0.5, y + hh, s + 2.0)),
                        _ => (v3(u - a * 0.5, y, -s - 2.0), v3(u + a * 0.5, y + hh, -s + jut)),
                    };
                    b.bx(lo, hi, 2.0, 1.0);
                }
            }
            set.scroll = Some((UP, rng.range(5.0, 10.0), len));
            set.spots.push(Spot { p: v3(0.0, -0.95, 0.0), yaw: rng.range(0.0, TAU) });
            set.fog = 34.0;
            set.tier = s;
        }
        Kind::Forest => {
            // pillars of every height on a loose grid; the dancer stands on top of one
            let gsp = rng.range(3.0, 3.8);
            let n = (30.0 / gsp) as i32;
            let n_d = nd.clamp(1, 2);
            let mut tops: Vec<V3> = vec![v3(0.0, 0.0, 0.0)];
            if n_d == 2 {
                tops.push(v3(rng.sign() * rng.range(1.6, 2.4), rng.range(-1.2, 1.2), rng.range(-1.0, 0.5)));
            }
            let (ph, ps) = (rng.range(0.0, 9.0), rng.range(0.08, 0.16));
            for i in -n..=n {
                for j in -n..=n {
                    let x = i as f32 * gsp + r2(rng, gsp * 0.25);
                    let z = j as f32 * gsp + r2(rng, gsp * 0.25);
                    if x * x + z * z > 30.0 * 30.0 || rng.chance(0.25) {
                        continue;
                    }
                    if tops.iter().any(|t| (t.x - x).abs() < 1.3 && (t.z - z).abs() < 1.3) {
                        continue;
                    }
                    let wx = rng.range(0.6, 1.5);
                    let wz = rng.range(0.6, 1.5);
                    let field = ((x * ps + ph).sin() + (z * ps * 1.3 - ph).cos()) * 3.0;
                    let top = field + rng.range(-5.0, 5.0);
                    b.bx(v3(x - wx * 0.5, top - rng.range(8.0, 16.0), z - wz * 0.5), v3(x + wx * 0.5, top, z + wz * 0.5), 0.0, 1.0);
                }
            }
            for t in &tops {
                b.bx(v3(t.x - 0.65, t.y - 12.0, t.z - 0.65), v3(t.x + 0.65, t.y, t.z + 0.65), 0.0, 1.0);
                set.spots.push(Spot { p: *t, yaw: r2(rng, 0.4) });
            }
            set.fog = 30.0;
        }
    }
    set.lines = b.lines;
    set
}

// ------------------------------------------------------------------ dancers
struct Dancer {
    spot: Spot,
    scale: f32,
    seed: u32,
    style: Style,
    cur: usize,
    prev: usize,
    switched: f64,
    mirror: bool,
    spin: f32,
    head: V3,
    chest: V3,
}

impl Dancer {
    fn new(rng: &mut Rng, spot: Spot) -> Dancer {
        Dancer {
            spot,
            scale: rng.range(0.94, 1.05),
            seed: (rng.next_u64() & 0xffff_ffff) as u32,
            style: Style { arms: rng.range(0.7, 1.3), bounce: rng.range(0.5, 1.4), lean: rng.range(-0.5, 1.0), var: (rng.next_u64() % 1000) as u32 },
            cur: moves::GROOVE,
            prev: moves::GROOVE,
            switched: -9.0,
            mirror: rng.chance(0.5),
            spin: 0.0,
            head: spot.p + v3(0.0, 1.7, 0.0),
            chest: spot.p + v3(0.0, 1.3, 0.0),
        }
    }
    fn pose(&self, beat: f64, amp: f32) -> Tgt {
        let b = beat.rem_euclid(1024.0) as f32;
        let mut p = moves::pose(self.cur, b, amp, &self.style, self.seed);
        let k = ((beat - self.switched) as f32 / 0.7).clamp(0.0, 1.0);
        if k < 1.0 {
            let q = moves::pose(self.prev, b, amp, &self.style, self.seed);
            p = q.lerp(&p, smooth(k));
        }
        if self.mirror {
            p = p.mirror();
        }
        p
    }
    /// Skin matrices (3 rows a joint, then a row of extras) for a pose.
    fn bones(&mut self, t: &Tgt, out: &mut [[f32; 4]]) {
        let body = human::body();
        let x = human::solve(&body.bind, t);
        let ry = M3::ry(self.spot.yaw + self.spin);
        let s = self.scale;
        for j in 0..NJ {
            let r = ry.mul(&x[j].r);
            let rs = M3 { x: r.x * s, y: r.y * s, z: r.z * s };
            let p = self.spot.p + ry.ap(x[j].p * s);
            let tr = p - rs.ap(body.bind[j]);
            out[j * 3] = [rs.x.x, rs.y.x, rs.z.x, tr.x];
            out[j * 3 + 1] = [rs.x.y, rs.y.y, rs.z.y, tr.y];
            out[j * 3 + 2] = [rs.x.z, rs.y.z, rs.z.z, tr.z];
        }
        out[63] = [1.0, 0.0, 0.0, 0.0];
        self.head = self.spot.p + ry.ap((x[human::HEAD].p + x[human::HEAD].r.ap(v3(0.0, 0.08, 0.02))) * s);
        self.chest = self.spot.p + ry.ap(x[human::CHEST].p * s);
    }
}

// ------------------------------------------------------------------ the camera
#[derive(Clone, Copy)]
struct Shot {
    a: V3,
    b: V3,
    la: V3,
    lb: V3,
    up: V3,
    fov: f32,
    roll: f32,
    t0: f64,
    dur: f32,
    /// circling: centre, radius, start angle, speed, height
    orbit: Option<(V3, f32, f32, f32, f32)>,
    /// following a dancer's head from this offset
    track: Option<(usize, V3)>,
}

impl Shot {
    fn fixed(eye: V3, at: V3, fov: f32) -> Shot {
        Shot { a: eye, b: eye, la: at, lb: at, up: UP, fov, roll: 0.0, t0: 0.0, dur: 1.0, orbit: None, track: None }
    }
    fn at(&self, t: f64, dancers: &[Dancer]) -> (V3, V3, V3, f32, f32) {
        let u = smooth(((t - self.t0) as f32 / self.dur.max(0.5)).clamp(0.0, 1.0) * 0.9 + 0.05);
        if let Some((c, r, a0, sp, h)) = self.orbit {
            let a = a0 + sp * (t - self.t0) as f32;
            let e = c + v3(a.sin() * r, h, a.cos() * r);
            return (e, self.la.lerp(self.lb, u), self.up, self.fov, self.roll);
        }
        if let Some((i, off)) = self.track {
            if let Some(d) = dancers.get(i) {
                let ry = M3::ry(d.spot.yaw);
                let h = d.head - v3(0.0, 0.05, 0.0);
                let e = h + ry.ap(off + (self.b - self.a) * u);
                return (e, h, self.up, self.fov, self.roll);
            }
        }
        (self.a.lerp(self.b, u), self.la.lerp(self.lb, u), self.up, self.fov, self.roll)
    }
}

struct View {
    shot: Shot,
    next_beat: f64,
    next_t: f64,
}

/// Preview setups: a world (or none), dancers posed by hand, a camera for each view.
pub struct Fixed {
    pub world: Option<Kind>,
    pub seed: u64,
    pub dancers: Vec<(V3, f32, usize, f64)>,
    pub cams: Vec<(V3, V3, f32)>,
}

// ------------------------------------------------------------------ the wallpaper
pub struct Dance {
    set_vs: ID3D11VertexShader,
    bline_vs: ID3D11VertexShader,
    line_ps: ID3D11PixelShader,
    body_vs: ID3D11VertexShader,
    body_ps: ID3D11PixelShader,
    cb: ID3D11Buffer,
    lbuf: ID3D11Buffer,
    lsrv: ID3D11ShaderResourceView,
    vsrv: ID3D11ShaderResourceView,
    tsrv: ID3D11ShaderResourceView,
    esrv: ID3D11ShaderResourceView,
    bbuf: ID3D11Buffer,
    bsrv: ID3D11ShaderResourceView,
    ntri: u32,
    nedge: u32,
    ds_solid: ID3D11DepthStencilState,
    ds_line: ID3D11DepthStencilState,
    rast: ID3D11RasterizerState,
    blend_max: ID3D11BlendState,
    post: Post,
    hdr: Option<Tex>,
    depth: Option<ID3D11DepthStencilView>,
    w: u32,
    h: u32,
    disps: Vec<Disp>,
    rng: Rng,
    set: Option<Set>,
    set_lines: usize,
    dancers: Vec<Dancer>,
    bone_rows: Vec<[f32; 4]>,
    views: Vec<View>,
    sync: bool,
    beat: f64,
    scrolled: f64,
    next_set_beat: f64,
    next_set_t: f64,
    ears: Ears,
    energy: f32,
    kick: f32,
    flash: f32,
    glitter: f32,
    glitter_seed: f32,
    wave: [f32; 4],
    wave_t: f64,
    shake: f32,
    drop_until: f64,
    pub music: Music,
    fixed: Option<Fixed>,
    fixed_world: Option<(Option<Kind>, u64)>,
    pending: Option<Kind>,
    locked: bool,
}

impl Dance {
    pub fn new(g: &G) -> Result<Dance> {
        let body = human::body();
        let sv: Vec<SkinV> = (0..body.pos.len())
            .map(|i| {
                let b = body.bones[i];
                SkinV { p: body.pos[i].a(), bones: b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16 | (b[3] as u32) << 24, w: body.weights[i] }
            })
            .collect();
        let ti: Vec<u32> = body.tris.iter().flat_map(|t| t.iter().copied()).collect();
        let ei: Vec<[u32; 2]> = body.edges.clone();
        let (_vb, vsrv) = sbuf(g, std::mem::size_of::<SkinV>(), sv.len(), Some(bytes(&sv)))?;
        let (_tb, tsrv) = sbuf(g, 4, ti.len(), Some(bytes(&ti)))?;
        let (_eb, esrv) = sbuf(g, 8, ei.len(), Some(bytes(&ei)))?;
        let (lbuf, lsrv) = sbuf(g, std::mem::size_of::<Line>(), MAX_LINES, None)?;
        let (bbuf, bsrv) = sbuf(g, 16, MAX_D * 64, None)?;
        let (ds_solid, ds_line, rast) = unsafe {
            let mut d = D3D11_DEPTH_STENCIL_DESC { DepthEnable: true.into(), DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ALL, DepthFunc: D3D11_COMPARISON_GREATER, ..Default::default() };
            let mut a = None;
            g.dev.CreateDepthStencilState(&d, Some(&mut a))?;
            d.DepthWriteMask = D3D11_DEPTH_WRITE_MASK_ZERO;
            d.DepthFunc = D3D11_COMPARISON_GREATER_EQUAL;
            let mut b = None;
            g.dev.CreateDepthStencilState(&d, Some(&mut b))?;
            let mut r = None;
            g.dev.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(), ..Default::default() }, Some(&mut r))?;
            (a.unwrap(), b.unwrap(), r.unwrap())
        };
        // lines meet without adding up (no hot spots where they cross or join)
        let blend_max = unsafe {
            let mut d = D3D11_BLEND_DESC::default();
            d.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_ONE,
                BlendOp: D3D11_BLEND_OP_MAX,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_ONE,
                BlendOpAlpha: D3D11_BLEND_OP_MAX,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut b = None;
            g.dev.CreateBlendState(&d, Some(&mut b))?;
            b.unwrap()
        };
        let mut post = Post::new(g)?;
        post.bloom = 0.32;
        post.knee = [0.08, 0.9];
        post.exposure = 1.0;
        post.vignette = 0.22;
        post.ca = 0.0006;
        post.spill = 0.0;
        Ok(Dance {
            set_vs: g.vs(HLSL, "vsSet")?,
            bline_vs: g.vs(HLSL, "vsBodyLine")?,
            line_ps: g.ps(HLSL, "psLine")?,
            body_vs: g.vs(HLSL, "vsBody")?,
            body_ps: g.ps(HLSL, "psBody")?,
            cb: g.cb(std::mem::size_of::<DCb>())?,
            lbuf,
            lsrv,
            vsrv,
            tsrv,
            esrv,
            bbuf,
            bsrv,
            ntri: body.tris.len() as u32,
            nedge: body.edges.len() as u32,
            ds_solid,
            ds_line,
            rast,
            blend_max,
            post,
            hdr: None,
            depth: None,
            w: 0,
            h: 0,
            disps: vec![],
            rng: Rng::new(),
            set: None,
            set_lines: 0,
            dancers: vec![],
            bone_rows: vec![[0.0; 4]; MAX_D * 64],
            views: vec![],
            sync: true,
            beat: 0.0,
            scrolled: 0.0,
            next_set_beat: 0.0,
            next_set_t: 0.0,
            ears: Ears::default(),
            energy: 0.3,
            kick: 0.0,
            flash: 0.0,
            glitter: 0.0,
            glitter_seed: 0.0,
            wave: [0.0; 4],
            wave_t: -99.0,
            shake: 0.0,
            drop_until: -1.0,
            music: Music::default(),
            fixed: None,
            fixed_world: None,
            pending: None,
            locked: false,
        })
    }

    pub fn resize(&mut self, g: &G, w: u32, h: u32, disps: Vec<Disp>) {
        let aspect = w as f32 / h.max(1) as f32;
        self.disps = if disps.is_empty() { vec![Disp { x: aspect / 2.0, y: 0.5, hw: aspect / 2.0, hh: 0.5 }] } else { disps };
        if w == self.w && h == self.h && self.hdr.is_some() {
            return;
        }
        self.w = w;
        self.h = h;
        self.hdr = g.tex(w, h, DXGI_FORMAT_R11G11B10_FLOAT).ok();
        self.depth = unsafe {
            let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_D32_FLOAT, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_DEPTH_STENCIL.0 as u32, ..Default::default() };
            let mut t = None;
            let mut v = None;
            if g.dev.CreateTexture2D(&desc, None, Some(&mut t)).is_ok() {
                let _ = g.dev.CreateDepthStencilView(&t.unwrap(), None, Some(&mut v));
            }
            v
        };
        self.post.resize(g, w, h);
        self.views.clear();
    }

    /// For previews: a fixed world, dancers and cameras instead of the random show.
    pub fn fix(&mut self, f: Fixed) {
        self.fixed = Some(f);
    }
    /// For previews: the random show, but in this world and never leaving it.
    pub fn show_world(&mut self, kind: Kind, seed: u64) {
        self.rng = Rng::seeded(seed);
        self.pending = Some(kind);
        self.fixed = None;
    }

    fn upload_set(&mut self, g: &G) {
        if let Some(s) = &self.set {
            self.set_lines = write(g, &self.lbuf, &s.lines, MAX_LINES);
        } else {
            self.set_lines = 0;
        }
    }

    /// A new world, new dancers.
    fn new_set(&mut self, g: &G) {
        let w = [0.2, 0.2, 0.2, 0.17, 0.09, 0.14];
        let mut kind = KINDS[self.rng.weighted(&w)];
        if let Some(s) = &self.set {
            while kind == s.kind {
                kind = KINDS[self.rng.weighted(&w)];
            }
        }
        if let Some(k) = self.pending.take() {
            kind = k;
            self.locked = true;
        }
        let nd = 1 + self.rng.weighted(&[0.25, 0.35, 0.4]);
        let nd = if kind == Kind::Shelves { 10 + self.rng.pick(5) } else { nd };
        let set = make_set(&mut self.rng, kind, nd);
        self.dancers = set.spots.iter().map(|s| Dancer::new(&mut self.rng, *s)).collect();
        self.sync = kind != Kind::Shelves && self.rng.chance(0.55);
        if self.sync && self.rng.chance(0.5) {
            for d in self.dancers.iter_mut() {
                d.mirror = d.spot.p.x < 0.0;
            }
        }
        self.set = Some(set);
        let all = self.pick_move();
        for i in 0..self.dancers.len() {
            let m = if self.sync { all } else { self.pick_move() };
            self.dancers[i].cur = m;
            self.dancers[i].prev = m;
        }
        self.upload_set(g);
        self.views.clear();
    }

    fn allowed(&self) -> Vec<usize> {
        let Some(s) = &self.set else { return vec![moves::GROOVE] };
        match s.kind {
            Kind::Shaft => vec![moves::FLY],
            Kind::City if s.walk => vec![moves::WALK],
            Kind::City | Kind::Corridor => moves::IN_PLACE.iter().chain(moves::ACRO.iter()).copied().filter(|m| *m != moves::IDLE).collect(),
            _ => moves::IN_PLACE.to_vec(),
        }
    }

    fn pick_move(&mut self) -> usize {
        let e = self.energy;
        let ok = self.allowed();
        let acro = self.set.as_ref().map(|s| s.kind == Kind::Corridor).unwrap_or(false);
        let w: Vec<f32> = ok
            .iter()
            .map(|&m| {
                let base = (1.0 - (moves::LIVELY[m] - e).abs() * 1.3).max(0.08);
                if moves::ACRO.contains(&m) {
                    base * if acro { 1.6 } else { 0.35 }
                } else {
                    base
                }
            })
            .collect();
        ok[self.rng.weighted(&w)]
    }

    fn group(&self) -> V3 {
        let n = self.dancers.len().max(1) as f32;
        self.dancers.iter().fold(V3::default(), |a, d| a + d.spot.p) * (1.0 / n)
    }

    fn new_shot(&mut self, t: f64, dur: f32) -> Shot {
        let g = self.group();
        let n = self.dancers.len().max(1);
        let pi = self.rng.pick(n);
        let one = self.dancers.get(pi).map(|d| d.spot.p).unwrap_or(g);
        let kind = self.set.as_ref().map(|s| s.kind).unwrap_or(Kind::City);
        let (tier, z0, walk) = self.set.as_ref().map(|s| (s.tier, s.z0, s.walk)).unwrap_or((4.0, 0.0, false));
        let rng = &mut self.rng;
        let mut s = Shot { a: V3::default(), b: V3::default(), la: g, lb: g, up: UP, fov: 0.9, roll: 0.0, t0: t, dur, orbit: None, track: None };
        let close = |rng: &mut Rng, s: &mut Shot| {
            s.track = Some((pi, v3(r2(rng, 0.35), rng.range(-0.04, 0.12), rng.range(0.55, 0.95))));
            s.b = v3(r2(rng, 0.1), 0.0, rng.range(-0.15, 0.1));
            s.fov = rng.range(0.55, 0.8);
        };
        match kind {
            Kind::City => match rng.weighted(&[0.3, 0.16, 0.14, 0.1, 0.15, 0.15]) {
                0 => {
                    s.a = g + v3(r2(rng, 1.0), rng.range(0.35, 1.1), rng.range(3.2, 5.5));
                    s.b = s.a + v3(r2(rng, 0.5), r2(rng, 0.1), if walk { 0.0 } else { rng.range(0.3, 1.2) });
                    s.la = g + v3(0.0, rng.range(1.0, 1.4), 0.0);
                    s.lb = s.la + v3(r2(rng, 0.2), 0.0, 0.0);
                    s.fov = rng.range(0.75, 1.0);
                }
                1 => {
                    // right by one dancer's legs, looking past at the others
                    let side = rng.sign();
                    s.a = one + v3(side * rng.range(0.25, 0.5), rng.range(0.3, 0.8), rng.range(0.7, 1.1));
                    s.b = s.a + v3(0.0, rng.range(0.0, 0.2), rng.range(0.0, 0.3));
                    let far = if n > 1 { self.dancers[(pi + 1) % n].spot.p } else { one };
                    s.la = if n > 1 { far + v3(0.0, 1.1, 0.0) } else { one + v3(0.0, 1.4, 0.0) };
                    s.lb = s.la;
                    s.fov = rng.range(1.0, 1.25);
                }
                2 => {
                    let side = rng.sign();
                    let z = rng.range(2.5, 4.5);
                    s.a = g + v3(-5.0 * side, rng.range(0.8, 1.6), z);
                    s.b = g + v3(5.0 * side, rng.range(0.8, 1.6), z);
                    s.la = g + v3(-1.5 * side, 1.1, 0.0);
                    s.lb = g + v3(1.5 * side, 1.1, 0.0);
                    s.fov = rng.range(0.8, 1.0);
                }
                3 => close(rng, &mut s),
                4 => {
                    s.a = g + v3(r2(rng, 1.0), 0.3, rng.range(3.5, 5.0));
                    s.b = g + v3(r2(rng, 1.0), rng.range(2.5, 4.0), rng.range(4.5, 6.5));
                    s.la = g + v3(0.0, 1.1, 0.0);
                    s.lb = s.la;
                    s.fov = rng.range(0.85, 1.05);
                }
                _ => {
                    s.a = g + v3(r2(rng, 4.0), rng.range(3.0, 6.0), rng.range(7.0, 11.0));
                    s.b = s.a + v3(r2(rng, 2.0), r2(rng, 1.0), -rng.range(0.0, 2.0));
                    s.la = g + v3(0.0, 0.9, 0.0);
                    s.lb = s.la;
                    s.fov = rng.range(0.7, 0.9);
                }
            },
            Kind::Shelves => {
                let c = one + v3(0.0, 0.9, 0.0);
                match rng.weighted(&[0.35, 0.25, 0.25, 0.15]) {
                    0 => {
                        let z = rng.range(7.0, 13.0);
                        let dx = rng.sign() * rng.range(2.0, 4.0);
                        s.a = c + v3(-dx, rng.range(-0.3, 0.6), z);
                        s.b = c + v3(dx, rng.range(-0.3, 0.6), z);
                        s.la = c + v3(-dx, 0.0, 0.0);
                        s.lb = c + v3(dx, 0.0, 0.0);
                        s.fov = rng.range(0.55, 0.85);
                    }
                    1 => {
                        let z = rng.range(8.0, 14.0);
                        let dy = rng.sign() * tier * rng.range(0.6, 1.2);
                        let x = r2(rng, 1.5);
                        s.a = c + v3(x, -dy, z);
                        s.b = c + v3(x, dy, z);
                        s.la = c + v3(x, -dy, 0.0);
                        s.lb = c + v3(x, dy, 0.0);
                        s.fov = rng.range(0.55, 0.8);
                    }
                    2 => {
                        s.a = one + v3(r2(rng, 0.6), rng.range(0.6, 1.4), rng.range(2.8, 4.0));
                        s.b = s.a + v3(r2(rng, 0.3), 0.0, -rng.range(0.0, 0.6));
                        s.la = one + v3(0.0, 0.85, 0.0);
                        s.lb = s.la;
                        s.fov = rng.range(0.7, 0.9);
                    }
                    _ => {
                        s.a = c + v3(r2(rng, 2.0), r2(rng, 1.0), rng.range(16.0, 22.0));
                        s.b = s.a + v3(r2(rng, 1.0), r2(rng, 0.5), -rng.range(0.0, 2.0));
                        s.la = c;
                        s.lb = c;
                        s.fov = rng.range(0.65, 0.8);
                    }
                }
            }
            Kind::Corridor => match rng.weighted(&[0.4, 0.2, 0.2, 0.1, 0.1]) {
                0 => {
                    s.a = v3(r2(rng, 0.3), rng.range(1.2, 2.4), g.z + rng.range(4.0, 7.0));
                    s.b = s.a + v3(0.0, r2(rng, 0.2), -rng.range(0.8, 2.5));
                    s.la = v3(r2(rng, 0.3), rng.range(0.9, 1.6), -30.0);
                    s.lb = s.la;
                    s.fov = rng.range(0.95, 1.2);
                }
                1 => {
                    s.a = g + v3(r2(rng, 0.8), 0.35, rng.range(3.0, 5.0));
                    s.b = s.a + v3(r2(rng, 0.3), 0.0, rng.range(0.0, 0.6));
                    s.la = g + v3(0.0, 1.2, 0.0);
                    s.lb = s.la;
                    s.fov = rng.range(0.9, 1.15);
                }
                2 => {
                    let side = rng.sign();
                    s.a = g + v3(side * tier * 0.8, rng.range(1.0, 1.8), rng.range(1.5, 3.5));
                    s.b = s.a + v3(0.0, 0.0, -rng.range(0.5, 1.5));
                    s.la = g + v3(-side * 0.5, 1.0, -2.0);
                    s.lb = s.la;
                    s.fov = rng.range(0.9, 1.1);
                }
                3 => close(rng, &mut s),
                _ => {
                    s.a = g + v3(r2(rng, 0.5), 1.6, -rng.range(3.0, 5.0));
                    s.b = s.a + v3(0.0, 0.0, -0.6);
                    s.la = g + v3(0.0, 1.0, 12.0);
                    s.lb = s.la;
                    s.fov = rng.range(0.9, 1.1);
                }
            },
            Kind::Room => match rng.weighted(&[0.4, 0.25, 0.2, 0.15]) {
                0 => {
                    s.a = v3(g.x + r2(rng, 1.0), rng.range(1.1, 1.7), z0 + rng.range(5.5, 8.0));
                    s.b = s.a + v3(r2(rng, 0.6), 0.0, -rng.range(0.5, 1.5));
                    s.la = g + v3(0.0, 1.1, 0.0);
                    s.lb = s.la;
                    s.fov = rng.range(0.8, 1.0);
                }
                1 => {
                    let side = rng.sign();
                    s.a = v3(g.x - side * 2.5, rng.range(1.2, 1.6), z0 + rng.range(5.0, 7.0));
                    s.b = v3(g.x + side * 2.5, rng.range(1.2, 1.6), z0 + rng.range(5.0, 7.0));
                    s.la = g + v3(-side * 0.8, 1.1, 0.0);
                    s.lb = g + v3(side * 0.8, 1.1, 0.0);
                    s.fov = rng.range(0.8, 1.0);
                }
                2 => close(rng, &mut s),
                _ => {
                    s.a = v3(g.x + r2(rng, 1.0), 0.4, z0 + rng.range(4.0, 6.0));
                    s.b = s.a + v3(r2(rng, 0.4), 0.2, 0.0);
                    s.la = g + v3(0.0, 1.3, 0.0);
                    s.lb = s.la;
                    s.fov = rng.range(0.9, 1.1);
                }
            },
            Kind::Shaft => {
                s.up = v3(0.0, 0.0, 1.0);
                if rng.chance(0.6) {
                    s.a = v3(r2(rng, 0.6), rng.range(3.0, 5.5), r2(rng, 0.6));
                    s.b = s.a + v3(r2(rng, 0.4), -rng.range(0.0, 1.0), r2(rng, 0.4));
                } else {
                    s.a = v3(r2(rng, 0.5), rng.range(-6.0, -4.0), r2(rng, 0.5));
                    s.b = s.a + v3(r2(rng, 0.4), rng.range(0.0, 1.0), r2(rng, 0.4));
                }
                s.la = v3(0.0, 0.0, 0.0);
                s.lb = s.la;
                s.fov = rng.range(0.9, 1.2);
            }
            Kind::Forest => match rng.weighted(&[0.4, 0.3, 0.15, 0.15]) {
                0 => {
                    s.orbit = Some((one, rng.range(4.0, 8.0), r2(rng, 1.0), rng.sign() * rng.range(0.05, 0.12), rng.range(-0.5, 2.5)));
                    s.la = one + v3(0.0, 0.9, 0.0);
                    s.lb = s.la;
                    s.fov = rng.range(0.75, 1.0);
                }
                1 => {
                    s.a = one + v3(r2(rng, 2.0), rng.range(0.5, 2.5), rng.range(4.0, 7.0));
                    s.b = s.a + v3(r2(rng, 1.0), r2(rng, 0.3), -rng.range(0.5, 1.5));
                    s.la = one + v3(0.0, 0.9, 0.0);
                    s.lb = s.la;
                    s.fov = rng.range(0.75, 1.0);
                }
                2 => close(rng, &mut s),
                _ => {
                    s.a = one + v3(r2(rng, 3.0), rng.range(5.0, 9.0), rng.range(5.0, 9.0));
                    s.b = s.a + v3(r2(rng, 1.0), r2(rng, 0.5), r2(rng, 1.0));
                    s.la = one + v3(0.0, 0.8, 0.0);
                    s.lb = s.la;
                    s.fov = rng.range(0.8, 1.0);
                }
            },
        }
        s.roll = if rng.chance(0.12) { r2(rng, 0.12) } else { r2(rng, 0.02) };
        s
    }

    pub fn frame(&mut self, g: &G, t: f64, dt: f32, snap: &Snap, out: &ID3D11RenderTargetView, ow: u32, oh: u32) {
        if self.hdr.is_none() || self.depth.is_none() {
            return;
        }
        let dt = dt.clamp(0.0005, 0.1);
        let heard = self.ears.listen(snap, &self.music, dt);
        let on = self.ears.on;
        let synced = on > 0.5 && snap.conf > 0.12;
        let st = self.music.strength.min(1.5);
        // the beat clock: the music's when it plays (locked to its phase), 100 a minute if not
        let bpm = if synced { snap.bpm.clamp(60.0, 200.0) } else { 100.0 };
        let old_beat = self.beat;
        self.beat += dt as f64 * bpm as f64 / 60.0;
        if synced {
            let mut e = snap.phase as f64 - self.beat.fract();
            e -= e.round();
            self.beat += e * (1.0 - (-dt as f64 * 5.0).exp());
        }
        let new_beat = self.beat.floor() > old_beat.floor();
        let beat_s = 60.0 / bpm;
        let target_e = if on > 0.5 { 0.25 + snap.energy * 0.75 } else { 0.35 };
        self.energy += (target_e - self.energy) * (1.0 - (-dt * 0.8).exp());

        if self.fixed.is_some() {
            self.frame_fixed(g);
        } else {
            // the world changes every 64-128 beats (or a minute or two), and on some drops
            if self.pending.is_some() {
                self.new_set(g);
            }
            if self.set.is_none() {
                self.new_set(g);
                self.next_set_beat = self.beat + [64.0, 96.0, 128.0][self.rng.pick(3)];
                self.next_set_t = t + self.rng.range(60.0, 120.0) as f64;
            }
            let set_due = if synced { self.beat >= self.next_set_beat && new_beat && (self.beat.floor() as i64) % 16 == 0 } else { t >= self.next_set_t || t < self.next_set_t - 600.0 };
            if !self.locked && (set_due || (heard.drop && self.rng.chance(0.5))) {
                self.new_set(g);
                self.next_set_beat = self.beat + [64.0, 96.0, 128.0][self.rng.pick(3)];
                self.next_set_t = t + self.rng.range(60.0, 120.0) as f64;
            }
            // moves change at the start of a bar: together, or each their own
            if new_beat && (self.beat.floor() as i64) % 4 == 0 {
                let all = if self.rng.chance(0.4) { Some(self.pick_move()) } else { None };
                let dropping = self.beat < self.drop_until;
                for i in 0..self.dancers.len() {
                    let m = if dropping {
                        let ok = self.allowed();
                        let lively: Vec<usize> = ok.iter().copied().filter(|m| moves::LIVELY[*m] > 0.7).collect();
                        if lively.is_empty() {
                            None
                        } else {
                            Some(lively[self.rng.pick(lively.len())])
                        }
                    } else if self.sync {
                        all
                    } else if self.rng.chance(0.3) {
                        Some(self.pick_move())
                    } else {
                        None
                    };
                    if let Some(m) = m {
                        let d = &mut self.dancers[i];
                        // acrobatics run whole cycles of four beats
                        let busy = moves::ACRO.contains(&d.cur) && (self.beat - d.switched) < 4.0;
                        if m != d.cur && !busy {
                            d.prev = d.cur;
                            d.cur = m;
                            d.switched = self.beat;
                        }
                    }
                }
            }
        }
        // hits
        if let Some(k) = heard.hit[0] {
            self.kick = self.kick.max(k.min(1.3));
            self.flash = self.flash.max((0.2 + k * 0.4).min(0.9));
        }
        if let Some(k) = heard.hit[1] {
            let gc = self.group();
            self.wave = [gc.x, gc.z, 0.0, (0.5 + k * 0.5).min(1.2)];
            self.wave_t = t;
        }
        if let Some(k) = heard.hit[2] {
            self.glitter_seed = (self.glitter_seed + 1.0) % 997.0;
            self.glitter = self.glitter.max((0.4 + k * 0.5).min(1.0));
        }
        if heard.drop {
            self.flash = 1.0;
            self.shake = 1.0;
            self.drop_until = self.beat + 4.0;
            for v in self.views.iter_mut() {
                v.next_beat = 0.0;
                v.next_t = 0.0;
            }
        }
        let punch = self.music.punch;
        self.kick *= (-dt * (5.0 + 6.0 * punch)).exp();
        self.flash *= (-dt * (2.5 + 3.0 * punch)).exp();
        self.glitter *= (-dt * 8.0).exp();
        self.shake *= (-dt * 2.0).exp();
        let age = (t - self.wave_t) as f32;
        self.wave[2] = age * 14.0;
        let wave_k = self.wave[3] * (-age * 1.2).exp() * st;

        // bodies
        let amp = if self.fixed.is_some() { 1.0 } else { (0.35 + self.energy * 0.9) * if on > 0.5 { st.max(0.4) } else { 0.85 } + self.kick * 0.1 };
        let nd = self.dancers.len().min(MAX_D);
        let fly = self.set.as_ref().map(|s| s.kind == Kind::Shaft).unwrap_or(false);
        for i in 0..nd {
            if fly {
                self.dancers[i].spin += dt * 0.15;
            }
            let p = self.dancers[i].pose(self.beat, amp);
            let mut rows = [[0f32; 4]; 64];
            self.dancers[i].bones(&p, &mut rows);
            self.bone_rows[i * 64..i * 64 + 64].copy_from_slice(&rows);
        }
        write(g, &self.bbuf, &self.bone_rows[..nd.max(1) * 64], MAX_D * 64);
        // the world streaming past: as fast as the walk when they walk
        let (scr_dir, scr_wrap) = match self.set.as_ref().and_then(|s| s.scroll.map(|x| (x, s.walk))) {
            Some(((dir, speed, wrap), walk)) => {
                let v = if walk { moves::STRIDE * bpm / 60.0 } else { speed };
                self.scrolled += (v * dt) as f64;
                (dir, wrap)
            }
            None => (UP, 1e6),
        };
        let fog = self.set.as_ref().map(|s| s.fog).unwrap_or(40.0);

        // one shot per display, each cut on the beat (every 4-16 beats) or every 4-9 s
        while self.views.len() < self.disps.len() {
            self.views.push(View { shot: Shot::fixed(v3(0.0, 1.5, 6.0), v3(0.0, 1.0, 0.0), 0.9), next_beat: 0.0, next_t: 0.0 });
        }
        self.views.truncate(self.disps.len());
        if let Some(f) = &self.fixed {
            for (i, v) in self.views.iter_mut().enumerate() {
                if let Some(c) = f.cams.get(i).or(f.cams.last()) {
                    v.shot = Shot::fixed(c.0, c.1, c.2);
                }
            }
        } else {
            for i in 0..self.views.len() {
                let v = &self.views[i];
                let due = if synced { self.beat >= v.next_beat } else { t >= v.next_t || t < v.next_t - 120.0 };
                if due {
                    let len: f64 = [4.0, 8.0, 8.0, 16.0][self.rng.pick(4)];
                    let secs = self.rng.range(4.0, 9.0);
                    let dur = if synced { len as f32 * beat_s } else { secs };
                    let shot = self.new_shot(t, dur);
                    let v = &mut self.views[i];
                    v.shot = shot;
                    v.next_beat = (self.beat + len).floor() + 0.02;
                    v.next_t = t + secs as f64;
                }
            }
        }

        let hdr = self.hdr.as_ref().unwrap();
        let dsv = self.depth.as_ref().unwrap();
        let ctx = &g.ctx;
        unsafe {
            ctx.ClearRenderTargetView(&hdr.rtv, &[0.0, 0.0, 0.0, 0.0]);
            ctx.ClearDepthStencilView(dsv, D3D11_CLEAR_DEPTH.0 as u32, 0.0, 0);
            ctx.OMSetRenderTargets(Some(&[Some(hdr.rtv.clone())]), dsv);
            ctx.RSSetState(&self.rast);
            ctx.IASetInputLayout(None);
        }
        let hp = self.h as f32;
        let near = 0.03;
        for (i, d) in self.disps.iter().enumerate() {
            let (vx, vy, vw, vh) = ((d.x - d.hw) * hp, (d.y - d.hh) * hp, d.hw * 2.0 * hp, d.hh * 2.0 * hp);
            if vw < 2.0 || vh < 2.0 {
                continue;
            }
            let (mut eye, at, up, fov, roll) = self.views[i].shot.at(t, &self.dancers);
            if self.shake > 0.01 {
                let k = self.shake * 0.06;
                eye = eye + v3((t * 37.0).sin() as f32 * k, (t * 41.0).cos() as f32 * k, (t * 29.0).sin() as f32 * k);
            }
            // a punch-in on every kick
            let fov = fov * (1.0 - 0.035 * self.kick * st);
            let vp = mul(&look_at(eye, at, up, roll), &persp(fov, vw / vh, near));
            let focal = vh * 0.5 / (fov * 0.5).tan();
            // widths follow the picture's size, and a narrow view makes them a little wider
            let px_scale = vh / 1080.0 * (0.9 / (fov * 0.5).tan() * 0.4).clamp(0.8, 1.4);
            let along = scr_dir.dot(eye);
            let cb = DCb {
                vp,
                cam: [eye.x, eye.y, eye.z, (t % 1000.0) as f32],
                res: [vw, vh, focal, near],
                col_a: [BOX_RGB[0], BOX_RGB[1], BOX_RGB[2], 1.0],
                col_b: [BODY_RGB[0], BODY_RGB[1], BODY_RGB[2], 1.0],
                lw: [BOX_W * px_scale, BODY_W * px_scale, 1.1 * px_scale.max(0.6), fog],
                au: [heard.e[1] * 0.6 + self.kick * 0.4, self.flash * st, self.glitter * (0.4 + 0.6 * (self.music.gains[4] * self.music.strength).min(1.5)), self.glitter_seed],
                wave: [self.wave[0], self.wave[1], self.wave[2], wave_k],
                scr: [scr_dir.x, scr_dir.y, scr_dir.z, (self.scrolled % scr_wrap as f64) as f32],
                scr2: [scr_wrap, along, self.nedge as f32, 0.018],
            };
            g.upload(&self.cb, &cb);
            unsafe {
                ctx.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: vx, TopLeftY: vy, Width: vw, Height: vh, MinDepth: 0.0, MaxDepth: 1.0 }]));
                ctx.VSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
                ctx.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
                ctx.VSSetShaderResources(0, Some(&[Some(self.lsrv.clone()), Some(self.vsrv.clone()), Some(self.tsrv.clone()), Some(self.esrv.clone()), Some(self.bsrv.clone())]));
                ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                // the bodies, solid (they hide what is behind them)
                ctx.OMSetDepthStencilState(&self.ds_solid, 0);
                ctx.OMSetBlendState(&g.blend_none, None, 0xffffffff);
                if nd > 0 {
                    ctx.VSSetShader(&self.body_vs, None);
                    ctx.PSSetShader(&self.body_ps, None);
                    ctx.DrawInstanced(self.ntri * 3, nd as u32, 0, 0);
                }
                // then every line on top, where nothing nearer hides it
                ctx.OMSetDepthStencilState(&self.ds_line, 0);
                ctx.OMSetBlendState(&self.blend_max, None, 0xffffffff);
                ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
                ctx.PSSetShader(&self.line_ps, None);
                if nd > 0 {
                    ctx.VSSetShader(&self.bline_vs, None);
                    ctx.DrawInstanced(4, self.nedge * nd as u32, 0, 0);
                }
                if self.set_lines > 0 {
                    ctx.VSSetShader(&self.set_vs, None);
                    ctx.DrawInstanced(4, self.set_lines as u32, 0, 0);
                }
            }
        }
        unsafe {
            ctx.VSSetShaderResources(0, Some(&[None, None, None, None, None]));
            ctx.OMSetDepthStencilState(None, 0);
            ctx.OMSetRenderTargets(None, None);
        }
        let bloom = self.post.bloom;
        self.post.bloom = bloom * (1.0 + self.flash * 0.25 + self.kick * 0.15);
        self.post.bloom(g, hdr, 1.0);
        self.post.finish(g, hdr, 1.0, out, ow, oh, t as f32, [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0]);
        self.post.bloom = bloom;
    }

    /// The preview set-up: its world (built once), its dancers posed by hand.
    fn frame_fixed(&mut self, g: &G) {
        let Some(f) = &self.fixed else { return };
        let want = (f.world, f.seed);
        let ds: Vec<(V3, f32, usize, f64)> = f.dancers.clone();
        let seed = f.seed;
        if self.fixed_world != Some(want) {
            self.fixed_world = Some(want);
            let mut rng = Rng::seeded(want.1);
            self.set = want.0.map(|k| make_set(&mut rng, k, 3));
            self.upload_set(g);
        }
        let mut rng = Rng::seeded(seed ^ 99);
        self.dancers = ds
            .iter()
            .map(|&(p, yaw, m, b)| {
                let mut d = Dancer::new(&mut rng, Spot { p, yaw });
                d.scale = 1.0;
                d.mirror = false;
                d.cur = m;
                d.prev = m;
                d.style.var = 0;
                d.switched = b - 10.0;
                d
            })
            .collect();
        if let Some(&(_, _, _, b)) = ds.first() {
            self.beat = b;
        }
    }
}
