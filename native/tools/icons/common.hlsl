// The shell's icons, baked: the path tracer all of them share. `MacDesktop --bake-icons <dir>
// [key] [samples]` (ui/art.rs) pastes this file and one icon's file together. An icon says
//   float2 map(float3 p)                     how far the nearest part is, and its number
//   Mat mat(float id, float3 p, float3 n)    what that part is made of
// The canvas is -1..1 (y up), a plate's face is at z = 0, the eye looks along -z from far away.
// Light: a wide soft box above in front, a strip behind the top edge that draws the bright
// rims, a quiet studio around. Nothing here is in the program; it only needs the PNGs.
cbuffer Bake : register(b0) {
  float4 uTile; // the tile's x y in the picture, its size, the picture's size
  float4 uPass; // first sample of this pass, samples in it, the rows it covers (from, to)
};
Texture2D<float4> uAcc : register(t0); // the sum so far

// what an icon can set with a #define
#ifndef BOUNCES
#define BOUNCES 6
#endif
#ifndef STRIP
#define STRIP 8.
#endif
#ifndef FRONT
#define FRONT .60
#endif
#ifndef EYE
#define EYE 11.
#endif
#ifndef TILT
#define TILT 0.
#endif
// how far in the lamp begins to fade, seen in a mirror: a hard window or a soft glow
#ifndef LAMP
#define LAMP .82
#endif

static const float PI = 3.14159265;

struct Mat {
  float3 col;   // colour of the body; of the reflection for a metal; of the tint for glass
  float spec;   // how much the lacquer reflects head-on (0.04 plastic, 0 cloth)
  float rough;  // roughness of that lacquer, of a metal or of glass
  float metal;
  float glass;  // light goes through instead of into the body
  float ior;    // of glass; 1 lets light straight on (thin walls)
  float3 glow;  // light of its own
};
Mat body(float3 col, float spec, float rough) { Mat m; m.col = col; m.spec = spec; m.rough = rough; m.metal = 0; m.glass = 0; m.ior = 1; m.glow = 0; return m; }
Mat metal(float3 col, float rough) { Mat m = body(col, 1, rough); m.metal = 1; return m; }
Mat glass(float3 tint, float rough, float ior) { Mat m = body(tint, .04, rough); m.glass = 1; m.ior = ior; return m; }

// ---------------------------------------------------------------- colours
float3 lin3(float3 c) { return pow(max(c, 0.), 2.2); }
float3 hex(uint c) { return lin3(float3((c >> 16) & 255, (c >> 8) & 255, c & 255) / 255.); }
// from `a` at the bottom to `b` at the top of the plate, mixed the way eyes see it
float3 fade(uint a, uint b, float y) {
  float3 p = float3((a >> 16) & 255, (a >> 8) & 255, a & 255) / 255., q = float3((b >> 16) & 255, (b >> 8) & 255, b & 255) / 255.;
  return lin3(lerp(p, q, smoothstep(0., 1., y * .5 + .5)));
}

// ---------------------------------------------------------------- shapes
float2 rot(float2 p, float a) { float s = sin(a), c = cos(a); return float2(c * p.x - s * p.y, s * p.x + c * p.y); }
float box2(float2 p, float2 b, float r) { float2 q = abs(p) - b + r; return min(max(q.x, q.y), 0.) + length(max(q, 0.)) - r; }
float box3(float3 p, float3 b, float r) { float3 q = abs(p) - b + r; return min(max(q.x, max(q.y, q.z)), 0.) + length(max(q, 0.)) - r; }
float seg2(float2 p, float2 a, float2 b) { float2 d = b - a; return length(p - a - d * saturate(dot(p - a, d) / dot(d, d))); }
float seg3(float3 p, float3 a, float3 b) { float3 d = b - a; return length(p - a - d * saturate(dot(p - a, d) / dot(d, d))); }
// arc of radius r around the origin, open by the angle a to each side of "down"
float arc2(float2 p, float r, float a) { p = float2(abs(p.x), -p.y); float2 e = float2(sin(a), cos(a)); return e.y * p.x > e.x * p.y ? length(p - e * r) : abs(length(p) - r); }
float tri2(float2 p, float2 a, float2 b, float2 c) {
  float2 e0 = b - a, e1 = c - b, e2 = a - c, v0 = p - a, v1 = p - b, v2 = p - c;
  float2 q0 = v0 - e0 * saturate(dot(v0, e0) / dot(e0, e0)), q1 = v1 - e1 * saturate(dot(v1, e1) / dot(e1, e1)), q2 = v2 - e2 * saturate(dot(v2, e2) / dot(e2, e2));
  float s = sign(e0.x * e2.y - e0.y * e2.x);
  float2 d = min(min(float2(dot(q0, q0), s * (v0.x * e0.y - v0.y * e0.x)), float2(dot(q1, q1), s * (v1.x * e1.y - v1.y * e1.x))), float2(dot(q2, q2), s * (v2.x * e2.y - v2.y * e2.x)));
  return -sqrt(d.x) * sign(d.y);
}
// a flat shape (its distance d) made solid from z = -h to h, edges rounded by r
float solid(float d, float z, float h, float r) { float2 q = float2(d + r, abs(z) - h + r); return min(max(q.x, q.y), 0.) + length(max(q, 0.)) - r; }
float smin(float a, float b, float k) { float h = max(k - abs(a - b), 0.) / k; return min(a, b) - h * h * k * .25; }
float smax(float a, float b, float k) { return -smin(-a, -b, k); }
float2 near(float2 a, float2 b) { return a.x < b.x ? a : b; }
// |x|^5 + |y|^5 = r^5, the outline of every app icon, as a distance good enough to march
float squircle(float2 p, float r) {
  float2 a = abs(p) / r, a4 = a * a * a * a;
  float k = pow(max(dot(a4, a), 1e-9), .2);
  float2 g = a4 / (k * k * k * k);
  return (k - 1.) * r / max(length(g), .6);
}
// the plate every app stands on: thick, a rounded edge, its face a little convex
float plate(float3 p) { return solid(squircle(p.xy, .92), p.z + .11 + .02 * dot(p.xy, p.xy), .11, .062); }

// ---------------------------------------------------------------- the icon
float2 map(float3 p);
Mat mat(float id, float3 p, float3 n);
#ifdef INSIDE
float3 inside(float3 o, float3 d, float t); // light given off inside glass, along a way of length t
#endif

// ---------------------------------------------------------------- chance
static uint gSeed;
static uint2 gPix;
static uint gI;
uint pcg() { uint s = gSeed; gSeed = s * 747796405u + 2891336453u; uint w = ((s >> ((s >> 28) + 4)) ^ s) * 277803737u; return (w >> 22) ^ w; }
float rnd() { return pcg() * 2.3283064e-10; }
uint mix32(uint x) { x ^= x >> 16; x *= 0x7feb352du; x ^= x >> 15; x *= 0x846ca68bu; x ^= x >> 16; return x; }
// even coverage of two dimensions: a rank-one sequence, moved by a random step per pixel
float2 even(uint dim) {
  static const float2 A[5] = { float2(.75487767, .56984029), float2(.41421356, .73205081), float2(.23606798, .64575131), float2(.31662479, .60555128), float2(.12310563, .35889894) };
  uint h = mix32(gPix.x + gPix.y * 4099u + dim * 7919u);
  return frac(float2(h & 0xffff, h >> 16) / 65536. + A[dim] * float(gI));
}

// ---------------------------------------------------------------- light
static const float3 KEY_P = float3(-.9, 4.2, 3.4);
static const float3 KEY_U = float3(2.3, 0, 0);
static const float3 KEY_N = normalize(float3(.12, -.80, -.62));
static const float3 KEY_V = cross(KEY_N, float3(1, 0, 0)) * 1.25;
static const float3 KEY_L = float3(1., .975, .945) * 11.5;
static const float KEY_A = 4. * 2.3 * length(KEY_V);

float3 studio(float3 o, float3 d, bool key) {
  // floor, walls and ceiling; dim behind the eye, so that a face keeps its own colour, and
  // dark behind and below the icon, so that bottom edges fall away
  float3 c = lerp(float3(.12, .13, .16), float3(.86, .89, .95), smoothstep(-.7, .95, d.y));
  c *= lerp(1., FRONT, smoothstep(.2, 1., d.z));
  c *= lerp(1., .22, smoothstep(.12, -.30, d.y) * smoothstep(.1, -.6, d.z));
  // the strip behind the top edge
  c += STRIP * smoothstep(.16, .55, d.y) * smoothstep(.42, -.10, d.z) * smoothstep(1., .45, abs(d.x));
  if (key) {
    float dn = dot(d, KEY_N);
    if (dn < 0.) {
      float3 q = o + d * (dot(KEY_P - o, KEY_N) / dn) - KEY_P;
      float2 e = abs(float2(dot(q, KEY_U) / dot(KEY_U, KEY_U), dot(q, KEY_V) / dot(KEY_V, KEY_V)));
      c += KEY_L * smoothstep(1., LAMP, e.x) * smoothstep(1., LAMP, e.y) * 1.25;
    }
  }
  return c;
}

float march(float3 o, float3 d, float far, float side) {
  float t = 0.;
  [loop] for (int i = 0; i < 150; i++) {
    float h = map(o + d * t).x * side;
    if (h < 2.5e-4) return t;
    t += h * .93;
    if (t > far) return -1.;
  }
  return t;
}
float3 normal(float3 p) {
  float3 n = 0;
  [loop] for (int i = 0; i < 4; i++) {
    float3 e = .5773 * (2. * float3(((i + 3) >> 1) & 1, (i >> 1) & 1, i & 1) - 1.);
    n += e * map(p + e * 9e-4).x;
  }
  return normalize(n);
}
float3 around(float3 n, float3 v) {
  float s = n.z >= 0. ? 1. : -1., a = -1. / (s + n.z), b = n.x * n.y * a;
  return v.x * float3(1. + s * n.x * n.x * a, s * b, -s * n.x) + v.y * float3(b, s + n.y * n.y * a, -n.y) + v.z * n;
}
float3 toward(float3 n, float2 u) { float r = sqrt(u.x), a = 2. * PI * u.y; return around(n, float3(r * cos(a), r * sin(a), sqrt(max(1. - u.x, 0.)))); }
// a facet of a rough mirror as seen from v (Heitz 2018)
float3 facet(float3 n, float3 v, float a, float2 u) {
  float s = n.z >= 0. ? 1. : -1., q = -1. / (s + n.z), b = n.x * n.y * q;
  float3 X = float3(1. + s * n.x * n.x * q, s * b, -s * n.x), Y = float3(b, s + n.y * n.y * q, -n.y);
  float3 w = normalize(float3(a * dot(v, X), a * dot(v, Y), dot(v, n)));
  float l = dot(w.xy, w.xy);
  float3 T1 = l > 1e-9 ? float3(-w.y, w.x, 0) / sqrt(l) : float3(1, 0, 0), T2 = cross(w, T1);
  float r = sqrt(u.x), p = 2. * PI * u.y, t1 = r * cos(p), t2 = r * sin(p), k = .5 * (1. + w.z);
  t2 = (1. - k) * sqrt(max(1. - t1 * t1, 0.)) + k * t2;
  float3 h = t1 * T1 + t2 * T2 + sqrt(max(1. - t1 * t1 - t2 * t2, 0.)) * w;
  h = normalize(float3(a * h.x, a * h.y, max(h.z, 1e-5)));
  return X * h.x + Y * h.y + n * h.z;
}
float mask(float c, float a) { float a2 = a * a; return 2. * c / (c + sqrt(a2 + (1. - a2) * c * c)); }

// Colour (premultiplied) and coverage along one ray from the eye.
float4 trace(float3 o, float3 d) {
  float3 L = 0, T = 1;
  bool seen = false, key = true; // something solid was met; the key light may be seen
  float side = 1.;
  [loop] for (int b = 0; b < BOUNCES; b++) {
    float t = march(o, d, b == 0 ? 6. : 4.5, side);
#ifdef INSIDE
    if (side < 0. && t > 0.) L += T * inside(o, d, t);
#endif
    if (t < 0.) {
      if (!seen) return float4(L, 1. - dot(T, .3333)); // only glass was on the way: what is behind shows
      L += T * studio(o, d, key);
      break;
    }
    float3 p = o + d * t, n = normal(p) * side;
    Mat m = mat(map(p).y, p, n);
    float3 v = -d;
    float nv = saturate(dot(n, v)), a = max(m.rough * m.rough, 1e-3);
    float2 u = b < 2 ? even(1 + b * 2) : float2(rnd(), rnd());
    L += T * m.glow;
    float3 f0 = lerp(m.spec.xxx, m.col, m.metal);
    float3 h = facet(n, v, a, u);
    float vh = saturate(dot(v, h));
    if (m.glass > 0. && rnd() < m.glass) {
      float eta = side > 0. ? 1. / m.ior : m.ior;
      float k = 1. - eta * eta * (1. - vh * vh);
      float F = k < 0. ? 1. : .04 + .96 * pow(1. - (eta > 1. ? sqrt(max(k, 0.)) : vh), 5.);
      if (m.ior < 1.01) F = side > 0. ? .04 + .96 * pow(1. - vh, 5.) : 0.;
      float pr = b == 0 && F < 1. ? max(F, .25) : F;
      if (rnd() < pr) { T *= F / pr; d = reflect(d, h); o = p + n * 1.5e-3; seen = seen || side > 0.; key = true; }
      else {
        T *= (1. - F) / max(1. - pr, 1e-3);
        d = m.ior < 1.01 ? normalize(d + (h - n) * -.9) : normalize(eta * d + (eta * vh - sqrt(max(k, 0.))) * h);
        o = p - n * 1.5e-3; side = -side; T *= m.col; key = true;
      }
      continue;
    }
    seen = true;
    float3 F = f0 + (1. - f0) * pow(1. - nv, 5.) * (1. - .7 * m.rough);
    float pf = m.metal > .5 ? 1. : m.spec <= 0. ? 0. : clamp(max(F.x, max(F.y, F.z)) * 2., .12, .9);
    if (rnd() < pf) {
      float3 l = reflect(d, h);
      float nl = dot(n, l);
      if (nl <= 0.) break;
      T *= (f0 + (1. - f0) * pow(1. - vh, 5.) * (1. - .7 * m.rough)) * mask(nl, a) / pf;
      d = l; key = true;
    } else {
      T *= m.col * (1. - F) / (1. - pf);
      float2 w = b < 2 ? even(2 + b * 2) : float2(rnd(), rnd());
      float3 q = KEY_P + KEY_U * (w.x * 2. - 1.) + KEY_V * (w.y * 2. - 1.) - p;
      float r2 = dot(q, q), r = sqrt(r2);
      q /= r;
      float c = dot(n, q), cl = dot(q, -KEY_N);
      cl = abs(cl);
      if (c > 0. && march(p + n * 1.5e-3, q, 3.2, 1.) < 0.) L += T * KEY_L * c * cl * KEY_A / (PI * r2);
      d = toward(n, b < 2 ? u : float2(rnd(), rnd())); key = false;
    }
    o = p + n * 1.5e-3;
    if (b > 2) { float q = saturate(max(T.x, max(T.y, T.z))); if (rnd() > q) break; T /= max(q, 1e-3); }
  }
  return float4(min(L, 30.), 1.);
}

// the ray through a spot of the picture (0..1): a long lens, so that what stands out of the
// plate comes a little closer
void eye(float2 uv, out float3 o, out float3 d) {
  float2 q = uv * 2. - 1.;
  float3 e = float3(0, 0, EYE);
  d = normalize(float3(q.x, -q.y, 0) - e); o = e + d * ((e.z - 1.6) / -d.z);
  o.yz = rot(o.yz, -TILT); d.yz = rot(d.yz, -TILT); // TILT: seen from above by so much
}
float4 psBake(VO i) : SV_Target {
  gPix = uint2(i.pos.xy) + uint2(uTile.xy);
  float4 sum = uAcc.Load(int3(i.pos.xy, 0));
  if (i.pos.y < uPass.z || i.pos.y > uPass.w) return sum;
  [loop] for (uint s = 0; s < (uint)uPass.y; s++) {
    gI = (uint)uPass.x + s;
    gSeed = mix32(gPix.x + gPix.y * 8191u) ^ mix32(gI * 2654435761u + 77u);
    float3 o, d;
    eye((gPix + even(0)) / uTile.w, o, d);
    sum += trace(o, d);
  }
  return sum;
}
