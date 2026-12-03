// Crystal Cave: gliding down an endless winding tunnel; glowing crystals grow out of the
// walls in clusters, a still stream on the floor mirrors them. The tunnel's path is a
// sum of sines whose phases at the camera come from the CPU (PH[0]); CF.xy is the
// camera's offset from the axis, CI.z / CF.z its depth.

static const float4 CA = float4(9.0, 4.0, 3.5, 1.5);
static const float4 CW = float4(0.031, 0.067, 0.023, 0.051);
static const int ZC = 8;

// the tunnel's centre at camera-relative depth z (camera-relative)
float2 pathAt(float z) {
  float4 s = sin(PH[0] + CW * z) * CA;
  return float2(s.x + s.y, s.z + s.w) - CF.xy;
}
// smooth 1D noise along the tunnel, cells of n units
float vnz(int n, float z, int salt) {
  int b = fdiv(CI.z, n);
  float q = (float(CI.z - b * n) + CF.z + z) / float(n);
  float fl = floor(q), f = q - fl; int c = b + int(fl);
  return lerp(h1(int3(c, salt, 9)), h1(int3(c + 1, salt, 9)), f * f * (3.0 - 2.0 * f));
}
float radiusAt(float z) { return 5.0 + 3.0 * vnz(24, z, 3); }

float3 crystalCol(float k) {
  k = frac(k) * 4.0;
  return k < 1 ? float3(0.2, 0.85, 1.0) : k < 2 ? float3(0.7, 0.3, 1.0) : k < 3 ? float3(1.0, 0.35, 0.75) : float3(0.3, 1.0, 0.7);
}

float hexPrism(float3 p, float2 h) {
  const float3 k = float3(-0.8660254, 0.5, 0.57735);
  p = abs(p);
  p.xy -= 2.0 * min(dot(k.xy, p.xy), 0.0) * k.xy;
  float2 d = float2(length(p.xy - float2(clamp(p.x, -k.z * h.x, k.z * h.x), h.x)) * sign(p.y - h.x), p.z - h.y);
  return min(max(d.x, d.y), 0.0) + length(max(d, 0.0));
}

// the crystal cluster of z cell zc: its root on the wall, colour and size; false if none
bool cluster(int zc, out float3 root, out float3 inward, out float4 h) {
  h = h4(int3(zc, 77, 5));
  float zl = float(zc * ZC - CI.z) - CF.z + 1.0 + (ZC - 2.0) * h.x;
  float2 c = pathAt(zl);
  float a = h.y * 6.2832;
  // more of them low on the walls than on the ceiling
  a = lerp(a, -1.5708 + (h.y - 0.5) * 2.6, 0.35);
  float2 dir = float2(cos(a), sin(a));
  root = float3(c + dir * radiusAt(zl) * 1.02, zl);
  inward = float3(-dir, 0.0);
  return h.w < 0.72;
}

// A crystal cluster, worked out once for its z cell: three hexagonal prisms from one root,
// each with its own frame (axis d, across u and v), radius and length.
struct Cl { bool on; float3 root; float3 col; float big; float3 r1, r2; float3 d0, u0, v0, d1, u1, v1, d2, u2, v2; };
void frame3(float3 d, out float3 u, out float3 v) {
  float3 up = abs(d.y) < 0.9 ? float3(0, 1, 0) : float3(1, 0, 0);
  u = normalize(cross(up, d)); v = cross(d, u);
}
Cl makeCl(int zc) {
  Cl c; float3 inward; float4 h;
  c.on = cluster(zc, c.root, inward, h);
  c.big = 0.6 + 1.4 * h.z;
  c.col = crystalCol(h.z * 2.7 + float(zc) * 0.013);
  float3 side = normalize(cross(inward, float3(0, 0, 1)));
  c.r1 = c.root + side * 0.4; c.r2 = c.root - side * 0.4;
  c.d0 = normalize(inward + float3(0, 0.15, 0.25 * (h.x - 0.5))); frame3(c.d0, c.u0, c.v0);
  c.d1 = normalize(inward + side * 0.7 + float3(0, 0, 0.3)); frame3(c.d1, c.u1, c.v1);
  c.d2 = normalize(inward - side * 0.6 - float3(0, 0, 0.2)); frame3(c.d2, c.u2, c.v2);
  return c;
}
// one crystal: a prism along d from the root, its end tapered to a point
float crystal(float3 q, float3 d, float3 u, float3 v, float r, float len) {
  // a capsule around it first: the prism only when close
  float s = clamp(dot(q, d), 0.0, len);
  float cap = length(q - d * s) - r * 1.2;
  [branch] if (cap > 0.25) return cap;
  float3 l = float3(dot(q, u), dot(q, v), dot(q, d));
  float taper = saturate((len - l.z) / (r * 2.2));
  return hexPrism(l - float3(0, 0, len * 0.5), float2(r * (0.15 + 0.85 * taper), len * 0.5));
}
float clDist(Cl c, float3 p) {
  if (!c.on) return 1e4;
  // its bounding sphere is enough from afar
  float bs = length(p - c.root) - 3.0 * c.big - 0.4;
  [branch] if (bs > 0.6) return bs;
  float d = crystal(p - c.root, c.d0, c.u0, c.v0, 0.55 * c.big, 2.8 * c.big);
  d = min(d, crystal(p - c.r1, c.d1, c.u1, c.v1, 0.35 * c.big, 2.2 * c.big));
  d = min(d, crystal(p - c.r2, c.d2, c.u2, c.v2, 0.3 * c.big, 1.8 * c.big));
  return d;
}

// the z cell of a point, and which neighbour is nearer
void zcell(float3 p, out int zc, out int nb) {
  int b = CI.z >> 3;   // ZC = 8: floor division by a shift
  float q = (float(CI.z & 7) + CF.z + p.z) / ZC;
  float fl = floor(q);
  zc = b + int(fl);
  nb = q - fl < 0.5 ? zc - 1 : zc + 1;
}

// the scene: rock (0), water (1), crystal (2), with the clusters A and B nearby
float scene(float3 p, Cl A, Cl B, out float mat, out float3 ccol, out float cdist) {
  float2 c = pathAt(p.z);
  float R = radiusAt(p.z);
  float wall = R - length(p.xy - c) + (fbm3(4, p, 2) - 0.5) * 2.4;
  float water = p.y - (c.y - R * 0.55);
  float d = min(wall, water);
  mat = wall < water ? 0.0 : 1.0;
  float d1 = clDist(A, p), d2 = clDist(B, p);
  cdist = min(d1, d2);
  ccol = d1 < d2 ? A.col : B.col;
  if (cdist < d) { d = cdist; mat = 2.0; }
  return d;
}

float3 caveNormal(float3 p) {
  int zc, nb; zcell(p, zc, nb);
  Cl A = makeCl(zc), B = makeCl(nb);
  float m, cd; float3 cc;
  const float2 k = float2(1, -1) * 0.02;
  float3 n = normalize(k.xyy * scene(p + k.xyy, A, B, m, cc, cd) + k.yyx * scene(p + k.yyx, A, B, m, cc, cd) + k.yxy * scene(p + k.yxy, A, B, m, cc, cd) + k.xxx * scene(p + k.xxx, A, B, m, cc, cd));
  // fine relief of the rock, only in the shading (in the march it would cost many steps)
  const float2 e = float2(1, -1) * 0.08;
  float3 g = e.xyy * vn(1, p + e.xyy) + e.yyx * vn(1, p + e.yyx) + e.yxy * vn(1, p + e.yxy) + e.xxx * vn(1, p + e.xxx);
  return normalize(n - g / (0.08 * 4.0) * 1.1);
}

// light on a surface from the crystal clusters nearby
float3 crystalLight(float3 p, float3 n) {
  int z0, nb; zcell(p, z0, nb);
  float3 L = 0;
  for (int k = -1; k <= 1; k++) {
    float3 root, inward; float4 h;
    if (!cluster(z0 + k, root, inward, h)) continue;
    float big = 0.6 + 1.4 * h.z;
    float3 lp = root + inward * 1.6 * big;
    float3 dv = lp - p; float dd = dot(dv, dv);
    L += crystalCol(h.z * 2.7 + float(z0 + k) * 0.013) * big * saturate(dot(n, dv * rsqrt(dd)) * 0.8 + 0.2) / (1.0 + dd * 0.12);
  }
  return L;
}

float3 march(float3 ro, float3 rd, int steps, float jit, out float t, out float mat, out float3 glow, out float3 ccol) {
  t = 0.05 + jit * 0.35; mat = 0; glow = 0; ccol = 0;
  int za, zb; zcell(ro, za, zb);
  Cl A = makeCl(za), B = makeCl(zb);
  for (int i = 0; i < steps; i++) {
    float3 p = ro + rd * t;
    // the clusters change only when the ray reaches another cell (or half of one)
    int zc, nb; zcell(p, zc, nb);
    [branch] if (zc != za) { if (zc == zb) { Cl tmp = A; A = B; B = tmp; zb = za; za = zc; } else { A = makeCl(zc); za = zc; } }
    [branch] if (nb != zb) { B = makeCl(nb); zb = nb; }
    float m, cd; float3 cc;
    float d = scene(p, A, B, m, cc, cd);
    if (d < 0.004 * t + 0.006) { mat = m; ccol = cc; return ro + rd * t; }
    t += max(d * 0.85, 0.02 + 0.006 * t);
    if (t > 75.0) break;
  }
  mat = -1;
  return ro + rd * t;
}

// the glow of the clusters along a ray up to tEnd, from how near the ray passes each one
// (worked out directly: no steps, so no rings)
float3 glowAlong(float3 ro, float3 rd, float tEnd, int count) {
  int z0, nb; zcell(ro, z0, nb);
  int dir = rd.z >= 0.0 ? 1 : -1;
  float3 g = 0;
  for (int k = -1; k < count; k++) {
    int zc = z0 + k * dir;
    float3 root, inward; float4 h;
    if (!cluster(zc, root, inward, h)) continue;
    float big = 0.6 + 1.4 * h.z;
    float3 c = root + inward * 1.3 * big;
    float s = clamp(dot(c - ro, rd), 0.0, tEnd);
    float3 q = ro + rd * s - c;
    float dd = dot(q, q);
    g += crystalCol(h.z * 2.7 + float(zc) * 0.013) * big * (0.05 / (0.45 + dd * 0.3) + 0.014 / (1.0 + dd * 0.025)) * exp(-s * 0.035);
  }
  return g;
}

float3 shade(float3 p, float3 rd, float mat, float3 ccol, float t) {
  float3 n = caveNormal(p);
  float3 lit = crystalLight(p, n) + float3(0.012, 0.016, 0.03);
  if (mat > 1.5) {
    // a crystal: bright inside, brighter at the edges
    float fr = pow(1.0 - saturate(dot(-rd, n)), 2.0);
    float inner = 0.5 + 0.5 * vnf(p * 1.7 + T.x * 0.05);
    float3 c = ccol * ccol * (0.35 + 0.9 * inner) + lerp(ccol, 1.0, 0.35) * fr * 1.8;
    return c * (0.85 + 0.15 * sin(T.x * 0.7 + p.z));
  }
  float3 rock = float3(0.07, 0.06, 0.075) * (0.35 + 1.3 * vn(2, p) * vn(8, p * 1.3));
  float spec = pow(saturate(dot(reflect(rd, n), normalize(float3(0, 0.5, 1)))), 20.0) * 0.1;
  return rock * lit * 5.0 + lit * spec;
}

float4 ps(VO i) : SV_Target {
  float3 rd = camRay(i.uv);
  float t, mat; float3 glow, ccol;
  float jit = hash12(i.pos.xy);
  float3 p = march(0, rd, 56, jit, t, mat, glow, ccol);
  float3 fogC = float3(0.006, 0.008, 0.016);
  float3 col = fogC;
  if (mat >= 0.0) {
    if (mat > 0.5 && mat < 1.5) {
      // the stream: ripples, and what it mirrors
      float2 w = float2(vnf(float3(p.xz * 1.3, T.x * 0.4)), vnf(float3(p.xz * 1.3 + 7.0, T.x * 0.4))) - 0.5;
      float3 n = normalize(float3(w.x * 0.08, 1.0, w.y * 0.08));
      float3 rr = reflect(rd, n);
      float t2, m2; float3 g2, c2;
      float3 p2 = march(p + n * 0.05, rr, 26, jit, t2, m2, g2, c2);
      float3 rc = m2 >= 0.0 ? shade(p2, rr, m2, c2, t2) : fogC;
      rc = lerp(rc, fogC, 1.0 - exp(-t2 * 0.05)) + glowAlong(p, rr, t2, 4) * 0.6;
      float fres = 0.35 + 0.65 * pow(1.0 - saturate(-rd.y), 5.0);
      col = float3(0.004, 0.006, 0.01) + rc * fres;
    } else {
      col = shade(p, rd, mat, ccol, t);
    }
    col = lerp(col, fogC, 1.0 - exp(-t * 0.045));
  }
  col += glowAlong(0, rd, t, 9) * (0.7 + 0.3 * CF.w);
  return float4(finish(col, i.pos.xy), 1);
}
