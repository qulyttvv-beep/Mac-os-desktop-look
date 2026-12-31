// A blue folder, no plate: a back with a tab, a sheet of paper, a front that leans out.
#define TILT .14
float2 map(float3 p) {
  float3 q = p - float3(0, -.05, -.02);
  float b = box2(q.xy - float2(0, -.01), float2(.875, .62), .14);
  b = smin(b, box2(q.xy - float2(-.47, .58), float2(.39, .19), .13), .12);
  float2 r = float2(solid(b, q.z + .11, .06, .045), 1);
  float s = box2(q.xy - float2(.0, .05), float2(.74, .56), .06);
  r = near(r, float2(solid(s, q.z + .015, .016, .012), 2));
  float3 f = q - float3(0, -.63, .06);
  f.yz = rot(f.yz, .17);
  float fr = box2(f.xy - float2(0, .52), float2(.90, .53), .15);
  float d = solid(fr, f.z - .02, .075, .06);
#ifdef ARROW
  float2 a = f.xy - float2(0, .52);
  float g = min(seg2(a, float2(0, .29), float2(0, -.26)), min(seg2(a, float2(0, -.28), float2(-.23, -.05)), seg2(a, float2(0, -.28), float2(.23, -.05)))) - .064;
  r = near(r, float2(solid(g, f.z - .11, .036, .03), 4));
#endif
  return near(r, float2(d, 3));
}
Mat mat(float id, float3 p, float3 n) {
  if (id < 1.5) return body(fade(0x0f5fd6, 0x3d9bf7, p.y * 1.3), .05, .26);
  if (id < 2.5) return body(hex(0xffffff), .02, .5);
  if (id < 3.5) return body(fade(0x167df0, 0x6ccbff, p.y * 1.5 + .1), .05, .22);
  return body(hex(0xffffff), .06, .2);
}
