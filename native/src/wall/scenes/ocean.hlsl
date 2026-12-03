// Ocean: drifting low over an open sea under the sky of the time of day. The swell is
// twelve waves of falling size; their phases at the camera come from the CPU (PH, in
// f64 there), their direction, wave number and height in WV; O.w is their summed height.
// Fine ripples come from the noise, foam gathers on the crests.

float waveH(float2 p, int n, float t, out float2 grad) {
  float h = 0; grad = 0;
  for (int i = 0; i < n; i++) {
    float4 w = WV[i];
    // small waves fade out with distance (they would only shimmer there)
    float fade = saturate(2.0 - t * w.z * 0.025);
    float ph = PH[i >> 2][i & 3] + w.z * dot(w.xy, p);
    float e = exp(sin(ph) - 1.0);                                   // sharp crests, flat troughs
    h += w.w * (2.0 * e - 1.0) * fade;
    grad += w.w * 2.0 * e * cos(ph) * w.z * w.xy * fade;
  }
  return h;
}
float waveOnly(float2 p, int n, float t) { float2 g; return waveH(p, n, t, g); }

float4 ps(VO i) : SV_Target {
  float3 rd = camRay(i.uv);
  float3 L, sunC, amb; float day;
  dayLight(L, sunC, amb, day);
  float camH = float(CI.y) + CF.y;
  float3 sky = skyCol(rd, sunDir(), true);
  sky = highClouds(rd, sky, L, sunC, amb, camH);
  float3 col = sky;
  float Hm = max(O.w, 0.5);
  if (rd.y < -0.0005) {
    // between the planes over the highest crest and under the lowest trough: regula falsi
    float tn = max((camH - Hm) / -rd.y, 0.0), tf = min((camH + Hm) / -rd.y, 1500.0);
    float dn = camH + rd.y * tn - waveOnly(rd.xz * tn, 7, tn);
    float df = camH + rd.y * tf - waveOnly(rd.xz * tf, 7, tf);
    float t = tf;
    for (int k = 0; k < 8; k++) {
      if (dn - df < 1e-4) break;
      float tm = lerp(tn, tf, dn / (dn - df));
      float dm = camH + rd.y * tm - waveOnly(rd.xz * tm, 7, tm);
      if (dm < 0.0) { tf = tm; df = dm; } else { tn = tm; dn = dm; }
      t = tm;
    }
    float3 p = rd * t;
    float2 g;
    float h = waveH(p.xz, 12, t, g);
    // ripples from the noise, drifting with the wind
    float rs = saturate(1.0 - t / 120.0);
    float2 rp = p.xz * 1.0 + SK.yz * 1.5, rq = p.xz * 0.37 - SK.zy * 0.8;
    float r0 = vn2(1, rp), rx = vn2(1, rp + float2(0.15, 0)), rz = vn2(1, rp + float2(0, 0.15));
    float q0 = vn2(2, rq), qx = vn2(2, rq + float2(0.3, 0)), qz = vn2(2, rq + float2(0, 0.3));
    g += (float2(rx - r0, rz - r0) / 0.15 * 0.08 + float2(qx - q0, qz - q0) / 0.3 * 0.1) * rs;
    float3 n = normalize(float3(-g.x, 1.0, -g.y));
    float3 r = reflect(rd, n);
    r.y = abs(r.y);
    float fres = 0.02 + 0.98 * pow(1.0 - saturate(dot(n, -rd)), 5.0);
    float3 refl = highClouds(r, skyCol(r, sunDir(), false), L, sunC, amb, camH) * 0.82;
    // the sun (or the moon) on the water
    float sp = pow(saturate(dot(r, L)), 900.0) * 60.0 + pow(saturate(dot(r, L)), 90.0) * 1.2;
    float3 deep = lerp(float3(0.003, 0.01, 0.022), float3(0.004, 0.045, 0.085), day);
    // light through the crests on the side of the sun
    float sss = pow(saturate(dot(rd, L) * 0.5 + 0.5), 3.0) * saturate((h + Hm * 0.2) / (Hm * 1.2)) * day;
    float3 water = deep * (0.4 + 0.6 * saturate(n.y)) + float3(0.02, 0.22, 0.2) * sss * sunC * 0.45 + amb * deep * 2.0;
    float3 c = lerp(water, refl, fres) + sunC * sp * saturate(L.y * 6.0 + 0.3);
    // foam on the high crests
    float foam = smoothstep(Hm * 0.45, Hm * 0.85, h) * smoothstep(0.35, 0.75, vn2(2, p.xz * 1.6 + SK.yz * 2.0));
    c = lerp(c, (sunC * saturate(L.y + 0.2) + amb) * 0.75, foam * 0.8 * saturate(1.0 - t / 400.0));
    // the air between: towards the horizon colour
    float3 hor = skyCol(float3(rd.x, 0.0, rd.z), sunDir(), false);
    col = lerp(c, hor, 1.0 - exp(-t * 0.0017));
  }
  // haze at the horizon
  col = lerp(col, skyCol(float3(rd.x, 0.0, rd.z), sunDir(), false), exp(-abs(rd.y) * 70.0) * 0.3);
  return float4(finish(col, i.pos.xy), 1);
}
