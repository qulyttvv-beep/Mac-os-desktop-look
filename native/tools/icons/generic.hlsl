// An app without an icon: a rounded cube, seen from a corner, on a pale plate.
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float3 q = p - float3(0, -.01, .42);
  q.yz = rot(q.yz, -.6155); q.xz = rot(q.xz, .7854);
  return near(r, float2(box3(q, .345, .075), 1));
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0xcfd6e4, 0xfafbff, p.y), .04, .3);
  return body(fade(0x5b8dff, 0x9cc3ff, p.y * 2.), .06, .2);
}
