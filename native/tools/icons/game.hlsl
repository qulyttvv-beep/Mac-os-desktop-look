// Game: a white controller, tipped towards the eye, on a violet plate.
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float3 q = (p - float3(0, .03, .27)) / 1.14;
  q.yz = rot(q.yz, -.35);
  float3 a = float3(abs(q.x), q.yz);
  // grips and the middle, melted together
  float g = seg3(a, float3(.40, .02, 0), float3(.535, -.33, -.02)) - .165;
  float c = box3(q - float3(0, .06, 0), float3(.46, .20, .115), .11);
  float b = smin(g, c, .16);
  b = smax(b, q.z - .125, .05);                              // a flat top
  r = near(r, float2(b * 1.14, 1));
  // cross
  float2 d = q.xy - float2(-.345, .09);
  float cr = min(box2(d, float2(.115, .040), .018), box2(d, float2(.040, .115), .018));
  r = near(r, float2(solid(cr, q.z - .125, .035, .016), 2));
  // four buttons
  float2 e = q.xy - float2(.345, .09);
  float2 o = abs(e.x) > abs(e.y) ? float2(sign(e.x) * .088, 0) : float2(0, sign(e.y) * .088);
  float id = abs(e.x) > abs(e.y) ? (e.x > 0. ? 3. : 4.) : (e.y > 0. ? 5. : 6.);
  r = near(r, float2(solid(length(e - o) - .050, q.z - .13, .035, .02), id));
  // sticks
  float2 s = float2(a.x - .165, a.y + .115);
  r = near(r, float2(solid(length(s) - .094, q.z - .15, .045, .03), 2));
  r = near(r, float2(solid(length(s) - .062, q.z - .19, .03, .02), 7));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x4323e2, 0x9c75ff, p.y), .05, .26);
  if (id < 1.5) return body(hex(0xffffff), .06, .18);
  if (id < 2.5) return body(hex(0x2c2c34), .05, .25);
  if (id < 3.5) return body(hex(0xff4a4a), .05, .2);
  if (id < 4.5) return body(hex(0x2f8bff), .05, .2);
  if (id < 5.5) return body(hex(0xffb91f), .05, .2);
  if (id < 6.5) return body(hex(0x30cf68), .05, .2);
  return body(hex(0x45454f), .05, .3);
}
