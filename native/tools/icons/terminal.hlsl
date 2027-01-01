// Terminal: a dark slab with a sunken glass screen and a bright prompt.
float2 map(float3 p) {
  float sq = squircle(p.xy, .92);
  float hole = solid(sq + .115, p.z + .0, .05, .03);
  float2 r = float2(smax(plate(p), -hole, .03), 0);
  // the screen at the bottom of the recess
  r = near(r, float2(solid(sq + .13, p.z + .085, .035, .02), 1));
  // > _
  float2 q = p.xy - float2(-.30, .13);
  float c = min(seg2(q, float2(-.17, .21), float2(.09, 0)), seg2(q, float2(.09, 0), float2(-.17, -.21))) - .062;
  float u = seg2(p.xy, float2(.06, -.14), float2(.42, -.14)) - .055;
  r = near(r, float2(solid(min(c, u), p.z + .02, .045, .036), 2));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x2b2c31, 0x73757e, p.y), .05, .3);
  if (id < 1.5) return body(fade(0x050607, 0x17181c, p.y), .05, .12);
  Mat m = body(hex(0xf4f6fa), .04, .25);
  m.glow = .12;
  return m;
}
