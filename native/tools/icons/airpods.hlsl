// AirPods: a white case, its lid open, two buds standing in it, on a pale blue plate.
float bud(float3 p) {
  // head, a snout towards the ear, a stem that goes down into the case
  float h = length((p - float3(0, .12, 0)) * float3(1, .92, 1.05)) - .165;
  h = smin(h, seg3(p, float3(-.03, .13, .08), float3(-.13, .18, .13)) - .085, .07);
  float s = seg3(p, float3(.060, .10, -.01), float3(.070, -.36, -.01)) - .066;
  return smin(h, s, .05);
}
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float3 q = p - float3(0, -.36, .24);
  float c = box3(q, float3(.60, .31, .21), .20);
  c = smax(c, q.y - .16, .03);                               // cut open at the top
  c = smax(c, -box3(q - float3(0, .30, 0), float3(.51, .22, .13), .10), .025);
  r = near(r, float2(c, 1));
  // the lid stands behind, its hollow side towards us
  float3 l = p - float3(0, .26, .07);
  l.yz = rot(l.yz, -.12);
  float d = box3(l, float3(.60, .36, .12), .115);
  float in_ = box3(l - float3(0, -.05, .12), float3(.51, .29, .11), .08);
  d = smax(d, -in_, .025);
  r = near(r, float2(d, in_ < .012 ? 5 : 1));
  float3 b = float3(abs(p.x) - .255, p.y - .035, p.z - .27);
  r = near(r, float2(bud(b), 2));
  float3 t = b - float3(-.128, .180, .135);
  r = near(r, float2(length(t) - .078, 3));
  // the light on the case
  r = near(r, float2(length(q - float3(0, .02, .205)) - .024, 4));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x3f74cc, 0xa3ccff, p.y), .05, .26);
  if (id < 1.5) return body(hex(0xffffff), .06, .14);
  if (id < 2.5) return body(hex(0xffffff), .06, .12);
  if (id < 3.5) return body(hex(0x2c2d32), .04, .4);
  if (id < 4.5) { Mat m = body(hex(0x38d768), .04, .3); m.glow = float3(.03, .35, .08); return m; }
  return body(hex(0xa9b4c6), .04, .3);
}
