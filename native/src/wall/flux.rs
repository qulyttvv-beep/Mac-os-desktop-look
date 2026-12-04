// Flux — generative silk. A couple of hundred thousand particles ride a flow field and
// leave glowing trails coloured by the direction they travel. Every 30–60 s a new random
// piece is made (one or two kinds of flow blended in patches, a palette, speed, trail
// length, whirlpools) and it spreads over the old one like a slow tide (14–20 s).
//
// Compared with the web version: no mirrored pieces (their fold line was the seam in the
// middle), monitor centrepieces are blended softly instead of switching at the bezel, the
// circuit and zigzag kinds are continuous, the per-monitor colour shift is a gradient over
// the whole span, and particles are drawn as short segments from where they were to where
// they are (unbroken silk at any frame rate, brightness independent of fps).
use windows::core::Result;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::audio::{Ears, Snap};
use super::gpu::{Post, Tex, G};
use super::Music;
use crate::util::Rng;

const NOISE: &str = r#"
float3 mod289(float3 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
float4 mod289(float4 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
float4 permute(float4 x) { return mod289(((x * 34.0) + 1.0) * x); }
float4 taylorInvSqrt(float4 r) { return 1.79284291400159 - 0.85373472095314 * r; }
float snoise(float3 v) {
  const float2 C = float2(1.0 / 6.0, 1.0 / 3.0);
  const float4 D = float4(0.0, 0.5, 1.0, 2.0);
  float3 i = floor(v + dot(v, C.yyy));
  float3 x0 = v - i + dot(i, C.xxx);
  float3 g = step(x0.yzx, x0.xyz);
  float3 l = 1.0 - g;
  float3 i1 = min(g.xyz, l.zxy);
  float3 i2 = max(g.xyz, l.zxy);
  float3 x1 = x0 - i1 + C.xxx;
  float3 x2 = x0 - i2 + C.yyy;
  float3 x3 = x0 - D.yyy;
  i = mod289(i);
  float4 p = permute(permute(permute(i.z + float4(0.0, i1.z, i2.z, 1.0)) + i.y + float4(0.0, i1.y, i2.y, 1.0)) + i.x + float4(0.0, i1.x, i2.x, 1.0));
  float n_ = 0.142857142857;
  float3 ns = n_ * D.wyz - D.xzx;
  float4 j = p - 49.0 * floor(p * ns.z * ns.z);
  float4 x_ = floor(j * ns.z);
  float4 y_ = floor(j - 7.0 * x_);
  float4 x = x_ * ns.x + ns.yyyy;
  float4 y = y_ * ns.x + ns.yyyy;
  float4 h = 1.0 - abs(x) - abs(y);
  float4 b0 = float4(x.xy, y.xy);
  float4 b1 = float4(x.zw, y.zw);
  float4 s0 = floor(b0) * 2.0 + 1.0;
  float4 s1 = floor(b1) * 2.0 + 1.0;
  float4 sh = -step(h, 0.0);
  float4 a0 = b0.xzyw + s0.xzyw * sh.xxyy;
  float4 a1 = b1.xzyw + s1.xzyw * sh.zzww;
  float3 p0 = float3(a0.xy, h.x);
  float3 p1 = float3(a0.zw, h.y);
  float3 p2 = float3(a1.xy, h.z);
  float3 p3 = float3(a1.zw, h.w);
  float4 norm = taylorInvSqrt(float4(dot(p0, p0), dot(p1, p1), dot(p2, p2), dot(p3, p3)));
  p0 *= norm.x; p1 *= norm.y; p2 *= norm.z; p3 *= norm.w;
  float4 m = max(0.6 - float4(dot(x0, x0), dot(x1, x1), dot(x2, x2), dot(x3, x3)), 0.0);
  m = m * m;
  return 42.0 * dot(m * m, float4(dot(p0, x0), dot(p1, x1), dot(p2, x2), dot(p3, x3)));
}
"#;

// ------------------------------------------------------------------ flow field
// Kinds: 0 curl currents  1 galaxies  2 ribbons  3 petals  4 magnetic lines  5 circuit
// 6 starbursts  7 curtains  8 glowing shapes  9 ring bands  10 infinity  11 zigzag
// 12 pulsing rings  13 warped silk  14 interference waves
const FIELD: &str = r#"
struct Pc { float4 f, g, m, h, s; float4 v[4]; };
cbuffer FieldCb : register(b0) {
  float4 fA, gA, mA, hA, sA; float4 vA[4];
  float4 dc[3];
  float4 misc;   // aspect, phase, displays, time
};
float sdStar5(float2 p, float r, float rf) {
  const float2 k1 = float2(0.809016994375, -0.587785252292);
  const float2 k2 = float2(-k1.x, k1.y);
  p.x = abs(p.x);
  p -= 2.0 * max(dot(k1, p), 0.0) * k1;
  p -= 2.0 * max(dot(k2, p), 0.0) * k2;
  p.x = abs(p.x);
  p.y -= r;
  float2 ba = rf * float2(-k1.y, k1.x) - float2(0.0, 1.0);
  float h = clamp(dot(p, ba) / dot(ba, ba), 0.0, r);
  return length(p - ba * h) * sign(p.y * ba.x - p.x * ba.y);
}
float sdHeart(float2 p) {
  p.x = abs(p.x);
  if (p.y + p.x > 1.0) return sqrt(dot(p - float2(0.25, 0.75), p - float2(0.25, 0.75))) - sqrt(2.0) / 4.0;
  float2 m = 0.5 * max(p.x + p.y, 0.0);
  return sqrt(min(dot(p - float2(0.0, 1.0), p - float2(0.0, 1.0)), dot(p - m, p - m))) * sign(p.x - p.y);
}
float sdHex(float2 p, float r) {
  const float3 k = float3(-0.866025404, 0.5, 0.577350269);
  p = abs(p);
  p -= 2.0 * min(dot(k.xy, p), 0.0) * k.xy;
  p -= float2(clamp(p.x, -k.z * r, k.z * r), r);
  return length(p) * sign(p.y);
}
float shapeSDF(float2 u, float id, float s) {
  u.y = -u.y; // frame y runs down
  if (id < 0.5) return length(u) - s;
  if (id < 1.5) return sdStar5(u, s * 1.15, 0.45);
  if (id < 2.5) return sdHeart(u / (s * 1.3) + float2(0.0, 0.55)) * s * 1.3;
  if (id < 3.5) return sdHex(u, s * 0.9);
  float2 q = abs(u) - s * 0.9 + s * 0.3;
  return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - s * 0.3;
}
float2 curlAt(float2 p, float freq, float tt, float ph) {
  const float e = 0.02;
  float3 q = float3(p * freq + ph, tt);
  return float2(snoise(q + float3(0.0, e, 0.0)) - snoise(q - float3(0.0, e, 0.0)),
              -(snoise(q + float3(e, 0.0, 0.0)) - snoise(q - float3(e, 0.0, 0.0)))) / (2.0 * e);
}
float2 curl(float2 p, Pc P, float ph) {
  float2 v = curlAt(p, P.f.x, P.g.y, ph);
  if (P.f.z > 0.0) v += curlAt(p * 2.3 + 17.0, P.f.x, P.g.y * 1.7, ph) * P.f.z;
  return v * 0.35;
}
// A kind that is built around a centre (d = point - centre, D = centre and half size).
float2 around(int kind, float2 d, float4 D, Pc P, float2 n, float sid, float dir) {
  float r = length(d) + 0.04;
  if (kind == 1) return (float2(-d.y, d.x) * 0.6 * dir - d * 0.2) / r + n * P.m.z;
  if (kind == 3) {
    float a = atan2(d.y, d.x);
    float k = sin(a * floor(3.0 + P.f.x * 2.0) + P.g.y * 2.0);
    return (float2(-d.y, d.x) * k * dir + d * cos(a * 5.0 - P.g.y) * 0.3) / r * 0.6 + n * P.m.z;
  }
  float2 u = d / D.w;
  if (kind == 8) {
    const float e = 0.01;
    float s0 = shapeSDF(u, sid, P.s.w);
    float2 g = float2(shapeSDF(u + float2(e, 0.0), sid, P.s.w) - shapeSDF(u - float2(e, 0.0), sid, P.s.w),
                      shapeSDF(u + float2(0.0, e), sid, P.s.w) - shapeSDF(u - float2(0.0, e), sid, P.s.w));
    g /= max(length(g), 1e-4);
    return -g * clamp(s0 * 6.0, -1.0, 1.0) * 0.75 + float2(-g.y, g.x) * 0.9 * dir + n * P.m.z * 0.35;
  }
  float rr = length(u) + 1e-3;
  if (kind == 9) {
    float band = clamp(sin(rr * P.f.x * 9.0 - P.g.y * 0.5) * 3.0, -1.0, 1.0);
    return float2(-u.y, u.x) / rr * band * 0.85 * dir + u / rr * cos(rr * P.f.x * 9.0 - P.g.y * 0.5) * 0.12 + n * P.m.z * 0.3;
  }
  // 12: pulsing rings
  return u / rr * sin(rr * P.f.x * 8.0 - P.g.y * 6.0) * 0.9 + float2(-u.y, u.x) / rr * 0.15 * dir + n * P.m.z * 0.2;
}
// Centred kinds on several monitors: each monitor has its own centrepiece, and their
// flows are weighted by how close the point is to each monitor, so they meet smoothly
// across the bezels. Neighbours turn opposite ways, like gears, so the streams along a
// bezel run the same way on both sides instead of shearing.
float2 centred(int kind, float2 q, Pc P, float2 n) {
  if (P.g.w > 0.5 || misc.z < 1.5) {
    float4 D = P.g.w > 0.5 ? float4(P.m.y, P.h.w, 0.5, 0.5 * P.g.w) : dc[0];
    return around(kind, q - D.xy, D, P, n, P.s.x, P.m.w);
  }
  float2 acc = 0.0;
  float ws = 0.0;
  [loop] for (int i = 0; i < 3; i++) {
    [branch] if (float(i) < misc.z) {
      float4 D = dc[i];
      float2 e = max(abs(q - D.xy) - D.zw, 0.0);
      float w = exp(-dot(e, e) / 0.03) + 1e-6;
      float sid = i == 0 ? P.s.x : (i == 1 ? P.s.y : P.s.z);
      acc += w * around(kind, q - D.xy, D, P, n, sid, P.m.w * (i == 1 ? -1.0 : 1.0));
      ws += w;
    }
  }
  return acc / ws;
}
float2 kindVel(int kind, float2 q, Pc P, float2 n) {
  [branch] if (kind == 1 || kind == 3 || kind == 8 || kind == 9 || kind == 12) return centred(kind, q, P, n);
  [branch] if (kind == 2) {
    float w = sin(q.y * P.f.x * 5.0 + P.g.y * 1.5 + snoise(float3(q * P.f.x * 0.7, P.g.y * 0.5)) * 2.5);
    return float2(P.m.w, w * 0.9) * 0.55 + n * P.m.z;
  }
  [branch] if (kind == 4) {
    float2 e = 0.0;
    [unroll] for (int i = 0; i < 4; i++) {
      if (P.v[i].w > 0.0) {
        float2 g = q - P.v[i].xy;
        float l2 = dot(g, g) + 0.003;
        e += P.v[i].z * g / (l2 * sqrt(l2));
      }
    }
    return e / (length(e) + 1.5) * 1.3 + n * P.m.z * 0.25;
  }
  [branch] if (kind == 5) {
    // circuit board: each cell sends its traffic one straight way; cells blend into their
    // neighbours over a short distance and re-route gradually, so there are no hard edges
    float2 c = q * P.f.x * 4.0;
    float2 i0 = floor(c - 0.5);
    float2 fr = c - 0.5 - i0;
    float2 sm = smoothstep(0.3, 0.7, fr);
    float ep = P.g.y * 0.6;
    float e0 = floor(ep);
    float et = smoothstep(0.0, 1.0, saturate((ep - e0) * 3.0));
    float2 acc = 0.0;
    [unroll] for (int k = 0; k < 4; k++) {
      float2 o = float2(k & 1, k >> 1);
      float2 cell = i0 + o;
      float wgt = (o.x > 0.5 ? sm.x : 1.0 - sm.x) * (o.y > 0.5 ? sm.y : 1.0 - sm.y);
      float ha = hash12(cell + e0 * 7.31), hb = hash12(cell + (e0 + 1.0) * 7.31);
      float aa = floor(ha * 4.0) * 1.5707963, ab = floor(hb * 4.0) * 1.5707963;
      acc += wgt * lerp(float2(cos(aa), sin(aa)), float2(cos(ab), sin(ab)), et);
    }
    return acc / max(length(acc), 0.35) * 0.75 + n * 0.1;
  }
  [branch] if (kind == 6) {
    float2 e = 0.0;
    [unroll] for (int i = 0; i < 4; i++) {
      if (P.v[i].w > 0.0) {
        float2 g = q - P.v[i].xy;
        float l = length(g) + 0.02;
        e += g / l / (l + 0.15);
      }
    }
    return e / (length(e) + 0.05) * 0.8 + n * P.m.z * 0.3;
  }
  [branch] if (kind == 7) {
    float2 v = float2(sin(q.y * 4.0 * P.f.x + P.g.y * 2.0 + q.x * 1.3) * 0.3 + n.x * 0.6, 0.75 * P.m.w);
    v.x -= sin(q.x * 9.0 * P.f.x + P.g.y * 0.7) * 0.35;
    return v;
  }
  [branch] if (kind == 10) {
    float2 e2 = 0.0;
    [unroll] for (int i = 0; i < 4; i++) {
      if (P.v[i].w > 0.0) {
        float2 g = q - P.v[i].xy;
        float l = length(g) + 0.05;
        e2 += float2(-g.y, g.x) / l * P.v[i].z * exp(-l * l / (P.v[i].w * P.v[i].w));
      }
    }
    return e2 * 1.15 + n * P.m.z * 0.3;
  }
  [branch] if (kind == 11) {
    // zigzag lightning, rounded: streams swing up and down as they cross
    float z = clamp(sin((q.x * P.f.x * 2.5 + 0.25 * sin(P.g.y)) * 6.2831853) * 2.2, -1.0, 1.0);
    return float2(0.55 * P.m.w, 0.85 * z) + n * 0.14;
  }
  [branch] if (kind == 13) {
    // warped silk: currents folded through a second, slower current
    float2 w = curlAt(q * 0.6, P.f.x, P.g.y * 0.5, 5.3) * 0.18;
    return curl(q + w, P, 11.0) * 1.2 + float2(-w.y, w.x) * 0.6;
  }
  [branch] if (kind == 14) {
    // interference: the swirl of a few wave sources ringing together
    float2 g = 0.0;
    [unroll] for (int i = 0; i < 3; i++) {
      float2 c = float2(misc.x * (0.2 + 0.3 * i), 0.5 + 0.3 * sin(i * 2.1 + P.g.y * 0.2));
      float2 d = q - c;
      float r = length(d) + 1e-3;
      g += d / r * cos(r * P.f.x * 12.0 - P.g.y * 3.0 + i * 1.7);
    }
    return float2(-g.y, g.x) * 0.45 * P.m.w + g * 0.1 + n * P.m.z * 0.4;
  }
  return n;
}
float2 field(float2 q, Pc P, float ph) {
  float2 n = curl(q, P, ph);
  int kind = int(P.m.x + 0.5);
  float2 v = kindVel(kind, q, P, n);
  if (P.h.y > 0.0) {
    // a second kind in drifting patches
    float pat = smoothstep(0.3, 0.7, vnoise(q * P.h.z + P.g.y * 0.15 + 3.1));
    v = lerp(v, kindVel(int(P.h.x + 0.5), q, P, n), pat * P.h.y);
  }
  [unroll] for (int i = 0; i < 4; i++) {
    if (P.v[i].w > 0.0 && kind != 4 && kind != 6 && kind != 10) {
      float2 e = q - P.v[i].xy;
      float g = exp(-dot(e, e) / (P.v[i].w * P.v[i].w)) / (P.v[i].w * P.v[i].w);
      v += (float2(-e.y, e.x) * P.v[i].z - e * P.g.z * abs(P.v[i].z)) * g;
    }
  }
  v += float2(cos(P.f.w), sin(P.f.w)) * P.g.x;
  return v;
}
float4 psField(VO i) : SV_Target {
  float2 q = i.uv * float2(misc.x, 1.0);
  Pc A; A.f = fA; A.g = gA; A.m = mA; A.h = hA; A.s = sA;
  A.v[0] = vA[0]; A.v[1] = vA[1]; A.v[2] = vA[2]; A.v[3] = vA[3];
  return float4(field(q, A, misc.y), 0.0, 1.0);
}
"#;

const STEP: &str = r#"
cbuffer StepCb : register(b0) {
  float4 sA;    // dt, aspect, speed, time
  float4 sPtr;  // pointer x, y, velocity x, y
  float4 sB0;   // shockwave x, y, age, strength
  float4 sB1;
  float4 sCV;   // click whirlpool x, y, strength, radius
  float4 sC;    // pointer on, piece mix, displays, -
  float4 sB2;
  float4 sB3;
  float4 sPump; // sub-bass breathing: amount (+ out, - in), -, -, -
  float4 sDc[3]; // display centres x, y, half w, half h
};
Texture2D<float4> tState : register(t0);
Texture2D tField : register(t1);
Texture2D tFieldB : register(t2);
// The new piece does not take over everywhere at once: it spreads like a tide.
float tide(float2 q, float m, float aspect) {
  float k = vnoise(q * 1.7 + 4.2) * 0.6 + q.x / aspect * 0.4;
  return smoothstep(0.0, 1.0, saturate(m * 1.45 - k * 0.45));
}
float2 shock(float2 p, float4 B) {
  if (B.z > 3.0) return 0.0;
  float2 d = p - B.xy;
  float r = length(d) + 1e-4;
  float x = (r - B.z * 0.38) * 7.0;
  return d / r * exp(-x * x) * B.w * exp(-B.z * 1.1);
}
float4 psStep(VO i) : SV_Target {
  int2 tc = int2(i.pos.xy);
  float4 s = tState.Load(int3(tc, 0));
  float2 p = s.xy;
  float seed = floor(s.w);
  float life = frac(s.w);
  float aspect = sA.y;
  float2 v = tField.SampleLevel(lin, p / float2(aspect, 1.0), 0).xy;
  if (sC.y > 0.0) v = lerp(v, tFieldB.SampleLevel(lin, p / float2(aspect, 1.0), 0).xy, tide(p, sC.y, aspect));
  if (sC.x > 0.0) {
    float2 d = p - sPtr.xy;
    float k = exp(-dot(d, d) / 0.012);
    v += sPtr.zw * k * 14.0 + float2(-d.y, d.x) * k * 9.0;
  }
  v += shock(p, sB0) + shock(p, sB1) + shock(p, sB2) + shock(p, sB3);
  if (sPump.x != 0.0) {
    // the picture breathes with the sub-bass, out from the middle of each display
    float2 acc = 0.0;
    float ws = 0.0;
    [unroll] for (int k = 0; k < 3; k++) {
      if (float(k) < sC.z) {
        float2 e = max(abs(p - sDc[k].xy) - sDc[k].zw, 0.0);
        float w = exp(-dot(e, e) / 0.03) + 1e-6;
        float2 d = p - sDc[k].xy;
        acc += w * d / (length(d) + 0.12);
        ws += w;
      }
    }
    v += acc / max(ws, 1e-6) * sPump.x;
  }
  if (sCV.z != 0.0) {
    float2 e = p - sCV.xy;
    v += float2(-e.y, e.x) * sCV.z * exp(-dot(e, e) / (sCV.w * sCV.w)) / (sCV.w * sCV.w);
  }
  p += v * sA.z * sA.x;
  life += sA.x / (2.5 + 7.5 * hash12(float2(seed, 7.13)));
  float ang = atan2(v.y, v.x);
  if (life >= 1.0 || p.x < -0.03 || p.y < -0.03 || p.x > aspect + 0.03 || p.y > 1.03) {
    float2 r = hash22(float2(tc) * 1.37 + frac(sA.w * 0.731) * 977.0 + seed);
    p = r * float2(aspect, 1.0);
    life = 0.0;
    seed = floor(hash12(float2(tc.yx) * 0.73 + frac(sA.w * 0.37) * 541.0) * 1023.0);
  }
  return float4(p, ang, seed + min(life, 0.999));
}
float4 psZero(VO i) : SV_Target { return 0.0; }
"#;

const DRAW: &str = r#"
cbuffer DrawCb : register(b0) {
  float4 dA;   // state width, aspect, width px, intensity
  float4 dB;   // hue turns A, hue turns B, hue, palette mix
  float4 dC;   // sparkle, monitor shift A, B, pointer on
  float4 dD;   // pointer x, y, target w, h
  float4 dE;   // white share A, B, colour spread A, B
  float4 dF;   // music: sub, bass, mid, high
  float4 dG;   // music: air, glitter amount, glitter seed, kick width
  float4 dH;   // music: white flash, bands on, -, -
  float4 palA[4];
  float4 palB[4];
};
Texture2D<float4> tOld : register(t0);
Texture2D<float4> tNew : register(t1);
struct SO { float4 pos : SV_Position; float3 col : COLOR0; float3 lc : TEXCOORD0; };
float3 pal(float t, bool b) {
  t = frac(t) * 4.0;
  int i = int(t);
  float f = smoothstep(0.0, 1.0, frac(t));
  int k = (i + 1) % 4;
  return b ? lerp(palB[i].rgb, palB[k].rgb, f) : lerp(palA[i].rgb, palA[k].rgb, f);
}
SO vsSeg(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
  SO o;
  uint pw = (uint)dA.x;
  int3 tc = int3(iid % pw, iid / pw, 0);
  float4 a = tOld.Load(tc);
  float4 b = tNew.Load(tc);
  float2 res = dD.zw;
  float H = res.y;
  float2 pa = a.xy * H, pb = b.xy * H;
  float2 dv = pb - pa;
  float L = length(dv);
  float life = frac(b.w);
  float seed = floor(b.w) / 1024.0;
  if (floor(a.w) != floor(b.w) || L > 60.0 || life < frac(a.w)) {
    o.pos = float4(-9, -9, 0, 1); o.col = 0; o.lc = 0; return o;
  }
  float glow = dC.w * exp(-dot(b.xy - dD.xy, b.xy - dD.xy) / 0.02);
  float sp = step(0.82, hash11(seed * 97.0 + float(iid) * 0.013));
  // every particle listens to one of the five bands (its colours go with it, through the
  // seed): the picture lights up in different colours for the kick, the voice, the hats
  int bi = min(int(seed * 5.0), 4);
  float be = bi == 0 ? dF.x : (bi == 1 ? dF.y : (bi == 2 ? dF.z : (bi == 3 ? dF.w : dG.x)));
  float bk = lerp(1.0, 0.6 + be * 0.8, dH.y);
  // hi-hats: a different handful of particles flashes white on each one
  float gl = step(0.95, hash11(seed * 131.7 + dG.z * 17.31 + float(iid) * 0.0007)) * dG.y;
  float wdt = dA.z * (1.0 + dC.x * sp + glow * 0.6 + be * 0.25 * dH.y + dG.w * 0.3 + gl * 0.6);
  float r = wdt * 0.5 + 0.75;
  float2 t = L > 1e-3 ? dv / L : float2(1.0, 0.0);
  float2 nr = float2(-t.y, t.x);
  float along = (vid & 1) ? L + r : -r;
  float side = (vid & 2) ? r : -r;
  float2 pp = pa + t * along + nr * side;
  o.pos = float4(pp.x / res.x * 2.0 - 1.0, 1.0 - pp.y / res.y * 2.0, 0.0, 1.0);
  o.lc = float3(along, side, L);
  // colour by direction of travel (whole turns of the palette: no seam where the angle
  // wraps), shifted gently along the span so each monitor leans to its own colours
  float span = 0.5 - 0.5 * cos(3.14159265 * saturate(b.x / dA.y));
  // (each particle also carries an offset of its own along the palette, so every part of
  // the picture holds several colours at once)
  float tA = seed * dE.z + b.z / 6.2831853 * dB.x + dB.z + glow * 0.18 + span * dC.y;
  float tB = seed * dE.w + b.z / 6.2831853 * dB.y + dB.z + glow * 0.18 + span * dC.z;
  float k = vnoise(b.xy * 1.7 + 4.2) * 0.6 + b.x / dA.y * 0.4;
  float m = smoothstep(0.0, 1.0, saturate(dB.w * 1.45 - k * 0.45));
  float3 c = lerp(pal(tA, false), pal(tB, true), m);
  float l = dot(c, float3(0.2126, 0.7152, 0.0722));
  c = max(lerp(l, c, 1.3), 0.0);
  // a share of the particles burns white, with a breath of their colour left in them
  float wh = step(1.0 - lerp(dE.x, dE.y, m) - dH.x * 0.12, hash11(seed * 61.7 + 3.1));
  c = lerp(c, float3(0.6, 0.62, 0.66) + c * 0.1, max(wh, gl));
  o.col = c * dA.w * (1.0 + glow * 2.5) * smoothstep(0.0, 0.12, life) * smoothstep(1.0, 0.7, life) * (1.0 + sp * dC.x * 0.5) * bk * (1.0 + gl * 1.2);
  return o;
}
float4 psSeg(SO i) : SV_Target {
  float L = i.lc.z;
  float dx = max(-i.lc.x, 0.0) + max(i.lc.x - L, 0.0);
  float d = length(float2(dx, i.lc.y));
  float r = dA.z * 0.5 + 0.75;
  float a = saturate(1.0 - d / r);
  return float4(i.col * a * a, 0.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PieceCb {
    f: [f32; 4],
    g: [f32; 4],
    m: [f32; 4],
    h: [f32; 4],
    s: [f32; 4],
    v: [[f32; 4]; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FieldCb {
    a: PieceCb,
    dc: [[f32; 4]; 3],
    misc: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct StepCb {
    a: [f32; 4],
    ptr: [f32; 4],
    b0: [f32; 4],
    b1: [f32; 4],
    cv: [f32; 4],
    c: [f32; 4],
    b2: [f32; 4],
    b3: [f32; 4],
    pump: [f32; 4],
    dc: [[f32; 4]; 3],
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DrawCb {
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    d: [f32; 4],
    e: [f32; 4],
    f: [f32; 4],
    g: [f32; 4],
    h: [f32; 4],
    pal_a: [[f32; 4]; 4],
    pal_b: [[f32; 4]; 4],
}

#[derive(Clone, Copy)]
struct Wander {
    x: f32,
    y: f32,
    ax: f32,
    ay: f32,
    wx: f32,
    wy: f32,
    ph: f32,
    s: f32,
    r: f32,
}

#[derive(Clone)]
struct Piece {
    f: [f32; 4],
    m: [f32; 4],
    h: [f32; 4],
    single: f32, // 0: a centrepiece per monitor; >0: one centre (its size)
    cy: f32,
    shapes: [f32; 4],
    mon: f32,
    drift: f32,
    pull: f32,
    vort: [Option<Wander>; 4],
    pal: [[f32; 3]; 4],
    speed: f32,
    fade: f32,
    size: f32,
    hue_dir: f32,
    hue_speed: f32,
    bright: f32,
    phase: f32,
    white: f32,
    spread: f32,
}

// Fixed palettes: at most one pink each, most of the wheel covered, white in some.
const PALETTES: [[&str; 4]; 16] = [
    ["#ffffff", "#2ec4ff", "#ffd23f", "#ff4d6d"],
    ["#00ffd0", "#00a8ff", "#a64dff", "#ffe94d"],
    ["#ff9f1c", "#ffe94d", "#2ec4ff", "#7a5cff"],
    ["#ffd23f", "#ff3864", "#00f5a0", "#2d7dff"],
    ["#ff6b00", "#ffe94d", "#ffffff", "#00b4ff"],
    ["#5effff", "#ffffff", "#7a5cff", "#ffb700"],
    ["#ff4d6d", "#ffd166", "#5dff8f", "#4dc9ff"],
    ["#39ff14", "#00ffd5", "#0099ff", "#ffe600"],
    ["#fb5607", "#ffbe0b", "#8338ec", "#3a86ff"],
    ["#ff00c8", "#ff7a00", "#00ff9d", "#00b3ff"],
    ["#fffb00", "#ffffff", "#3dfff5", "#ff7b3d"],
    ["#ffffff", "#7df9ff", "#ff6ec7", "#ffe66d"],
    ["#4cc9f0", "#f1fffa", "#7209b7", "#ffd60a"],
    ["#ffbe0b", "#fb5607", "#ff006e", "#3a86ff"],
    ["#e0fbfc", "#ff595e", "#8ac926", "#1982c4"],
    ["#ffca3a", "#8ac926", "#1982c4", "#6a4c93"],
];
const DUOS: [[&str; 2]; 10] = [
    ["#ff8a00", "#00d1c1"],
    ["#9d4dff", "#ffc93c"],
    ["#ff2a3d", "#f4f6ff"],
    ["#b6ff00", "#7a2cff"],
    ["#ff6f61", "#5dffc3"],
    ["#2f6bff", "#eaf2ff"],
    ["#00ffe1", "#b400ff"],
    ["#ffd700", "#00bfff"],
    ["#ff2e93", "#00e5ff"],
    ["#ffffff", "#ff9f1c"],
];

fn lin(hex: &str) -> [f32; 3] {
    let c = crate::util::hex_color(hex);
    [c[0].powf(2.2), c[1].powf(2.2), c[2].powf(2.2)]
}
/// A colour from hue (0..1), saturation and lightness, in linear light.
fn hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let k = |n: f32| (n + h.rem_euclid(1.0) * 12.0) % 12.0;
    let a = s * l.min(1.0 - l);
    let f = |n: f32| l - a * (k(n) - 3.0).min(9.0 - k(n)).min(1.0).max(-1.0);
    [f(0.0).powf(2.2), f(8.0).powf(2.2), f(4.0).powf(2.2)]
}
fn duo(a: [f32; 3], b: [f32; 3]) -> [[f32; 3]; 4] {
    let up = |c: [f32; 3]| [(c[0] * 1.35 + 0.02).min(1.0), (c[1] * 1.35 + 0.02).min(1.0), (c[2] * 1.35 + 0.02).min(1.0)];
    [a, up(a), b, up(b)]
}

fn is_pink(h: f32) -> bool {
    (0.8..0.99).contains(&h.rem_euclid(1.0))
}

/// Keep a palette from going all pink: one pink hue at most (and often none), the others
/// moved across the wheel.
fn depink(rng: &mut Rng, hues: &mut [f32]) {
    let mut seen = false;
    for h in hues.iter_mut() {
        if is_pink(*h) {
            if seen || rng.chance(0.4) {
                *h += 0.5;
            }
            seen = true;
        }
    }
}

fn make_palette(rng: &mut Rng) -> ([[f32; 3]; 4], bool) {
    let r = rng.f();
    // a pale, almost white colour with a hint of hue h
    let pale = |h: f32| hsl(h, 0.35, 0.9);
    let mut pal = if r < 0.08 {
        let d = DUOS[rng.pick(DUOS.len())];
        return (duo(lin(d[0]), lin(d[1])), true);
    } else if r < 0.3 {
        let p = PALETTES[rng.pick(PALETTES.len())];
        [lin(p[0]), lin(p[1]), lin(p[2]), lin(p[3])]
    } else if r < 0.55 {
        // four hues spread round the wheel, sometimes one of them nearly white
        let h0 = rng.f();
        let st = rng.range(0.2, 0.3);
        let mut h = [h0, h0 + st, h0 + st * 2.0, h0 + st * 3.0];
        for x in h.iter_mut() {
            *x += rng.range(-0.03, 0.03);
        }
        depink(rng, &mut h);
        let mut p = h.map(|h| hsl(h, 1.0, 0.55));
        if rng.chance(0.5) {
            p[rng.pick(4)] = pale(h0);
        }
        p
    } else if r < 0.7 {
        // three hues a quarter apart and white
        let h0 = rng.f();
        let mut h = [h0, h0 + 0.25, h0 + 0.5];
        depink(rng, &mut h);
        [hsl(h[0], 1.0, 0.55), hsl(h[1], 1.0, 0.55), hsl(h[2], 1.0, 0.55), pale(h0 + 0.1)]
    } else if r < 0.85 {
        // triad with a light fourth
        let h0 = rng.f();
        let mut h = [h0, h0 + 0.333, h0 + 0.667, h0 + 0.1];
        depink(rng, &mut h);
        [hsl(h[0], 1.0, 0.55), hsl(h[1], 1.0, 0.55), hsl(h[2], 1.0, 0.55), hsl(h[3], 0.6, 0.8)]
    } else {
        // complementary, split, with a white-hot highlight
        let h0 = rng.f();
        let mut h = [h0, h0 + 0.46, h0 + 0.54];
        depink(rng, &mut h);
        [hsl(h[0], 1.0, 0.55), hsl(h[1], 1.0, 0.55), hsl(h[2], 1.0, 0.6), pale(h0 + 0.04)]
    };
    // shuffle, so the white or light entry is not always in the same place
    for i in (1..4).rev() {
        pal.swap(i, rng.pick(i + 1));
    }
    (pal, false)
}

#[derive(Clone, Copy)]
pub struct Disp {
    pub x: f32,
    pub y: f32,
    pub hw: f32,
    pub hh: f32,
}

/// What the music is doing, as Flux follows it.
struct Au {
    ears: Ears,
    glitter: f32,
    glitter_seed: f32,
    kickw: f32,
    white: f32,
    spot: usize,
}

pub struct Flux {
    field_ps: ID3D11PixelShader,
    step_ps: ID3D11PixelShader,
    zero_ps: ID3D11PixelShader,
    seg_vs: ID3D11VertexShader,
    seg_ps: ID3D11PixelShader,
    field_cb: ID3D11Buffer,
    step_cb: ID3D11Buffer,
    draw_cb: ID3D11Buffer,
    post: Post,
    state: Vec<Tex>,
    cur: usize,
    field: Option<Tex>,
    field_b: Option<Tex>,
    trails: Option<Tex>,
    pw: u32,
    ph: u32,
    w: u32,
    h: u32,
    aspect: f32,
    disps: Vec<Disp>,
    rng: Rng,
    a: Option<Piece>,
    b: Option<Piece>,
    b_t0: f64,
    next_piece: f64,
    bursts: [[f32; 4]; 4],
    burst_at: [f64; 4],
    nb: usize,
    click_v: [f32; 4],
    click_at: f64,
    pulse: f32,
    flash: f32,
    hue: f32,
    hue_target: f32,
    next_idle: f64,
    au: Au,
    flow_t: f64,
    xf: f32,
    mood: f32,
    pub music: Music,
    auto: f32,
    measure_at: f64,
    pub kind_override: Option<u32>,
    pub crossfade: f32,
    pub hold: (f32, f32),
}

/// Pointer, clicks and music for one frame (frame units: 1 = picture height).
#[derive(Default, Clone)]
pub struct Input {
    pub ptr: Option<(f32, f32)>,
    pub ptr_vel: (f32, f32),
    pub clicks: Vec<(f32, f32)>,
    pub audio: Snap,
}

fn wander(rng: &mut Rng, x: f32, y: f32, a: f32) -> Wander {
    Wander { x, y, ax: a, ay: a * 0.7, wx: rng.range(0.04, 0.12), wy: rng.range(0.04, 0.12), ph: rng.range(0.0, 6.3), s: 1.0, r: 1.0 }
}

impl Flux {
    pub fn new(g: &G) -> Result<Flux> {
        let field_src = format!("{NOISE}\n{FIELD}");
        let step_src = STEP.to_string();
        Ok(Flux {
            field_ps: g.ps(&field_src, "psField")?,
            step_ps: g.ps(&step_src, "psStep")?,
            zero_ps: g.ps(&step_src, "psZero")?,
            seg_vs: g.vs(DRAW, "vsSeg")?,
            seg_ps: g.ps(DRAW, "psSeg")?,
            field_cb: g.cb(std::mem::size_of::<FieldCb>())?,
            step_cb: g.cb(std::mem::size_of::<StepCb>())?,
            draw_cb: g.cb(std::mem::size_of::<DrawCb>())?,
            post: {
                let mut p = Post::new(g)?;
                p.bloom = 0.55;
                p.knee = [0.5, 2.0];
                p.spill = 0.15;
                p.ca = 0.0012;
                p.exposure = 1.1;
                p.vignette = 0.32;
                p
            },
            state: vec![],
            cur: 0,
            field: None,
            field_b: None,
            trails: None,
            pw: 512,
            ph: 0,
            w: 0,
            h: 0,
            aspect: 1.0,
            disps: vec![],
            rng: Rng::new(),
            a: None,
            b: None,
            b_t0: 0.0,
            next_piece: 0.0,
            bursts: [[0.0, 0.0, 99.0, 0.0]; 4],
            burst_at: [-99.0; 4],
            nb: 0,
            click_v: [0.0, 0.0, 0.0, 0.18],
            click_at: -99.0,
            pulse: 0.0,
            flash: 0.0,
            hue: 0.0,
            hue_target: 0.0,
            next_idle: 0.0,
            au: Au { ears: Ears::default(), glitter: 0.0, glitter_seed: 0.0, kickw: 0.0, white: 0.0, spot: 0 },
            flow_t: 0.0,
            xf: 16.0,
            mood: 0.0,
            music: Music::default(),
            auto: 1.0,
            measure_at: 0.0,
            kind_override: None,
            crossfade: 16.0,
            hold: (30.0, 60.0),
        })
    }

    /// (Re)build for a picture of w x h pixels showing `disps` (frame units).
    pub fn resize(&mut self, g: &G, w: u32, h: u32, disps: Vec<Disp>, preview: bool) {
        if w == self.w && h == self.h && self.trails.is_some() {
            self.disps = disps;
            return;
        }
        self.w = w;
        self.h = h;
        self.aspect = w as f32 / h as f32;
        self.disps = if disps.is_empty() { vec![Disp { x: self.aspect / 2.0, y: 0.5, hw: self.aspect / 2.0, hh: 0.5 }] } else { disps };
        let area = (w * h) as f32;
        let count = if preview { 24576 } else { (area / 16.0).round().clamp(40000.0, 196608.0) as u32 };
        self.ph = count.div_ceil(self.pw);
        let n = (self.pw * self.ph) as usize;
        let mut init = vec![0f32; n * 4];
        for i in 0..n {
            init[i * 4] = self.rng.f() * self.aspect;
            init[i * 4 + 1] = self.rng.f();
            init[i * 4 + 2] = 0.0;
            init[i * 4 + 3] = (self.rng.f() * 1023.0).floor() + self.rng.f() * 0.99;
        }
        let bytes = unsafe { std::slice::from_raw_parts(init.as_ptr() as *const u8, init.len() * 4) };
        self.state.clear();
        for _ in 0..2 {
            if let Ok(t) = g.tex_init(self.pw, self.ph, DXGI_FORMAT_R32G32B32A32_FLOAT, bytes, self.pw * 16) {
                self.state.push(t);
            }
        }
        let fh = if preview { 64 } else { 128 };
        let fw = ((fh as f32 * self.aspect).round() as u32).max(8);
        self.field = g.tex(fw, fh, DXGI_FORMAT_R16G16_FLOAT).ok();
        self.field_b = g.tex(fw, fh, DXGI_FORMAT_R16G16_FLOAT).ok();
        self.trails = g.tex(w, h, DXGI_FORMAT_R16G16B16A16_FLOAT).ok();
        if let Some(t) = &self.trails {
            g.clear(t, [0.0; 4]);
        }
        self.post.resize(g, w, h);
    }

    fn make_piece(&mut self) -> Piece {
        let rng = &mut self.rng;
        let aspect = self.aspect;
        let multi = self.disps.len() > 1;
        let mood = self.mood;
        let kind = self.kind_override.unwrap_or_else(|| {
            // loud, fast music leans to the lively kinds, quiet music to the flowing ones
            const BASE: [f32; 15] = [0.08, 0.08, 0.07, 0.06, 0.08, 0.05, 0.07, 0.07, 0.09, 0.07, 0.07, 0.05, 0.06, 0.09, 0.06];
            const LIVELY: [f32; 15] = [-1.0, 1.0, -1.0, -0.5, 1.0, 1.0, 1.0, -1.0, 0.0, -0.5, -0.5, 1.0, 1.0, -1.0, 1.0];
            let w: Vec<f32> = (0..15).map(|i| BASE[i] * (1.0 + mood * LIVELY[i]).max(0.15)).collect();
            rng.weighted(&w) as u32
        });
        // sometimes a second kind shows through in drifting patches
        let mut h = [0.0f32; 4];
        if self.kind_override.is_none() && rng.chance(0.4) {
            let pool = [0u32, 2, 7, 13, 14, 1, 9, 3];
            let mut k2 = pool[rng.pick(pool.len())];
            if k2 == kind {
                k2 = if kind == 0 { 13 } else { 0 };
            }
            h = [k2 as f32, rng.range(0.35, 0.8), rng.range(0.6, 1.6), 0.0];
        }
        let centred = matches!(kind, 1 | 3 | 8 | 9 | 12);
        // one centrepiece somewhere on the span, or one per monitor
        let single = if multi && centred && rng.chance(0.3) { rng.range(0.7, 1.0) } else { 0.0 };
        let cx = rng.range(aspect * 0.25, aspect * 0.75);
        let cy = rng.range(0.4, 0.6);
        let mut vort: [Option<Wander>; 4] = [None; 4];
        let nv = rng.pick(5);
        for (i, v) in vort.iter_mut().enumerate() {
            if i < nv {
                *v = Some(Wander {
                    x: rng.range(0.15, aspect - 0.1),
                    y: rng.range(0.15, 0.85),
                    ax: rng.range(0.05, 0.35),
                    ay: rng.range(0.04, 0.25),
                    wx: rng.range(0.05, 0.25),
                    wy: rng.range(0.05, 0.25),
                    ph: rng.range(0.0, 6.3),
                    s: rng.sign() * rng.range(0.012, 0.04),
                    r: rng.range(0.1, 0.32),
                });
            }
        }
        if kind == 4 || kind == 6 {
            let n = (if multi { self.disps.len() } else { 2 }).max(2 + rng.pick(3));
            for i in 0..4 {
                let base = match self.disps.get(i) {
                    Some(d) if multi => {
                        let (x, y, a) = (d.x + rng.range(-0.25, 0.25) * d.hw, d.y + rng.range(-0.2, 0.2), rng.range(0.02, 0.1));
                        wander(rng, x, y, a)
                    }
                    _ => {
                        let (x, y, a) = (rng.range(0.2, aspect - 0.15), rng.range(0.2, 0.8), rng.range(0.03, 0.2));
                        wander(rng, x, y, a)
                    }
                };
                vort[i] = if i < n { Some(Wander { s: if kind == 4 { if i % 2 == 1 { -1.0 } else { 1.0 } } else { 1.0 }, r: 1.0, ..base }) } else { None };
            }
        }
        if kind == 10 {
            let (a, b) = if multi { (self.disps[0], self.disps[1]) } else { (Disp { x: aspect * 0.3, y: 0.5, hw: 0.4, hh: 0.4 }, Disp { x: aspect * 0.7, y: 0.5, hw: 0.4, hh: 0.4 }) };
            let spin = rng.sign();
            let wa = wander(rng, a.x, a.y, 0.03);
            let wb = wander(rng, b.x, b.y, 0.03);
            vort = [Some(Wander { s: spin, r: a.hh * 1.15, ..wa }), Some(Wander { s: -spin, r: b.hh * 1.15, ..wb }), None, None];
        }
        let sh = rng.pick(5) as f32;
        let same = rng.chance(0.35);
        let shapes = [sh, if same { sh } else { rng.pick(5) as f32 }, if same { sh } else { rng.pick(5) as f32 }, rng.range(0.5, 0.72)];
        let (pal, is_duo) = make_palette(rng);
        let f = [if kind == 2 { rng.range(0.35, 1.1) } else { rng.range(0.45, 1.7) }, rng.range(0.03, 0.12), if rng.chance(0.5) { rng.range(0.15, 0.5) } else { 0.0 }, rng.range(0.0, std::f32::consts::TAU)];
        let m = [kind as f32, cx, rng.range(0.2, 0.6), rng.sign()];
        Piece {
            f,
            m,
            h,
            single,
            cy,
            shapes,
            mon: if rng.chance(0.65) { if is_duo { 0.5 } else { rng.range(0.25, 0.5) } } else { 0.0 },
            drift: if rng.chance(0.4) { rng.range(0.05, 0.3) } else { 0.0 },
            pull: if rng.chance(0.4) { rng.range(0.3, 1.2) } else { 0.0 },
            vort,
            pal,
            speed: rng.range(0.12, 0.27),
            fade: rng.range(0.93, 0.985),
            size: rng.range(1.0, 1.9),
            hue_dir: [1.0, 1.0, 1.0, 2.0][rng.pick(4)],
            hue_speed: rng.sign() * rng.range(0.002, 0.03),
            bright: rng.range(1.0, 1.4),
            phase: rng.range(0.0, 100.0),
            white: if is_duo { rng.range(0.05, 0.1) } else { rng.range(0.07, 0.16) },
            spread: rng.range(0.3, 0.5),
        }
    }

    /// The piece's constants at time `t`; `flow` is the field's own clock (it runs faster
    /// with the music) and `mid` stirs the flow up.
    fn piece_cb(p: &Piece, t: f64, flow: f64, mid: f32) -> PieceCb {
        let mut v = [[0.0f32; 4]; 4];
        for (i, w) in p.vort.iter().enumerate() {
            if let Some(w) = w {
                let tt = t as f32;
                v[i] = [w.x + (tt * w.wx + w.ph).sin() * w.ax, w.y + (tt * w.wy + w.ph * 1.3).cos() * w.ay, w.s * (1.0 + mid * 0.8), w.r];
            }
        }
        let mut f = p.f;
        f[2] += mid * 0.35;
        PieceCb {
            f,
            g: [p.drift, ((flow * p.f[1] as f64 + p.phase as f64) % 4096.0) as f32, p.pull, p.single],
            m: p.m,
            h: [p.h[0], p.h[1], p.h[2], p.cy],
            s: p.shapes,
            v,
        }
    }

    fn burst(&mut self, x: f32, y: f32, strength: f32, t: f64) {
        self.bursts[self.nb] = [x, y, 0.0, strength];
        self.burst_at[self.nb] = t;
        self.nb = (self.nb + 1) % 4;
    }

    /// Somewhere for a hit to land: the middle of a display, a whirlpool, or anywhere.
    fn hit_spot(&mut self) -> (f32, f32) {
        self.au.spot += 1;
        let n = self.disps.len();
        let k = self.au.spot % (n + 2);
        if k < n {
            let d = self.disps[k];
            return (d.x + self.rng.range(-0.4, 0.4) * d.hw, d.y + self.rng.range(-0.3, 0.3) * d.hh);
        }
        if k == n {
            if let Some(Some(w)) = self.a.as_ref().map(|a| a.vort[self.rng.pick(4)]) {
                return (w.x, w.y);
            }
        }
        (self.rng.range(0.1, self.aspect - 0.1), self.rng.range(0.15, 0.85))
    }

    /// Advance by `dt` seconds (time `t`) and draw the finished picture into `out`.
    /// Start crossfading to a new pattern right away.
    pub fn change_soon(&mut self) {
        self.next_piece = 0.0;
    }

    pub fn frame(&mut self, g: &G, t: f64, dt: f32, input: &Input, out: &ID3D11RenderTargetView, ow: u32, oh: u32) {
        if self.trails.is_none() || self.state.len() < 2 || self.field.is_none() {
            return;
        }
        let dt = dt.clamp(0.001, 1.0 / 30.0);
        let snap = input.audio;
        let heard = self.au.ears.listen(&snap, &self.music, dt);
        let (e, hit, beat, drop) = (heard.e, heard.hit, heard.beat, heard.drop);
        let on = self.au.ears.on;
        // with music the pieces change on the music: after 32-64 beats, at the start of a
        // phrase, crossfading over 8 beats; at once (over 2) when the music drops
        let synced = on > 0.5 && snap.conf > 0.15;
        let beat_s = 60.0 / snap.bpm.clamp(60.0, 200.0);
        self.mood = if on > 0.5 { ((snap.energy - 0.45) * 1.6 + (snap.bpm - 115.0) / 60.0).clamp(-0.8, 0.8) } else { -0.3 };
        let hold = |rng: &mut Rng, h: (f32, f32)| -> f64 {
            if synced {
                (beat_s * [32.0, 48.0, 64.0][rng.pick(3)]).clamp(12.0, 50.0) as f64
            } else {
                rng.range(h.0, h.1) as f64
            }
        };
        if self.a.is_none() {
            self.a = Some(self.make_piece());
            self.next_piece = t + hold(&mut self.rng, self.hold);
            self.next_idle = t + 4.0;
        }
        if self.b.is_none() {
            let due = t > self.next_piece || t < self.next_piece - 400.0;
            let phrase = beat && snap.beats % 16 == 0;
            let start = if drop {
                Some((beat_s * 2.0).clamp(0.8, 2.0))
            } else if synced && due {
                // wait for a phrase to start (but not for ever)
                if phrase || t > self.next_piece + 24.0 {
                    Some((beat_s * 8.0).clamp(3.0, 9.0))
                } else {
                    None
                }
            } else if due {
                Some(self.crossfade)
            } else {
                None
            };
            if let Some(xf) = start {
                self.b = Some(self.make_piece());
                self.b_t0 = t;
                self.xf = if self.crossfade < 16.0 { self.crossfade.min(xf) } else { xf };
            }
        }
        let mut mix = 0.0f32;
        if self.b.is_some() {
            mix = ((t - self.b_t0) as f32 / self.xf).clamp(0.0, 1.0);
            if mix >= 1.0 || t < self.b_t0 {
                self.a = self.b.take();
                mix = 0.0;
                self.next_piece = t + hold(&mut self.rng, self.hold);
            }
        }
        // smootherstep: no visible start or end to the change
        let sm = mix * mix * mix * (mix * (mix * 6.0 - 15.0) + 10.0);
        let a = self.a.clone().unwrap();
        let b = self.b.clone();
        let cur = |f: fn(&Piece) -> f32| -> f32 {
            match &b {
                Some(b) => f(&a) + (f(b) - f(&a)) * sm,
                None => f(&a),
            }
        };

        // ---- reactions
        // kick: a shockwave from somewhere new, the lines swell, a flash
        if let Some(k) = hit[0] {
            let (x, y) = self.hit_spot();
            self.burst(x, y, (0.7 + k * 1.9).min(3.2), t);
            self.pulse = self.pulse.max((0.55 + k * 0.5).min(1.4));
            self.flash = self.flash.max((0.2 + k * 0.35).min(0.9));
            self.au.kickw = self.au.kickw.max(k.min(1.5));
        }
        // snare: a pull inwards, a jump of colour and a breath of white
        if let Some(k) = hit[1] {
            let (x, y) = self.hit_spot();
            self.burst(x, y, -(0.4 + k * 0.8).min(1.4), t);
            self.hue_target += (0.04 + k * 0.08).min(0.2);
            self.au.white = self.au.white.max(k.min(1.2));
        }
        // hi-hat: glitter on a different handful of particles each time
        if let Some(k) = hit[2] {
            self.au.glitter_seed = (self.au.glitter_seed + 1.0) % 977.0;
            self.au.glitter = self.au.glitter.max((0.35 + k * 0.7).min(1.2));
        }
        // the beat clock keeps a gentle pulse between the hits
        if beat {
            self.pulse = self.pulse.max(0.3 * self.music.strength.min(1.5));
        }
        // a drop: everything at once
        if drop {
            self.flash = 1.0;
            self.pulse = 1.4;
            self.hue_target += 0.3;
            self.au.white = 1.2;
            for _ in 0..3 {
                let (x, y) = self.hit_spot();
                self.burst(x, y, 2.6, t);
            }
        }
        for &(cx, cy) in &input.clicks {
            self.burst(cx, cy, 3.0, t);
            self.click_v = [cx, cy, self.rng.sign() * 0.07, self.rng.range(0.12, 0.22)];
            self.click_at = t;
            self.flash = 1.0;
            self.hue_target += 0.2;
        }
        if t > self.next_idle || t < self.next_idle - 60.0 {
            let (x, y, s) = (self.rng.range(0.1, self.aspect - 0.1), self.rng.range(0.15, 0.85), self.rng.range(0.6, 1.4));
            self.burst(x, y, s, t);
            self.next_idle = t + self.rng.range(6.0, 14.0) as f64;
        }
        let punch = self.music.punch;
        self.pulse *= (-dt * (2.5 + 3.5 * punch)).exp();
        self.flash *= (-dt * (2.0 + 2.5 * punch)).exp();
        self.au.kickw *= (-dt * (5.0 + 6.0 * punch)).exp();
        self.au.glitter *= (-dt * 9.0).exp();
        self.au.white *= (-dt * 3.0).exp();
        // the flow runs faster and the colours drift quicker with the mids and the energy
        self.flow_t += (dt * (1.0 + e[2] * 1.2 + snap.energy * on * 0.6)) as f64;
        self.hue_target += cur(|p| p.hue_speed) * dt * (1.0 + e[2] * 1.5);
        self.hue += (self.hue_target - self.hue) * (1.0 - (-dt * 2.0).exp());
        if self.hue.abs() > 64.0 {
            let k = self.hue.floor();
            self.hue -= k;
            self.hue_target -= k;
        }
        for i in 0..4 {
            self.bursts[i][2] = (t - self.burst_at[i]) as f32;
        }
        let cv_age = (t - self.click_at) as f32;
        let cv_s = if (0.0..6.0).contains(&cv_age) { self.click_v[2] * (-cv_age * 0.6).exp() } else { 0.0 };

        // ---- field: one pass per piece (the step blends them)
        let field = self.field.as_ref().unwrap();
        let field_b = self.field_b.as_ref().unwrap();
        let mut dc = [[0.0f32; 4]; 3];
        for (i, d) in self.disps.iter().take(3).enumerate() {
            dc[i] = [d.x, d.y, d.hw, d.hh];
        }
        let flow = self.flow_t;
        let mut fcb = FieldCb { a: Self::piece_cb(&a, t, flow, e[2]), dc, misc: [self.aspect, 0.0, self.disps.len().min(3) as f32, (t % 4096.0) as f32] };
        g.upload(&self.field_cb, &fcb);
        g.pass(&self.field_ps, &field.rtv, field.w, field.h, &[], &[&self.field_cb], &g.blend_none, 1.0);
        if let Some(b) = &b {
            fcb.a = Self::piece_cb(b, t, flow, e[2]);
            fcb.misc[1] = 31.7;
            g.upload(&self.field_cb, &fcb);
            g.pass(&self.field_ps, &field_b.rtv, field_b.w, field_b.h, &[], &[&self.field_cb], &g.blend_none, 1.0);
        }

        // ---- particles
        let (src, dst) = (self.cur, 1 - self.cur);
        let speed = cur(|p| p.speed) * (1.0 + self.pulse * 0.7 + e[1] * 0.35 + e[2] * 0.2 + snap.energy * on * 0.2);
        // the sub-bass breathes: out as it swells, back in as it falls
        let pump = ((self.au.ears.env[0] - self.au.ears.slow[0]) * self.music.gains[0] * self.music.strength * 1.6).clamp(-0.8, 0.8) * on;
        let (ptr_on, px, py) = match input.ptr {
            Some((x, y)) => (1.0, x, y),
            None => (0.0, -9.0, -9.0),
        };
        let scb = StepCb {
            a: [dt, self.aspect, speed, (t % 1000.0) as f32],
            ptr: [px, py, input.ptr_vel.0.clamp(-3.0, 3.0), input.ptr_vel.1.clamp(-3.0, 3.0)],
            b0: self.bursts[0],
            b1: self.bursts[1],
            cv: [self.click_v[0], self.click_v[1], cv_s, self.click_v[3]],
            c: [ptr_on, if b.is_some() { sm } else { 0.0 }, self.disps.len().min(3) as f32, 0.0],
            b2: self.bursts[2],
            b3: self.bursts[3],
            pump: [pump, 0.0, 0.0, 0.0],
            dc,
        };
        g.upload(&self.step_cb, &scb);
        g.pass(&self.step_ps, &self.state[dst].rtv, self.pw, self.ph, &[&self.state[src].srv, &field.srv, &field_b.srv], &[&self.step_cb], &g.blend_none, 1.0);

        // ---- trails: fade in place, then add every particle's path since the last frame
        let trails = self.trails.as_ref().unwrap();
        let fade = cur(|p| p.fade);
        let k60 = dt * 60.0;
        g.pass(&self.zero_ps, &trails.rtv, trails.w, trails.h, &[], &[], &g.blend_mul, fade.powf(k60));
        let count = (self.pw * self.ph) as f32;
        let density = count / (self.w * self.h) as f32;
        let size = cur(|p| p.size) * (self.h as f32 / 1080.0).max(0.6);
        let intensity = 0.14 * (1.0 - fade) / (density * size * size) * cur(|p| p.bright) * (1.0 + e[1] * 0.25 + self.pulse * 0.3 + self.flash * 0.5) * k60 / (1.0 + on * 0.25);
        let mut pal_a = [[0.0f32; 4]; 4];
        let mut pal_b = [[0.0f32; 4]; 4];
        let pb = b.as_ref().unwrap_or(&a);
        for i in 0..4 {
            pal_a[i] = [a.pal[i][0], a.pal[i][1], a.pal[i][2], 0.0];
            pal_b[i] = [pb.pal[i][0], pb.pal[i][1], pb.pal[i][2], 0.0];
        }
        let dcb = DrawCb {
            a: [self.pw as f32, self.aspect, size, intensity],
            b: [a.hue_dir, pb.hue_dir, self.hue, if b.is_some() { sm } else { 0.0 }],
            c: [e[3] * 1.1 + self.flash * 0.5, a.mon, pb.mon, ptr_on],
            d: [px, py, self.w as f32, self.h as f32],
            e: [a.white, pb.white, a.spread, pb.spread],
            f: [e[0], e[1], e[2], e[3]],
            g: [e[4], self.au.glitter * (0.4 + 0.6 * (self.music.gains[4] * self.music.strength).min(1.5)), self.au.glitter_seed, self.au.kickw * 0.8],
            h: [self.au.white * 0.8, on * self.music.strength.min(1.0), 0.0, 0.0],
            pal_a,
            pal_b,
        };
        g.upload(&self.draw_cb, &dcb);
        g.quads(&self.seg_vs, &self.seg_ps, &trails.rtv, trails.w, trails.h, count as u32, &[&self.state[src].srv, &self.state[dst].srv], &[&self.draw_cb], &g.blend_add);
        self.cur = dst;

        // ---- bloom, tone map, and a faint glow of the palette behind it all
        let bloom = self.post.bloom;
        self.post.bloom = bloom * (1.0 + self.pulse * 0.15 + self.flash * 0.15);
        self.post.bloom(g, trails, 1.0);
        // auto exposure: pieces where everything gathers into a few spots would burn out
        // to white, sparse ones would look dim; ease towards a steady overall brightness
        if t - self.measure_at > 0.2 || t < self.measure_at {
            self.measure_at = t;
            if let Some(avg) = self.post.measure(g) {
                let want = (0.09 / avg.max(1e-4)).clamp(0.35, 1.6);
                self.auto += (want - self.auto) * 0.12;
            }
        }
        let exposure = self.post.exposure;
        self.post.exposure = exposure * self.auto;
        let mixc = |i: usize| -> [f32; 3] {
            let c0 = a.pal[i];
            let c1 = pb.pal[i];
            [c0[0] + (c1[0] - c0[0]) * sm, c0[1] + (c1[1] - c0[1]) * sm, c0[2] + (c1[2] - c0[2]) * sm]
        };
        let (c0, c2) = (mixc(0), mixc(2));
        self.post.finish(g, trails, 1.0, out, ow, oh, t as f32, [c0[0], c0[1], c0[2], 0.03], [c2[0], c2[1], c2[2], 0.0]);
        self.post.exposure = exposure;
        self.post.bloom = bloom;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hue (0..1), saturation and value of a linear colour, judged in sRGB.
    fn hsv(c: [f32; 3]) -> (f32, f32, f32) {
        let [r, g, b] = c.map(|x| x.max(0.0).powf(1.0 / 2.2));
        let mx = r.max(g).max(b);
        let mn = r.min(g).min(b);
        let d = mx - mn;
        let s = if mx > 0.0 { d / mx } else { 0.0 };
        let h = if d < 1e-6 {
            0.0
        } else if mx == r {
            ((g - b) / d).rem_euclid(6.0) / 6.0
        } else if mx == g {
            ((b - r) / d + 2.0) / 6.0
        } else {
            ((r - g) / d + 4.0) / 6.0
        };
        (h, s, mx)
    }

    #[test]
    fn palette_stats() {
        let mut rng = Rng::seeded(7);
        let n = 20000;
        let (mut pink, mut white, mut cols, mut mostly_pink, mut duo, mut groups) = (0, 0, 0, 0, 0, 0usize);
        for _ in 0..n {
            let (pal, is_duo) = make_palette(&mut rng);
            duo += is_duo as usize;
            let mut np = 0;
            let mut bins = [false; 6];
            for c in pal {
                let (h, s, v) = hsv(c);
                cols += 1;
                if s < 0.3 && v > 0.75 {
                    white += 1;
                    continue;
                }
                if s > 0.35 && (0.82..0.99).contains(&h) {
                    pink += 1;
                    np += 1;
                }
                if s > 0.35 {
                    bins[((h * 6.0 + 0.5) as usize) % 6] = true;
                }
            }
            if np >= 2 {
                mostly_pink += 1;
            }
            groups += bins.iter().filter(|&&b| b).count();
        }
        let pc = |x: usize, of: usize| 100.0 * x as f32 / of as f32;
        println!(
            "pink colours {:.1}%  white {:.1}%  palettes with 2+ pinks {:.1}%  duos {:.1}%  hue groups per palette {:.2}",
            pc(pink, cols),
            pc(white, cols),
            pc(mostly_pink, n),
            pc(duo, n),
            groups as f32 / n as f32
        );
    }
}
