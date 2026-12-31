// The card that comes up when headphones are near or connect.
use super::*;
use crate::gfx::Effect;
use crate::sys::airpods::Shape;
use windows::Win32::Graphics::Direct3D11::*;

fn part(x: f32, from: f32, to: f32) -> f32 {
    crate::util::smooth(((x - from) / (to - from)).clamp(0.0, 1.0))
}

/// The scene at `t` seconds with the lid and the buds `stage` (0 to 1) on their way out.
fn pods_scene(shape: Shape, t: f32, stage: f32) -> [[f32; 4]; 10] {
    let l = crate::util::lerp;
    let (lid, rise, glide) = (part(stage, 0.0, 0.42), part(stage, 0.25, 0.68), part(stage, 0.52, 1.0));
    // half width, half height, half depth, corner; seam; stem's end, radius, ear tips
    let (c, seam, stem, tips) = match shape {
        Shape::Long => ([2.21f32, 2.67, 1.06, 1.95], 1.25f32, [-2.45f32, 0.27], 0.0f32),
        Shape::Short => ([2.62, 2.32, 1.07, 2.05], 0.78, [-1.45, 0.29], 0.0),
        _ => ([3.03, 2.26, 1.085, 2.05], 0.72, [-1.44, 0.29], 1.0),
    };
    let k = 0.94;
    let bk = l(0.93, 1.18, glide);
    let yaw = l(-1.5, 0.30 * (t * 0.7).sin() - 0.18, part(t, 0.0, 1.1));
    // where a bud stands in the case, above it, and beside it
    let (y0, y1, y2) = ((c[1] + seam) * k - 0.95 * bk, (c[1] + seam) * k + 1.0 - stem[0] * bk, 1.15 - stem[0] * bk + 0.10 * (t * 1.3).sin());
    let bud = |side: f32| {
        let (sx, cx) = yaw.sin_cos();
        let x0 = side * c[0] * 0.46 * k;
        // in the case it turns with the case
        let (ax, az) = (x0 * cx, -x0 * sx);
        let y = l(l(y0, y1, rise), y2, glide);
        [l(ax, side * 4.95, glide), y, l(az, 0.0, glide), l(yaw, side * -1.0 * (0.5 + t * 0.55), glide)]
    };
    [
        [2.55, 8.0, 0.23, t],
        bud(-1.0),
        bud(1.0),
        [0.0, 0.0, 0.0, yaw],
        c,
        [lid * 1.75, seam, 1.0, k],
        [stem[0], stem[1], tips, bk],
        [1.0, 1.0, 1.0, 0.10],
        [0.93, 0.93, 0.935, 0.0],
        [0.1, 0.1, 0.1, 0.0],
    ]
}

/// How long the graphics card works on `f`, in milliseconds.
fn gpu_ms(gpu: &Gpu, f: &mut dyn FnMut()) -> f32 {
    unsafe {
        let q = |k: D3D11_QUERY| -> Option<ID3D11Query> {
            let mut q = None;
            gpu.device.CreateQuery(&D3D11_QUERY_DESC { Query: k, MiscFlags: 0 }, Some(&mut q)).ok()?;
            q
        };
        let (Some(dj), Some(a), Some(b)) = (q(D3D11_QUERY_TIMESTAMP_DISJOINT), q(D3D11_QUERY_TIMESTAMP), q(D3D11_QUERY_TIMESTAMP)) else { return 0.0 };
        gpu.ctx.Begin(&dj);
        gpu.ctx.End(&a);
        f();
        gpu.ctx.End(&b);
        gpu.ctx.End(&dj);
        gpu.finish();
        let mut d = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        let (mut ta, mut tb) = (0u64, 0u64);
        for _ in 0..200 {
            let _ = gpu.ctx.GetData(&dj, Some(&mut d as *mut _ as _), size_of_val(&d) as u32, 0);
            if d.Frequency != 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let _ = gpu.ctx.GetData(&a, Some(&mut ta as *mut _ as _), 8, 0);
        let _ = gpu.ctx.GetData(&b, Some(&mut tb as *mut _ as _), 8, 0);
        tb.saturating_sub(ta) as f32 * 1000.0 / d.Frequency.max(1) as f32
    }
}

pub fn cli(args: &[String]) -> bool {
    let Some(i) = args.iter().position(|a| a == "--airpods-fx") else { return false };
    let arg = |n: usize| args.get(i + n).map(String::as_str).unwrap_or("");
    // files, picture, shape, scale, times
    let src: String = arg(1).split(',').map(|f| std::fs::read_to_string(f).unwrap_or_default() + "\n").collect();
    let src = format!("#define AA {}\n{src}", arg(6).parse::<u32>().unwrap_or(4));
    let shape = match arg(3) {
        "long" => Shape::Long,
        "short" => Shape::Short,
        _ => Shape::Tips,
    };
    let scale: f32 = arg(4).parse().unwrap_or(1.0);
    let times: Vec<(f32, f32)> = arg(5).split(',').filter_map(|s| s.split_once('/')).filter_map(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).collect();
    let gpu = match Gpu::new() {
        Ok(g) => g,
        Err(e) => {
            println!("{e}");
            return true;
        }
    };
    let t0 = std::time::Instant::now();
    let fx: Effect = match gpu.effect(&src) {
        Ok(f) => f,
        Err(e) => {
            println!("shader: {e}");
            return true;
        }
    };
    println!("compiled in {:.0} ms", t0.elapsed().as_secs_f32() * 1000.0);
    let (w, h) = (320.0, 176.0);
    let mut ms = vec![];
    let rows = times.len().div_ceil(2);
    for dark in [true, false] {
        let path = format!("{}-{}.png", arg(2), if dark { "dark" } else { "light" });
        let r = hud::sheet(&gpu, std::path::Path::new(&path), (w + 16.0) * 2.0, (h + 16.0) * rows as f32, scale, dark, &mut |p| {
            for (n, (t, stage)) in times.iter().enumerate() {
                let r = R::new(8.0 + (n % 2) as f32 * (w + 16.0), 8.0 + (n / 2) as f32 * (h + 16.0), w, h);
                p.glass(r, &crate::gfx::Glass { radius: 26.0, band: 14.0, disp: 22.0, frost: 0.7, tint: Theme { dark }.menu_tint(), rim: 1.0, shadow: 0.2, shadow_blur: 10.0, shadow_y: 4.0, opacity: 1.0, pointer: None });
                let sc = pods_scene(shape, *t, *stage);
                ms.push(gpu_ms(p.gpu, &mut || ()));
                let g = p.gpu;
                let mut done = false;
                let v = gpu_ms(g, &mut || { if !done { p.effect(r, &fx, &sc, None); done = true; } });
                ms.push(v);
            }
        });
        if let Err(e) = r {
            println!("{e}");
        }
    }
    println!("ms: {:?}", ms.iter().skip(1).step_by(2).map(|v| (v * 100.0).round() / 100.0).collect::<Vec<_>>());
    true
}

// ------------------------------------------------------------------ shaders
#[allow(dead_code)]
const STUDIO: &str = r#"
// Centimetres; y is up, the eye looks along -z from a little above, the floor is y = 0.
// P[0] camera: height it looks at, height of the picture, pitch, time
// P[1] left part: x y z, turn    P[2] right part: x y z, turn
// P[3] case (or headset): x y z, turn
// P[4] half the case's width, height, depth, corner radius
// P[5] lid (radians), seam height, lamp, scale of the case
// P[6] stem's end, stem's radius, ear tips, scale of the buds
// P[7] how much is there: left, right, middle; roughness
// P[8] colour of the shell, -    P[9] second colour, -
static const float FAR = 60.;
float2 rot(float2 p, float a) { float s = sin(a), c = cos(a); return float2(c * p.x - s * p.y, s * p.x + c * p.y); }
float smin(float a, float b, float k) { float h = max(k - abs(a - b), 0.) / k; return min(a, b) - h * h * k * .25; }
float smax(float a, float b, float k) { return -smin(-a, -b, k); }
float box2(float2 p, float2 b, float r) { float2 q = abs(p) - b + r; return min(max(q.x, q.y), 0.) + length(max(q, 0.)) - r; }
float solid(float d, float z, float h, float r) { float2 q = float2(d + r, abs(z) - h + r); return min(max(q.x, q.y), 0.) + length(max(q, 0.)) - r; }
float ell(float3 p, float3 r) { float a = length(p / r), b = length(p / (r * r)); return a * (a - 1.) / max(b, 1e-4); }
float seg3(float3 p, float3 a, float3 b) { float3 d = b - a; return length(p - a - d * saturate(dot(p - a, d) / dot(d, d))); }
float2 near(float2 a, float2 b) { return a.x < b.x ? a : b; }

struct Mat { float3 col; float spec, rough; float3 glow; };
float2 map(float3 p);           // distance, part
Mat mat(float id, float3 p, float3 n);
float there(float id);          // 0..1, for a part that is not here

// ---------------------------------------------------------------- the studio
// a rectangle of light far away: middle, its two half sides, soft edge
float lamp(float3 d, float3 m, float3 u, float3 v, float soft) {
  float k = dot(d, m);
  if (k <= .02) return 0.;
  float2 q = abs(float2(dot(d, u) / dot(u, u), dot(d, v) / dot(v, v)) / k);
  return smoothstep(1. + soft, 1. - soft, q.x) * smoothstep(1. + soft, 1. - soft, q.y);
}
static const float3 KEY = normalize(float3(-.50, .86, .62));
float3 studio(float3 d, float rough) {
  float dark = uC.x;
  float s = .05 + rough * .8;
  // the room: a pale ceiling, a quiet floor, darker behind the eye
  float3 c = lerp(float3(.16, .165, .18), float3(.62, .64, .68), smoothstep(-.35 - s, .75 + s, d.y));
  c *= lerp(1., .72, smoothstep(.1, 1., d.z) * smoothstep(.7, -.1, d.y));
  // what the edges mirror: the wall behind. Bright on a dark card, dim on a light one
  float back = smoothstep(.15, -.55, d.z);
  c = lerp(c, dark > .5 ? float3(.80, .84, .92) : float3(.30, .31, .34), back * smoothstep(-.55, .15, d.y) * .8);
  // the big soft box, a window on the right, a strip behind the top
  float3 u = normalize(cross(float3(0, 1, 0), KEY)), v = cross(KEY, u);
  c += 3.1 * lamp(d, KEY, u * .62, v * .40, s) * float3(1., .985, .96);
  float3 w = normalize(float3(.94, .30, .42)), a = normalize(cross(float3(0, 1, 0), w)), b = cross(w, a);
  c += 1.5 * lamp(d, w, a * .16, b * .75, s) * float3(.93, .97, 1.);
  c += (dark > .5 ? 1.1 : .5) * smoothstep(.45, .95, d.y) * smoothstep(.2, -.5, d.z);
  return c;
}

float march(float3 o, float3 d, float t, float far, int steps, out float id) {
  id = -1.;
  [loop] for (int i = 0; i < steps; i++) {
    float2 h = map(o + d * t);
    if (h.x < .0006 * t * .25) { id = h.y; return t; }
    t += h.x * .92;
    if (t > far) break;
  }
  return -1.;
}
float3 normal(float3 p, float e) {
  float3 n = 0.;
  [loop] for (int i = 0; i < 4; i++) {
    float3 k = .5773 * (2. * float3(((i + 3) >> 1) & 1, (i >> 1) & 1, i & 1) - 1.);
    n += k * map(p + k * e).x;
  }
  return normalize(n);
}
// how much of a soft light gets through
float shade(float3 o, float3 d, float k, float far) {
  float r = 1., t = .06;
  [loop] for (int i = 0; i < 18; i++) {
    float h = map(o + d * t).x;
    r = min(r, .5 + .5 * h * k / t);
    if (r < .02) break;
    t += clamp(h, .05, .6);
    if (t > far) break;
  }
  r = saturate(r);
  return r * r * (3. - 2. * r);
}
float open(float3 p, float3 n) {
  float o = 0., s = 1.;
  [loop] for (int i = 1; i <= 4; i++) {
    float h = .11 * i * i * .55 + .02;
    o += (h - map(p + n * h).x) * s;
    s *= .55;
  }
  return saturate(1. - 1.15 * o);
}

float3 develop(float3 c) {
  float3 x = max(c, 0.);
  x = lerp(x, .72 + .28 * (1. - exp(-(x - .72) / .36)), step(.72, x));
  return pow(saturate(x), 1. / 2.2);
}

float4 look(float3 o, float3 d, float px) {
  float dark = uC.x;
  float id;
  float t = march(o, d, 30., 52., 72, id);
  if (t < 0.) {
    // only the shadow on the table
    if (d.y > -.01) return 0.;
    float f = -o.y / d.y;
    float3 p = o + d * f;
    float e = smoothstep(9., 4.5, abs(p.x)) * smoothstep(-6., -2., p.z) * smoothstep(5.5, 2., p.z);
    if (e <= 0.) return 0.;
    float s = shade(p + float3(0, .01, 0), normalize(float3(-.18, 1., .12)), 2.6, 7.);
    float a = open(p, float3(0, 1, 0));
    float k = (1. - s) * .55 + (1. - a) * .5;
    return float4(0, 0, 0, saturate(k) * e * (dark > .5 ? .62 : .34));
  }
  float3 p = o + d * t, n = normal(p, .0025 + px * .3);
  Mat m = mat(id, p, n);
  float nv = saturate(-dot(n, d));
  float ao = open(p, n);
  float sh = shade(p + n * .02, KEY, 7., 6.);
  // body: the big box, the ceiling, the table's glow from below
  float key = saturate((dot(n, KEY) + .18) / 1.18);
  float3 sky = lerp(float3(.40, .41, .44), float3(.98, .99, 1.02), n.y * .5 + .5);
  float side = saturate(dot(n, normalize(float3(.94, .30, .42))));
  float3 L = key * sh * float3(1., .985, .965) * .72 + sky * ao * .40 + side * .10 * ao;
  float3 c = m.col * L;
  // the lacquer
  float3 r = reflect(d, n);
  float so = saturate(.5 + map(p + r * .45).x * 1.4) * saturate(.5 + map(p + r * 1.3).x * .7);
  float F = m.spec + (1. - m.spec) * pow(1. - nv, 5.) * (1. - .8 * m.rough);
  float3 env = lerp(m.col * .42, studio(r, m.rough), so * lerp(1., ao, .5));
  c = c * (1. - F) + env * F;
  c += m.glow;
  return float4(develop(c), 1.) * there(id);
}

float4 fx(float2 uv, float2 q) {
  float px = P[0].y / uView.y;      // centimetres per DIP
  float2 h = float2(uView.x, uView.y) * .5;
  float cp = cos(P[0].z), sp = sin(P[0].z);
  float3 at = float3(0, P[0].x, 0), e = at + float3(0, sp, cp) * 40.;
  float3 f = float3(0, -sp, -cp), up = float3(0, cp, -sp);
  float4 c = 0.;
  [loop] for (int i = 0; i < AA; i++) {
    // samples on a turned grid
    float2 j = AA == 1 ? 0. : (float2(i % 2, i / 2) - .5) * .5;
    j = float2(j.x * .894 - j.y * .447, j.x * .447 + j.y * .894) / uView.z;
    float2 s = (q + j - h) * px;
    c += look(e, normalize(f * 40. + float3(1, 0, 0) * s.x - up * s.y), px / uView.z);
  }
  return c / AA;
}
"#;
#[allow(dead_code)]
const PODS: &str = r#"
// A case and its two buds.
// one bud, standing: x away from the head, y up, z the way the face looks. The stem hangs in front
float2 bud(float3 p) {
  float tips = P[6].z;
  float3 h = p - float3(-.02, .86, -.10);
  float d = ell(h, float3(.70, .78, .88));
  // the part that goes into the ear
  float3 a = normalize(float3(-.83, .02, .56)), b = float3(-.18, .80, .02);
  float s = dot(p - b, a), q = length(p - b - a * s);
  float neck = max(q - lerp(.60, .40, saturate(s / .95)), abs(s - .45) - .52);
  neck = smax(q - lerp(.62, .40, saturate(s / .95)), s - (tips > .5 ? .70 : .92), .16);
  neck = max(neck, -s - .2);
  d = smin(d, neck, .30);
  // the stem, a little flat on its outer side
  float3 t = p - float3(.10, 0, .56);
  float2 fl = float2(t.x * 1.06, t.z);
  float st = solid(length(fl) - P[6].y, t.y - (.95 + P[6].x) * .5, (.95 - P[6].x) * .5, .07);
  st = smax(st, t.x - P[6].y * .80, .10);
  d = smin(d, st, .26);
  float2 r = float2(d, 2.);
  if (tips > .5) {
    float z = s - .74;
    float3 e = float3(q, z, 0.);
    float g = ell(float3(q, z - .04, 0.), float3(.60, .46, .60));
    g = smax(g, z - .36, .10);
    g = smax(g, -z - .30, .08);
    g = smax(g, -max(q - .22, .10 - z), .05);
    r = near(r, float2(g, 3.));
  }
  return r;
}
// the closed case: a pebble with nearly flat faces
float pebble(float3 p) {
  float d = box2(p.xy, P[4].xy, P[4].w);
  float h = P[4].z - .012 * dot(p.xy, p.xy);
  return solid(d, p.z, h, h * .90);
}
float3 inCase(float3 p) { p -= P[3].xyz; p.xz = rot(p.xz, P[3].w); p /= P[5].w; p.y -= P[4].y; return p; }
float3 inLid(float3 q) {
  float3 hinge = float3(0, P[5].y, -P[4].z + .16);
  q -= hinge; q.yz = rot(q.yz, P[5].x); return q + hinge;
}
float2 chest(float3 p) {
  float3 q = inCase(p);
  float seam = P[5].y;
  float o = pebble(q);
  float2 r = float2(smax(o, q.y - seam, .035), 0.);
  [branch] if (P[5].x > .02) {
    // hollow, with a bowl for each bud
    float in_ = max(o + .17, seam - .20 - q.y);
    float3 b = float3(abs(q.x) - P[4].x * .46, q.y - seam + .15, q.z - .02);
    in_ = min(in_, ell(b, float3(P[4].x * .40, .78, P[4].z * .70)));
    in_ = min(in_, seg3(b, 0., float3(0, -1.2, 0)) - .36);
    float c = smax(r.x, -in_, .045);
    r = float2(c, in_ < .03 ? 1. : 0.);
    float3 l = inLid(q);
    float k = pebble(l);
    float w = smax(k, seam + .015 - l.y, .035);
    float il = max(k + .17, -(seam - .5 - l.y));
    il = max(k + .17, l.y - 9.);
    w = smax(w, -(k + .17), .045);
    r = near(r, float2(w, k + .17 < .03 ? 1. : 0.));
  } else {
    // shut: only a fine line
    r.x = smax(o, -(abs(q.y - seam) - .012), .03);
  }
  return r * float2(P[5].w, 1.);
}
float2 map(float3 p) {
  float2 r;
  float3 c = p - P[3].xyz - float3(0, P[4].y * P[5].w, 0);
  float b = length(c) - (length(P[4].xy) + (P[5].x > .02 ? 1.4 : .1)) * P[5].w;
  [branch] if (b > .6) r = float2(b, 0.); else r = chest(p);
  [loop] for (int i = 0; i < 2; i++) {
    float4 w = P[1 + i];
    float k = P[6].w;
    float3 q = (p - w.xyz) / k;
    float s = length(q - float3(0, P[6].x * .5 + .75, .1)) - (1.05 - P[6].x * .5 + .5);
    [branch] if (s > .5) r = near(r, float2(s * k, 2.));
    else {
      q.xz = rot(q.xz, w.w);
      if (i == 0) q.x = -q.x;       // the left one is the mirror image
      float2 u = bud(q);
      r = near(r, float2(u.x * k * .92, u.y + i * 10.));
    }
  }
  return r;
}
float there(float id) { return id < 1.5 ? P[7].z : id < 10. ? P[7].x : P[7].y; }
Mat mat(float id, float3 p, float3 n) {
  Mat m; m.col = P[8].rgb; m.spec = .045; m.rough = P[7].w; m.glow = 0.;
  if (id < 1.5) {
    float3 q = inCase(p);
    if (id > .5) { m.col *= .93; m.rough = .30; return m; }
    // the little lamp in front
    float l = length(q.xy - float2(0, P[5].y - .62));
    if (q.z > 0. && P[5].z > 0.) {
      float k = smoothstep(.085, .06, l);
      float3 c = P[5].z > 1.5 ? float3(1., .50, .08) : float3(.12, .95, .30);
      m.col = lerp(m.col, c * .7, k);
      m.glow = c * (k * .55 + .10 * exp(-l * l * 18.));
    }
    // the line between lid and case
    if (P[5].x < .02) m.col *= lerp(.35, 1., smoothstep(.010, .030, abs(q.y - P[5].y)));
    return m;
  }
  float i = id > 10. ? 1. : 0.;
  float4 w = i > .5 ? P[2] : P[1];
  float3 q = (p - w.xyz) / P[6].w;
  q.xz = rot(q.xz, w.w);
  if (i < .5) q.x = -q.x;
  id -= i * 10.;
  float3 a = normalize(float3(-.83, .02, .56)), b = float3(-.18, .80, .02);
  float s = dot(q - b, a), r = length(q - b - a * s);
  if (id > 2.5) {
    // silicone: soft, a little grey, dark inside
    m.col = lerp(P[8].rgb, 1., .3) * float3(.80, .81, .83); m.rough = .62; m.spec = .035;
    if (r < .235 && s > .5) { m.col = .03; m.rough = .7; }
    return m;
  }
  // black mesh: at the back on top, and in front of the speaker where there are no ear tips
  float3 e = q - float3(.40, 1.28, -.42);
  float3 en = normalize(float3(.52, .62, -.58));
  e -= en * dot(e, en);
  float2 g = float2(dot(e, normalize(cross(en, float3(0, 1, 0)))), 0.);
  g.y = length(e - normalize(cross(en, float3(0, 1, 0))) * g.x);
  float slot = length(float2(max(abs(g.x) - .17, 0.), g.y)) - .10;
  if (dot(n, 1.) > -9. && dot(q - float3(-.02, .86, -.10), en) > .4) {
    float k = smoothstep(.02, -.01, slot);
    m.col = lerp(m.col, .018, k); m.rough = lerp(m.rough, .6, k);
  }
  if (P[6].z < .5 && s > .74) {
    float k = smoothstep(.30, .27, r);
    m.col = lerp(m.col, .02, k); m.rough = lerp(m.rough, .6, k);
  }
  // the metal at the stem's end
  float end = q.y - P[6].x;
  if (length(q.xz - float2(.10, .56)) < P[6].y + .05) {
    float k = smoothstep(.15, .135, end);
    m.col = lerp(m.col, float3(.55, .56, .58), k); m.spec = lerp(m.spec, .55, k);
    if (end < .012 && length((q.xz - float2(.10, .56))) < P[6].y * .55) { m.col = .03; m.spec = .04; }
  }
  return m;
}
"#;
// ------------------------------------------------------------------ end of shaders
