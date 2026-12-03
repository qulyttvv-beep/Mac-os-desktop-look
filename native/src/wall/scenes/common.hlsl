// Shared by the 3D wallpapers. Positions are split: the camera's whole part (CI, exact
// integers) and fraction (CF); a shader works in camera-relative floats and hashes
// whole cells as integers, so nothing loses precision however far the camera has gone
// (days of flight) and the world never repeats.
cbuffer SceneCb : register(b0) {
  float4 R;      // w, h, w/h, horizontal field of view (radians, over the whole span)
  float4 T;      // time (wrapped), sun elevation, sun azimuth, bass
  float4 CF;     // camera position: fraction (or small offset); w: loudness
  int4   CI;     // camera position: whole part; w: seed
  float4 O;      // yaw, pitch, roll, misc
  float4 PH[4];  // phases worked out on the CPU (wave and path phases)
  float4 SK;     // local time of day 0..1, cloud drift x, z, misc
  float4 WV[16]; // ocean waves: direction xz, wave number, amplitude
};

uint hsh(int3 c) {
  uint h = uint(c.x) * 0x8da6b343u ^ uint(c.y) * 0xd8163841u ^ uint(c.z) * 0xcb1ab31fu ^ uint(CI.w) * 0x9e3779b9u;
  h ^= h >> 16; h *= 0x7feb352du; h ^= h >> 15; h *= 0x846ca68bu; h ^= h >> 16;
  return h;
}
float h1(int3 c) { return float(hsh(c)) * (1.0 / 4294967296.0); }
float4 h4(int3 c) {
  uint a = hsh(c), b = a * 0x2c1b3c6du + 0x297a2d39u, d = b * 0x2c1b3c6du + 0x297a2d39u, e = d * 0x2c1b3c6du + 0x297a2d39u;
  return float4(a, b ^ (b >> 15), d ^ (d >> 13), e ^ (e >> 16)) * (1.0 / 4294967296.0);
}
int fdiv(int a, int n) { return a >= 0 ? a / n : -((-a + n - 1) / n); }
int3 fdiv3(int3 a, int n) { return int3(fdiv(a.x, n), fdiv(a.y, n), fdiv(a.z, n)); }

// value noise at the integer lattice point b plus q (q small)
float vnq(int3 b, float3 q) {
  float3 fl = floor(q); int3 c = b + int3(fl); float3 f = q - fl;
  float3 u = f * f * (3.0 - 2.0 * f);
  float a = h1(c), bb = h1(c + int3(1, 0, 0)), cc = h1(c + int3(0, 1, 0)), d = h1(c + int3(1, 1, 0));
  float e = h1(c + int3(0, 0, 1)), ff = h1(c + int3(1, 0, 1)), g = h1(c + int3(0, 1, 1)), hh = h1(c + int3(1, 1, 1));
  return lerp(lerp(lerp(a, bb, u.x), lerp(cc, d, u.x), u.y), lerp(lerp(e, ff, u.x), lerp(g, hh, u.x), u.y), u.z);
}
float vnq2(int2 b, float2 q) {
  float2 fl = floor(q); int2 c = b + int2(fl); float2 f = q - fl;
  float2 u = f * f * (3.0 - 2.0 * f);
  return lerp(lerp(h1(int3(c, 7)), h1(int3(c + int2(1, 0), 7)), u.x), lerp(h1(int3(c + int2(0, 1), 7)), h1(int3(c + int2(1, 1), 7)), u.x), u.y);
}
// Value noise from a 32^3 texture of random values (wrapping), much cheaper than hashing
// eight corners. The lattice is anchored to the world: the camera's whole part is taken
// modulo the texture's period as an exact integer first, so it stays precise.
Texture3D<float> NZ : register(t0);
SamplerState wrapS : register(s2);
float nzs(float3 q) {
  float3 i = floor(q), f = q - i;
  f = f * f * (3.0 - 2.0 * f);
  return NZ.SampleLevel(wrapS, (i + f + 0.5) / 32.0, 0);
}
float3 seedOff() { return float3(CI.w & 31, (CI.w >> 5) & 31, (CI.w >> 10) & 31); }
// noise with cells of n world units at camera-relative p (n a power of two, so the
// camera's whole part modulo the period is a mask, exact for negative values too)
float vn(int n, float3 p) {
  int P = 32 * n;
  int3 m = CI.xyz & (P - 1);
  return nzs((float3(m) + CF.xyz + p) / float(n) + seedOff());
}
float vn2(int n, float2 p) {
  int P = 32 * n;
  int2 m = CI.xz & (P - 1);
  float2 q = (float2(m) + CF.xz + p) / float(n) + seedOff().xz;
  return nzs(float3(q.x, 7.0, q.y));
}
// fractal noise from cells of n units down to n / 2^(oct-1) (n a power of two)
float fbm3(int n, float3 p, int oct) {
  float v = 0, a = 0.5, s = 0;
  for (int i = 0; i < oct; i++) { v += a * vn(max(n >> i, 1), p + float3(i * 17.3, i * -9.1, i * 5.7)); s += a; a *= 0.5; }
  return v / s;
}
float fbm2(int n, float2 p, int oct) {
  float v = 0, a = 0.5, s = 0;
  for (int i = 0; i < oct; i++) { v += a * vn2(max(n >> i, 1), p + float2(i * 17.3, i * -9.1)); s += a; a *= 0.5; }
  return v / s;
}
// smooth noise on small float coordinates (things that do not travel)
float vnf(float3 p) {
  float3 i = floor(p), f = frac(p); float3 u = f * f * (3.0 - 2.0 * f);
  int3 c = int3(i) + int3(1000, 2000, 3000);
  float a = h1(c), b = h1(c + int3(1, 0, 0)), cc = h1(c + int3(0, 1, 0)), d = h1(c + int3(1, 1, 0));
  float e = h1(c + int3(0, 0, 1)), ff = h1(c + int3(1, 0, 1)), g = h1(c + int3(0, 1, 1)), hh = h1(c + int3(1, 1, 1));
  return lerp(lerp(lerp(a, b, u.x), lerp(cc, d, u.x), u.y), lerp(lerp(e, ff, u.x), lerp(g, hh, u.x), u.y), u.z);
}
float fbmf(float3 p, int oct) {
  float v = 0, a = 0.5, s = 0;
  for (int i = 0; i < oct; i++) { v += a * vnf(p); s += a; a *= 0.5; p = p * 2.03 + float3(1.7, -3.1, 2.3); }
  return v / s;
}

// A cylindrical panorama over the whole span: x is an angle, y a perspective height; then
// roll, pitch and yaw of the camera.
float3 camRay(float2 uv) {
  float a = (uv.x - 0.5) * R.w;
  float y = (0.5 - uv.y) * R.w / R.z;
  float3 d = normalize(float3(sin(a), y, cos(a)));
  float cr = cos(O.z), sr = sin(O.z); d.xy = float2(cr * d.x - sr * d.y, sr * d.x + cr * d.y);
  float cp = cos(O.y), sp = sin(O.y); d.yz = float2(cp * d.y + sp * d.z, -sp * d.y + cp * d.z);
  float cy = cos(O.x), sy = sin(O.x); d.xz = float2(cy * d.x + sy * d.z, -sy * d.x + cy * d.z);
  return d;
}

float3 sunDir() { return normalize(float3(sin(T.z) * cos(T.y), sin(T.y), cos(T.z) * cos(T.y))); }

// A sky through the day: blue by day, orange at the ends, deep blue and stars at night.
float3 skyCol(float3 rd, float3 L, bool withSun) {
  float el = T.y;
  float day = smoothstep(-0.18, 0.25, el), dusk = exp(-pow((el - 0.02) / 0.16, 2.0));
  float up = saturate(rd.y);
  float3 zen = lerp(float3(0.012, 0.018, 0.045), float3(0.10, 0.28, 0.62), day);
  float3 hor = lerp(float3(0.03, 0.04, 0.08), float3(0.55, 0.70, 0.88), day);
  hor = lerp(hor, float3(1.0, 0.45, 0.18), dusk * 0.85);
  float3 c = lerp(hor, zen, pow(up, 0.45));
  float sd = max(dot(rd, L), 0.0);
  c += float3(1.0, 0.55, 0.25) * pow(sd, 6.0) * (0.25 * day + 0.6 * dusk);
  if (withSun) c += float3(1.0, 0.92, 0.8) * smoothstep(0.9993, 0.9997, sd) * 18.0 * saturate(el * 8.0 + 0.5);
  // night: stars and a moon opposite the sun
  float night = 1.0 - smoothstep(-0.25, 0.0, el);
  if (night > 0.0 && rd.y > 0.0) {
    float3 sp = rd * 420.0; int3 c3 = int3(floor(sp)); float4 hs = h4(c3 + int3(0, 0, 999));
    float3 star = float3(c3) + 0.2 + 0.6 * hs.xyz;
    float st = smoothstep(0.075, 0.0, length(sp - star)) * step(0.92, hs.w) * (0.5 + 0.5 * sin(T.x * (1.0 + hs.x * 3.0) + hs.y * 40.0));
    c += float3(0.8, 0.85, 1.0) * st * night * 2.5 * up;
    float3 M = -L; float md = dot(rd, M);
    c += float3(0.85, 0.9, 1.0) * (smoothstep(0.9995, 0.9998, md) * 3.0 + pow(max(md, 0.0), 60.0) * 0.12) * night;
  }
  return c;
}

// light and colours for the time of day: the sun (or the moon at night), its colour, the
// sky's light
void dayLight(out float3 L, out float3 sunC, out float3 amb, out float day) {
  L = sunDir();
  day = smoothstep(-0.15, 0.2, T.y);
  float dusk = exp(-pow((T.y - 0.03) / 0.15, 2.0));
  sunC = lerp(float3(0.10, 0.12, 0.2), lerp(float3(1.35, 1.22, 1.05), float3(1.5, 0.7, 0.35), dusk), day);
  amb = lerp(float3(0.025, 0.035, 0.07), float3(0.30, 0.34, 0.42), day);
  if (T.y < -0.05) L = normalize(-L + float3(0, 0.6, 0));   // the moon lights the night
}

// a layer of clouds high over the sky (at 260 units), drifting with the wind
float3 highClouds(float3 rd, float3 sky, float3 L, float3 sunC, float3 amb, float camH) {
  if (rd.y <= 0.0) return sky;
  float tt = (260.0 - camH) / max(rd.y, 0.03);
  float2 cp = rd.xz * tt + SK.yz * 2.0;
  float cn = fbm2(256, cp, 4);
  float cov = smoothstep(0.5, 0.78, cn) * saturate(rd.y * 6.0);
  float3 cc = lerp(amb * 1.5, sunC * 0.75 + amb, saturate(0.5 + (cn - 0.6) * 2.0 + L.y * 0.3));
  return lerp(sky, cc, cov * 0.85 * exp(-tt * 0.0004));
}

float3 finish(float3 c, float2 px) {
  c = aces(c * 1.05);
  c = pow(c, 1.0 / 2.2);
  c += (hash12(px + frac(T.x * 7.31) * 113.0) - 0.5) / 255.0;
  return c;
}
