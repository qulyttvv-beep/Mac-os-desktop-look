// Islands: rocky islands floating over a sea of clouds, one in most cells of a 70-unit
// grid, with grass on top, a waterfall off some of them, and the sky of the time of day.

static const int IC = 70;

// the camera's place in the island grid: the cell it is in and its offset in that cell
int2 camCell() { return int2(fdiv(CI.x, IC), fdiv(CI.z, IC)); }
float2 camOff() { int2 b = camCell(); return float2(CI.x - b.x * IC, CI.z - b.y * IC) + CF.xz; }
float camY() { return float(CI.y) + CF.y; }

struct Isl { float3 c; float R; float D; float4 h; float4 g; bool on; };
Isl island(int2 cell) {
  Isl s;
  s.h = h4(int3(cell.x, 501, cell.y));
  s.g = h4(int3(cell.x, 733, cell.y));
  s.on = s.h.w < 0.42;
  s.R = 6.0 + 24.0 * s.h.x * s.h.x;
  float m = 35.0 - s.R - 3.0;
  float2 cx = float2(cell - camCell()) * IC + 35.0 + (s.h.yz - 0.5) * 2.0 * m - camOff();
  float top = -14.0 + 19.0 * s.g.x;
  s.c = float3(cx.x, top - camY(), cx.y);
  s.D = s.R * (1.3 + 1.1 * s.g.y);
  return s;
}

// distance to an island (camera-relative p), and which part: 0 grass, 1 rock, 2 water
float islandSdf(Isl s, float3 p, out float mat) {
  float3 q = p - s.c;
  float r = length(q.xz);
  float hills = (fbm2(16, p.xz, 2) - 0.5) * 5.0 * smoothstep(s.R, s.R * 0.25, r) - smoothstep(0.7 * s.R, s.R, r) * 1.6;
  float dTop = q.y - hills;
  float k = saturate(-q.y / s.D);
  float rad = s.R * (1.0 - pow(k, 1.4)) + 0.6;
  float rock = (fbm3(8, p, 2) - 0.5) * 5.0 + sin((q.y + camY()) * 1.7 + s.h.x * 9.0) * 0.35;
  float dBody = r - rad - rock * (0.4 + 0.6 * k);
  float d = max(dBody, dTop);
  if (q.y < -s.D) d = max(d, length(q + float3(0, s.D, 0)) - 0.5);
  mat = dTop > dBody - 0.4 ? 0.0 : 1.0;
  // a waterfall off the edge of some islands, down into the clouds
  if (s.g.z < 0.3 && s.R > 10.0) {
    float a = s.g.w * 6.2832;
    float2 wp = float2(sin(a), cos(a)) * (s.R * 0.9);
    float2 dq = q.xz - wp;
    float wd = max(length(dq) - 0.45 - 0.5 * saturate(-q.y * 0.02), q.y - 0.3);
    if (wd < d) { d = wd; mat = 2.0; }
  }
  return d * 0.62;
}

// distance to the island of the cell p is in, and the room left to the cell's edge
float sceneSdf(float3 p, out float mat, out float edge) {
  float2 w = camOff() + p.xz;
  int2 cell = camCell() + int2(floor(w / IC));
  float2 f = w - floor(w / IC) * IC;
  edge = min(min(f.x, IC - f.x), min(f.y, IC - f.y)) + 0.5;
  Isl s = island(cell);
  mat = 1.0;
  if (!s.on) return 1e5;
  // far from the island its bounding cylinder is enough (the noise is the costly part)
  float3 q = p - s.c;
  float low = s.g.z < 0.3 && s.R > 10.0 ? 1e4 : s.D + 1.0;
  float bound = max(max(length(q.xz) - s.R - 3.5, q.y - 4.0), -q.y - low);
  if (bound > 2.5) return bound;
  return islandSdf(s, p, mat);
}

float3 islandNormal(float3 p) {
  float m, e; const float2 k = float2(1, -1) * 0.06;
  return normalize(k.xyy * sceneSdf(p + k.xyy, m, e) + k.yyx * sceneSdf(p + k.yyx, m, e) + k.yxy * sceneSdf(p + k.yxy, m, e) + k.xxx * sceneSdf(p + k.xxx, m, e));
}

// the cloud sea under the islands
float3 cloudSea(float3 rd, float3 L, float3 sunC, float3 amb, float3 sky, out float tc) {
  tc = 1e9;
  float plane = -30.0 - camY();
  if (rd.y >= -0.002) return sky;
  tc = plane / rd.y;
  float3 p = rd * tc;
  float2 drift = SK.yz * 0.6;
  float n = fbm2(64, p.xz + drift, 4);
  float n2 = fbm2(8, p.xz * 1.0 + drift * 1.7, 2);
  float puff = smoothstep(0.25, 0.85, n * 0.8 + n2 * 0.3);
  float lit = saturate(0.45 + 0.7 * (n - 0.5) + 0.4 * L.y);
  float3 c = lerp(amb * 1.1, amb * 1.3 + sunC * lit * 0.6, 0.3 + 0.7 * puff);
  float fog = 1.0 - exp(-tc * 0.0016);
  return lerp(c, sky, fog);
}

float4 ps(VO i) : SV_Target {
  float3 rd = camRay(i.uv);
  float3 L, sunC, amb; float day;
  dayLight(L, sunC, amb, day);
  float3 sky = skyCol(rd, sunDir(), true);
  sky = highClouds(rd, sky, L, sunC, amb, camY());
  // haze where the clouds meet the sky (on the background only)
  sky = lerp(sky, skyCol(float3(rd.x, 0.0, rd.z), sunDir(), false), exp(-abs(rd.y) * 40.0) * 0.35);
  float tc;
  float3 col = cloudSea(rd, L, sunC, amb, sky, tc);
  float tMax = min(tc, 460.0);
  float t = 0.5 + hash12(i.pos.xy) * 0.5;
  float mat = 1.0; bool hit = false;
  for (int k = 0; k < 96 && t < tMax; k++) {
    float3 p = rd * t;
    float e, m;
    float d = sceneSdf(p, m, e);
    if (d < min(0.003 * t + 0.01, 0.8)) { hit = true; mat = m; break; }
    t += min(d, max(e, 0.6));
  }
  if (hit) {
    float3 p = rd * t;
    float3 n = islandNormal(p);
    float3 wp = p + float3(camOff().x, camY(), camOff().y);
    float dif = saturate(dot(n, L));
    float sky2 = 0.6 + 0.4 * n.y;
    float m2, e2;
    float ao = saturate(sceneSdf(p + n * 1.5, m2, e2) / (1.5 * 0.62));
    float3 base;
    if (mat > 1.5) {
      float streak = vnf(float3(wp.x * 2.0, wp.y * 0.25 + T.x * 3.0, wp.z * 2.0));
      base = lerp(float3(0.35, 0.55, 0.75), float3(0.9, 0.95, 1.0), smoothstep(0.35, 0.8, streak));
      dif = dif * 0.6 + 0.4;
    } else if (mat < 0.5 && n.y > 0.45) {
      float v = vn2(4, p.xz);
      float patch = fbm2(32, p.xz, 2);
      base = lerp(float3(0.10, 0.26, 0.04), float3(0.24, 0.42, 0.07), v);
      base = lerp(base, float3(0.04, 0.14, 0.03), smoothstep(0.55, 0.7, patch));   // woods
      base = lerp(base, float3(0.55, 0.45, 0.25), smoothstep(0.6, 0.9, v) * 0.3);
    } else {
      float strata = 0.5 + 0.5 * sin(wp.y * 2.3 + vn(4, p) * 3.0);
      base = lerp(float3(0.26, 0.14, 0.06), float3(0.48, 0.31, 0.16), strata);
      base *= 0.7 + 0.5 * vn(2, p);
    }
    float3 c = base * (sunC * dif + amb * sky2 * (0.25 + 0.75 * ao));
    // a little light by the edge of the waterfalls' mist and the rim against the sun
    c += base * sunC * pow(saturate(1.0 + dot(rd, n)), 3.0) * 0.15 * day;
    float fog = 1.0 - exp(-t * 0.0013);
    col = lerp(c, skyCol(rd, sunDir(), false), fog);
  }
  return float4(finish(col, i.pos.xy), 1);
}
