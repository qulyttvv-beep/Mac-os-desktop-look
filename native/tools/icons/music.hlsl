// Music: a pair of notes, blown up like balloons, on a red plate.
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float3 q = (p - float3(.0, .01, .20)) / 1.12;
  // heads
  float3 a = q - float3(-.29, -.33, 0), b = q - float3(.25, -.24, 0);
  a.xy = rot(a.xy, -.38); b.xy = rot(b.xy, -.38);
  float h = min(length(a * float3(1, 1.30, 1.30)) - .19, length(b * float3(1, 1.30, 1.30)) - .19) * .78;
  // stems and the beam between them
  float s = min(seg3(q, float3(-.140, -.30, 0), float3(-.140, .33, 0)), seg3(q, float3(.400, -.21, 0), float3(.400, .42, 0))) - .048;
  float2 m = q.xy - float2(.130, .375);
  m.y -= m.x * .167;
  float beam = solid(box2(m, float2(.318, .098), .05), q.z, .066, .05);
  r = near(r, float2(smin(smin(h, s, .035), beam, .03) * 1.12, 1));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0xec0f35, 0xff6b7b, p.y), .05, .26);
  return body(hex(0xffffff), .06, .16);
}
