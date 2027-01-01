// Launchpad: nine little apps, glossy like sweets, on a dark plate.
static const float S = .455;
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float2 k = clamp(round(p.xy / S), -1., 1.);
  float3 q = float3(p.xy - k * S, p.z - .075);
  float2 a = abs(q.xy);
  float d = solid(squircle(q.xy, .172), q.z + .25 * dot(q.xy, q.xy), .085, .05);
  r = near(r, float2(d, 1 + (k.x + 1.) + (1. - k.y) * 3.));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x2c2c33, 0x6d6d78, p.y), .04, .3);
  static const uint C[9] = { 0xff5c50, 0xffc42e, 0x3ad15c, 0x4fc3ff, 0x1a86ff, 0xb35cf0, 0xff9a1f, 0xff3f68, 0x25c98f };
  return body(hex(C[(int)(id - .5)]), .05, .16);
}
