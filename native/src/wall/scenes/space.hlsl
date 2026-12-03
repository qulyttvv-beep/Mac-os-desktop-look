// Flight through space: far stars, near stars streaming past (they move with the camera),
// a coloured nebula whose colours drift from region to region, and now and then a planet
// (banded gas giant with rings, or a rocky world with oceans and clouds) passing by.

// near stars: a 3D walk through cells of C units around the camera
float3 nearStars(float3 rd) {
  const int C = 8;
  int3 base = fdiv3(CI.xyz, C);
  float3 p = (float3(CI.xyz - base * C) + CF.xyz) / C;   // camera inside cell (0, 0, 0)
  int3 cell = int3(floor(p));
  float3 stp = sign(rd);
  float3 tdel = 1.0 / max(abs(rd), 1e-6);
  float3 tmax = (stp * (floor(p) - p) + max(stp, 0.0)) * tdel;
  float3 col = 0;
  for (int i = 0; i < 18; i++) {
    int3 cw = base + cell;
    float4 h = h4(cw);
    if (h.w < 0.11) {
      float3 sp = float3(cell) + 0.15 + 0.7 * h.xyz;          // in cells
      float3 rel = (sp - p) * C;                              // world units from the camera
      float t = dot(rel, rd);
      if (t > 0.5) {
        float d = length(rel - rd * t);
        float ang = d / t;
        float b = (0.2 + 1.1 * pow(frac(h.x * 13.1), 3.0)) * (1.0 + 0.6 * T.w);
        float core = exp(-ang * ang * 9e5) * 2.2 + exp(-ang * ang * 4e4) * 0.12;
        float fade = saturate(1.0 - t / 130.0) * saturate(t / 6.0);
        float temp = frac(h.y * 7.7);
        float3 tint = temp < 0.3 ? float3(0.7, 0.8, 1.0) : temp < 0.85 ? float3(1.0, 0.97, 0.92) : float3(1.0, 0.75, 0.5);
        col += tint * core * b * fade;
      }
    }
    // step to the next cell
    if (tmax.x < tmax.y && tmax.x < tmax.z) { cell.x += int(stp.x); tmax.x += tdel.x; }
    else if (tmax.y < tmax.z) { cell.y += int(stp.y); tmax.y += tdel.y; }
    else { cell.z += int(stp.z); tmax.z += tdel.z; }
  }
  return col;
}

// far stars: fixed on the sky (they are too far for the flight to move them)
float3 farStars(float3 rd) {
  float3 c = 0;
  for (int l = 0; l < 2; l++) {
    float sc = l == 0 ? 260.0 : 640.0;
    float3 sp = rd * sc; int3 c3 = int3(floor(sp)); float4 h = h4(c3 + int3(l * 71, 5, 9));
    float3 st = float3(c3) + 0.2 + 0.6 * h.xyz;
    float d = length(sp - st);
    float on = step(l == 0 ? 0.965 : 0.9, h.w);
    float tw = 0.75 + 0.25 * sin(T.x * (0.7 + h.x * 2.0) + h.y * 30.0);
    float3 tint = lerp(float3(0.75, 0.82, 1.0), float3(1.0, 0.88, 0.75), h.z);
    c += tint * smoothstep(0.09, 0.0, d) * on * tw * (l == 0 ? 1.3 : 0.55);
  }
  return c;
}

// the nebula: emission along the ray, its palette changing slowly across space
float3 palette(float k) {
  float3 a = float3(0.55, 0.25, 0.95), b = float3(0.15, 0.75, 0.85), c = float3(1.0, 0.42, 0.25), d = float3(0.9, 0.3, 0.6);
  k = frac(k) * 4.0;
  return k < 1 ? lerp(a, b, k) : k < 2 ? lerp(b, c, k - 1) : k < 3 ? lerp(c, d, k - 2) : lerp(d, a, k - 3);
}
float4 nebula(float3 rd, float jit) {
  float3 acc = 0; float tr = 1.0;
  float t = 8.0 + jit * 16.0;
  for (int i = 0; i < 11; i++) {
    float3 p = rd * t;
    float n = fbm3(128, p, 2);
    float dust = vn(64, p + 300.0);
    float d = pow(smoothstep(0.48, 0.9, n), 1.6) * smoothstep(0.1, 0.75, dust);
    float region = vn(1024, p * 0.5 + 99.0);
    float3 c = palette(region * 2.3 + n * 0.9 + dust * 0.3) * (0.5 + 1.2 * smoothstep(0.62, 0.92, n));
    float dt = 16.0 + t * 0.06;
    acc += c * d * tr * dt * 0.017 * (1.0 + 0.5 * T.w);
    tr *= exp(-d * dt * 0.006);
    t += dt;
  }
  return float4(acc, tr);
}

// planets: one slot every P units of flight, a planet in most of them, off to a side
struct Hit { float t; float3 n; float4 info; };
bool planetAt(int k, out float3 c, out float r, out float4 h) {
  const int P = 900;
  h = h4(int3(k, 31, 77));
  float side = h.x < 0.5 ? -1.0 : 1.0;
  r = 26.0 + 64.0 * h.y;
  c = float3(side * (140.0 + r + 160.0 * h.z) - (float(CI.x) + CF.x), (h.w - 0.5) * 160.0 - (float(CI.y) + CF.y), float(k * P - CI.z) + 450.0 * h.z - CF.z);
  return frac(h.w * 17.0) < 0.45;
}
float3 planetShade(float3 ro, float3 rd, float3 c, float r, float4 h, float t, float3 L, float3 bg) {
  float3 p = ro + rd * t, n = normalize(p - c);
  float dif = saturate(dot(n, L)) * 0.95 + 0.035;
  float3 q = n * 2.0 + h.xyz * 40.0;
  float3 col;
  float kind = frac(h.x * 9.3);
  if (kind < 0.55) {
    // gas giant: bands, turbulence and a hue of its own
    float lat = n.y + 0.08 * fbmf(q * 2.0, 3);
    float band = sin(lat * (14.0 + 16.0 * h.y)) * 0.5 + 0.5;
    float3 a = palette(h.z * 3.0) * 0.9, b = lerp(float3(0.95, 0.88, 0.75), palette(h.w * 5.0), 0.35);
    col = lerp(a, b, band) * (0.75 + 0.25 * fbmf(q * 6.0, 2));
  } else {
    // rocky world: oceans, land, ice caps, clouds
    float land = fbmf(q * 1.5, 5);
    float3 sea = float3(0.03, 0.12, 0.3), ground = lerp(float3(0.22, 0.32, 0.12), float3(0.45, 0.33, 0.2), fbmf(q * 4.0, 2));
    col = land > 0.52 ? ground : sea;
    col = lerp(col, float3(0.9, 0.93, 1.0), smoothstep(0.75, 0.9, abs(n.y)));
    float cl = smoothstep(0.55, 0.75, fbmf(q * 3.0 + T.x * 0.01, 4));
    col = lerp(col, float3(1, 1, 1), cl * 0.85);
  }
  col *= dif;
  // the atmosphere glows at the rim, on the lit side
  float rim = pow(1.0 - saturate(dot(n, -rd)), 3.0);
  col += palette(h.y * 2.0 + 0.3) * rim * (0.25 + 0.9 * saturate(dot(n, L) + 0.3));
  return col;
}
float3 ringShade(float3 ro, float3 rd, float3 c, float r, float4 h, float3 L, inout float tmin, float3 bgcol) {
  if (frac(h.x * 9.3) >= 0.55 || frac(h.y * 5.1) > 0.6) return bgcol;
  float3 nrm = normalize(float3(0.25 * (h.z - 0.5), 1.0, 0.4 * (h.w - 0.5)));
  float dn = dot(rd, nrm);
  if (abs(dn) < 1e-4) return bgcol;
  float t = dot(c - ro, nrm) / dn;
  if (t <= 0.0 || t > tmin) return bgcol;
  float d = length(ro + rd * t - c) / r;
  if (d < 1.35 || d > 2.4) return bgcol;
  float bands = 0.5 + 0.5 * sin(d * 60.0 + h.x * 10.0) * sin(d * 23.0);
  float a = smoothstep(1.35, 1.45, d) * smoothstep(2.4, 2.25, d) * (0.35 + 0.55 * bands);
  float3 rc = lerp(float3(0.85, 0.78, 0.65), palette(h.z * 3.0), 0.3) * (0.35 + 0.65 * saturate(dot(nrm, L) * sign(dn) * -1.0 + 0.4));
  return lerp(bgcol, rc, a);
}

float4 ps(VO i) : SV_Target {
  float3 rd = camRay(i.uv);
  float3 L = normalize(float3(-0.78, 0.3, 0.32));
  float jit = hash12(i.pos.xy);   // fixed per pixel: no shimmer from frame to frame
  float3 col = farStars(rd) * 0.8;
  // a distant sun
  float sd = max(dot(rd, L), 0.0);
  col += float3(1.0, 0.85, 0.65) * (pow(sd, 900.0) * 6.0 + pow(sd, 40.0) * 0.06);
  float4 neb = nebula(rd, jit);
  col = col * neb.w + neb.rgb;
  col += nearStars(rd);
  // planets in the slots around the camera
  int k0 = fdiv(CI.z, 900);
  float tmin = 1e9; float3 pc = 0; float pr = 0; float4 ph = 0; bool hit = false;
  for (int k = k0 - 1; k <= k0 + 2; k++) {
    float3 c; float r; float4 h;
    if (!planetAt(k, c, r, h)) continue;
    float b = dot(c, rd), cc = dot(c, c) - r * r, disc = b * b - cc;
    if (disc > 0.0) {
      float t = b - sqrt(disc);
      if (t > 0.0 && t < tmin) { tmin = t; pc = c; pr = r; ph = h; hit = true; }
    }
    // the planet's faint halo
    float dd = length(c - rd * max(b, 0.0));
    col += palette(h.y * 2.0 + 0.3) * exp(-pow(max(dd - r, 0.0) / (r * 0.18), 2.0)) * 0.06 * step(0.0, b);
  }
  if (hit) col = planetShade(0, rd, pc, pr, ph, tmin, L, col);
  for (int k2 = k0 - 1; k2 <= k0 + 2; k2++) {
    float3 c; float r; float4 h;
    if (planetAt(k2, c, r, h)) col = ringShade(0, rd, c, r, h, L, tmin, col);
  }
  return float4(finish(col, i.pos.xy), 1);
}
