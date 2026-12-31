// Lock: a golden padlock with a steel shackle on a slate plate.
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float3 q = p - float3(0, -.17, .20);
  float b = solid(box2(q.xy, float2(.42, .335), .13), q.z + .05 * dot(q.xy, q.xy), .17, .075);
  float key = min(length(q.xy - float2(0, .05)) - .075, seg2(q.xy, float2(0, .03), float2(0, -.13)) - .036);
  b = smax(b, -solid(key, q.z - .17, .07, .01), .015);
  r = near(r, float2(b, 1));
  r = near(r, float2(solid(key + .004, q.z - .07, .03, .005), 3));
  // shackle
  float3 s = p - float3(0, .20, .18);
  float ring = s.y > 0. ? abs(length(s.xy) - .27) : abs(abs(s.x) - .27);
  float d = length(float2(ring, s.z)) - .068;
  r = near(r, float2(max(d, -s.y - .16), 2));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x2c3c62, 0x7f9bd0, p.y), .04, .28);
  if (id < 1.5) return body(fade(0xff9c0c, 0xffd84d, p.y * 2. + .3), .07, .2);
  if (id < 2.5) return metal(hex(0xe9ecf2), .16);
  return body(hex(0x5a3200), .02, .5);
}
