// Neon City: flying slowly up a wide avenue between towers at night; lit windows, neon
// signs, wet streets with light trails of cars, a light rain and fog. The towers stand
// on a grid of 10-unit cells (hashed: their height, width and colours); the avenue keeps
// the cells near x = 0 free. Always night, whatever the time.

static const int BC = 10;

int2 cityBase() { return int2(fdiv(CI.x, BC), fdiv(CI.z, BC)); }
float2 cityOff() { int2 b = cityBase(); return float2(CI.x - b.x * BC, CI.z - b.y * BC) + CF.xz; }
float camHeight() { return float(CI.y) + CF.y; }

// the tower of a cell: x, z half sizes and height (0 when the cell is empty); colour hash
float3 tower(int2 cw, out float4 h) {
  h = h4(int3(cw.x, 919, cw.y));
  if (cw.x >= -2 && cw.x <= 1) return 0;                      // the avenue
  float far = saturate((abs(float(cw.x) + 0.5) - 2.0) / 8.0);
  float tall = 10.0 + 70.0 * pow(h.x, 2.2) + 50.0 * far * h.y;
  if (h.w < 0.08) return 0;                                    // a gap now and then
  return float3(2.2 + 2.3 * h.y, 2.2 + 2.3 * h.z, tall);
}

// colours of neon signs and lights
float3 neon(float k) {
  k = frac(k) * 5.0;
  return k < 1 ? float3(1.0, 0.15, 0.55) : k < 2 ? float3(0.1, 0.8, 1.0) : k < 3 ? float3(0.75, 0.25, 1.0) : k < 4 ? float3(1.0, 0.55, 0.1) : float3(0.2, 1.0, 0.6);
}

struct Hit { float t; float3 n; float3 lp; int2 cw; float4 h; float3 sz; bool tower; };

// walk the grid along the ray, testing the tower of each cell (box with its base at y=0)
Hit trace(float3 ro, float3 rd, float tMax) {
  Hit hit; hit.t = tMax; hit.tower = false; hit.n = float3(0, 1, 0); hit.lp = 0; hit.cw = 0; hit.h = 0; hit.sz = 0;
  float2 o = cityOff() + ro.xz;                                // in cell units * BC from the base cell
  float2 p = o / BC;
  int2 cell = int2(floor(p));
  float2 rdx = rd.xz;
  float2 stp = sign(rdx);
  float2 tdel = BC / max(abs(rdx), 1e-6);
  float2 tmx = (stp * (floor(p) - p) + max(stp, 0.0)) * tdel;
  float tEnter = 0;
  for (int i = 0; i < 64; i++) {
    int2 cw = cityBase() + cell;
    float4 h; float3 sz = tower(cw, h);
    if (sz.z > 0) {
      float2 cc = (float2(cell) + 0.5) * BC - cityOff();       // tower centre, camera-relative
      float3 bmin = float3(cc.x - sz.x, -camHeight(), cc.y - sz.y), bmax = float3(cc.x + sz.x, sz.z - camHeight(), cc.y + sz.y);
      float3 inv = 1.0 / rd;
      float3 t0 = (bmin - ro) * inv, t1 = (bmax - ro) * inv;
      float3 tn = min(t0, t1), tf = max(t0, t1);
      float a = max(max(tn.x, tn.y), tn.z), b = min(min(tf.x, tf.y), tf.z);
      if (a < b && b > 0 && a < hit.t) {
        hit.t = a; hit.tower = true; hit.cw = cw; hit.h = h; hit.sz = sz;
        hit.n = a == tn.x ? float3(-sign(rd.x), 0, 0) : a == tn.y ? float3(0, -sign(rd.y), 0) : float3(0, 0, -sign(rd.z));
        hit.lp = ro + rd * a - float3(cc.x, -camHeight(), cc.y);  // on the tower, from its base centre
        return hit;
      }
    }
    tEnter = min(tmx.x, tmx.y);
    if (tEnter > tMax) break;
    if (tmx.x < tmx.y) { cell.x += int(stp.x); tmx.x += tdel.x; } else { cell.y += int(stp.y); tmx.y += tdel.y; }
  }
  return hit;
}

// a tower's face: rows of windows, some lit, neon bands and signs
float3 facade(Hit hh, float3 rd, float dist) {
  float3 lp = hh.lp; float4 h = hh.h;
  float2 uv = abs(hh.n.x) > 0.5 ? float2(lp.z, lp.y) : float2(lp.x, lp.y);
  if (hh.n.y > 0.5) return float3(0.02, 0.02, 0.03) + neon(h.z * 3.0) * 0.05;   // roofs
  float side = abs(hh.n.x) > 0.5 ? 1.0 : 0.0;
  float2 cellW = float2(1.1, 1.6);
  float2 wi = floor(uv / cellW), wf = frac(uv / cellW);
  float4 wh = h4(int3(int(wi.x) + hh.cw.x * 131 + int(side) * 77, int(wi.y), hh.cw.y * 53 + 1));
  float frame = step(0.14, wf.x) * step(wf.x, 0.86) * step(0.18, wf.y) * step(wf.y, 0.82);
  float lit = step(wh.x, 0.18 + 0.27 * h.y);
  float3 warm = lerp(float3(1.0, 0.72, 0.42), float3(0.55, 0.75, 1.0), step(0.7, wh.y));
  float flick = 0.85 + 0.15 * sin(T.x * (0.5 + wh.z * 2.0) + wh.w * 30.0);
  float3 c = float3(0.012, 0.013, 0.02) + float3(0.02, 0.02, 0.03) * wh.z;
  c += warm * frame * lit * (0.35 + 0.9 * wh.z) * flick;
  // neon bands along some towers, and signs low on the face
  float3 nc = neon(h.z * 3.0 + floor(lp.y / 18.0) * 0.37);
  float band = step(0.72, h.y) * smoothstep(0.455, 0.485, abs(frac(lp.y / 9.0) - 0.5));
  // neon strips up the corners of some towers
  float half = abs(hh.n.x) > 0.5 ? hh.sz.y : hh.sz.x;
  float strip = step(h.z, 0.35) * smoothstep(0.35, 0.05, half - abs(uv.x));
  c += nc * (band + strip) * 1.4;
  float sg = step(0.45, h.x) * step(lp.y, 14.0) * step(6.0, lp.y) * step(abs(uv.x - (h.w - 0.5) * 2.0), 1.6);
  float pulse = 0.75 + 0.25 * sin(T.x * 2.0 + h.x * 20.0);
  c += neon(h.w * 5.0) * sg * 2.2 * pulse * (0.7 + 0.3 * vnf(float3(uv * 3.0, 1.0)));
  // the beacon on top of the tall ones
  return c;
}

// light on the wet street: reflections of the city, car trails in both directions
float3 street(float3 ro, float3 rd, float t, out float3 refl) {
  float3 p = ro + rd * t;
  float2 w = cityOff() + p.xz;                                  // world, from the base cell
  float x = (float(cityBase().x) * BC + w.x);
  float3 c = float3(0.008, 0.009, 0.014);
  // lanes: cars as streaks of light moving along z
  float lane = x / 2.2;
  float li = floor(lane), lf = frac(lane);
  float dir = li < 0.0 ? 1.0 : -1.0;
  if (abs(x) < 18.0) {
    float4 lh = h4(int3(int(li), 404, 0));
    float speed = (10.0 + 12.0 * lh.x) * dir;
    // 20-unit segments along z, each with a car or not; split like the camera
    int zb = fdiv(CI.z, 20);
    float zr = (float(CI.z - zb * 20) + CF.z + p.z) / 20.0 - SK.y * speed * 0.03 + lh.y * 100.0;
    float seg = frac(zr);
    float carOn = step(0.55, h1(int3(zb + int(floor(zr)), int(li), 405)));
    float z = zr * 20.0;
    float trail = smoothstep(0.0, 0.6, seg) * smoothstep(1.0, 0.85, seg) * carOn;
    float3 tc = dir > 0 ? float3(1.0, 0.12, 0.08) : float3(1.0, 0.9, 0.75);
    c += tc * trail * smoothstep(0.42, 0.0, abs(lf - 0.5)) * 1.4;
    // lane markings
    c += float3(0.25, 0.25, 0.22) * step(abs(lf - 0.0), 0.02) * step(0.5, frac(z * 0.25)) * 0.3;
  } else {
    // sidewalks
    c += float3(0.02, 0.02, 0.025);
  }
  // puddles reflect more
  float wet = 0.45 + 0.4 * smoothstep(0.45, 0.7, vn2(4, p.xz));
  refl = float3(rd.x, -rd.y, rd.z);
  return c * (1.0 - wet * 0.5) + wet * 0.0;
}

float3 nightSky(float3 rd) {
  float up = saturate(rd.y);
  float3 c = lerp(float3(0.10, 0.04, 0.12), float3(0.01, 0.012, 0.03), pow(up, 0.5));
  // the glow of the city on low clouds
  c += float3(0.35, 0.12, 0.25) * exp(-up * 6.0) * 0.4;
  float cl = fbm2(512, rd.xz / max(rd.y, 0.05) * 300.0 + SK.yz * 0.5, 3);
  c += float3(0.14, 0.06, 0.12) * smoothstep(0.45, 0.8, cl) * saturate(rd.y * 4.0) * 0.8;
  return c;
}

float4 ps(VO i) : SV_Target {
  float3 rd = camRay(i.uv);
  float3 ro = 0;
  float fogK = 0.0042;
  float3 fogC = float3(0.065, 0.03, 0.075);
  float3 col;
  float tGround = rd.y < 0.0 ? -camHeight() / rd.y : 1e9;
  float tMax = min(tGround, 700.0);
  Hit hh = trace(ro, rd, tMax);
  if (hh.tower) {
    col = facade(hh, rd, hh.t);
    col = lerp(col, fogC, 1.0 - exp(-hh.t * fogK));
  } else if (rd.y < 0.0 && tGround < 700.0) {
    float3 refl;
    col = street(ro, rd, tGround, refl);
    // the reflection: the towers seen from the puddle, blurred by the fog
    float3 rp = rd * tGround;
    Hit rh = trace(rp + float3(0, 0.01, 0), refl, 260.0);
    float3 rc = rh.tower ? facade(rh, refl, rh.t) : nightSky(refl);
    rc = lerp(rc, fogC, 1.0 - exp(-(rh.t) * fogK * 1.4));
    float fres = 0.25 + 0.6 * pow(1.0 - saturate(-rd.y), 4.0);
    col += rc * fres * (0.6 + 0.4 * vn2(2, rp.xz));
    col = lerp(col, fogC, 1.0 - exp(-tGround * fogK));
  } else {
    col = nightSky(rd);
  }
  // rain: thin bright streaks falling fast in front of the camera
  float rx = i.uv.x * 900.0;
  float r = hash12(float2(floor(rx), 3.1));
  float yy = frac(i.uv.y * 1.6 - T.x * (0.9 + 0.8 * r) + r * 13.0);
  float drop = step(0.8, r) * smoothstep(0.0, 0.1, yy) * smoothstep(0.22, 0.1, yy) * smoothstep(0.5, 0.1, abs(frac(rx) - 0.5));
  col += float3(0.45, 0.5, 0.65) * drop * (0.06 + 0.06 * r);
  return float4(finish(col, i.pos.xy), 1);
}
