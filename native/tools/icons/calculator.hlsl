// Calculator: a display and round keys on a dark plate, the last column orange.
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float disp = box2(p.xy - float2(0, .52), float2(.62, .155), .07);
  r.x = smax(r.x, -solid(disp, p.z, .05, .02), .02);
  r = near(r, float2(solid(disp + .012, p.z + .055, .03, .01), 1));
  // digits on the display
  float2 g = p.xy - float2(.40, .52);
  float dg = min(seg2(g, float2(0, -.07), float2(0, .07)), min(seg2(g - float2(.13, 0), float2(-.035, .07), float2(.035, .07)), seg2(g - float2(.13, 0), float2(.035, .07), float2(-.02, -.07)))) - .019;
  r = near(r, float2(solid(dg, p.z + .02, .012, .006), 4));
  float2 S = float2(.385, .335);
  float2 k = float2(clamp(round((p.x + S.x * 1.5) / S.x), 0., 3.), clamp(round((p.y + .62) / S.y), 0., 2.));
  float3 q = float3(p.xy - float2(k.x * S.x - S.x * 1.5, k.y * S.y - .62), p.z - .05);
  float d = solid(box2(q.xy, float2(.155, .135), .11), q.z + .4 * dot(q.xy, q.xy), .07, .04);
  r = near(r, float2(d, k.x > 2.5 ? 3 : 2));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x1f2024, 0x595b63, p.y), .04, .3);
  if (id < 1.5) return body(hex(0x9fdcc0), .04, .15);
  if (id < 2.5) return body(p.y > -.15 ? hex(0xc9ccd4) : hex(0x787b85), .04, .2);
  if (id < 3.5) return body(hex(0xff9410), .05, .18);
  return body(hex(0x153024), .0, .6);
}
