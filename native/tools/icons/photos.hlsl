// Photos: a landscape cut out of paper in a white frame: sky, a sun, three rows of hills.
float ridge(float x, float a, float b, float c) { return a * sin(x * 2.6 + b) + .45 * a * sin(x * 5.3 + b * 2.1) + c; }
float2 map(float3 p) {
  float sq = squircle(p.xy, .92);
  // the frame is the plate itself, hollowed out
  float2 r = float2(smax(plate(p), -solid(sq + .105, p.z, .125, .02), .035), 0);
  float in_ = sq + .098;
  r = near(r, float2(solid(in_, p.z + .145, .03, .005), 1));
  float3 s = p - float3(.32, .34, -.02);
  r = near(r, float2(length(s) - .175, 2));
  float h1 = max(p.y - ridge(p.x, .17, 1.9, .05), in_), h2 = max(p.y - ridge(p.x, .16, 4.3, -.19), in_), h3 = max(p.y - ridge(p.x, .11, .2, -.46), in_);
  r = near(r, float2(solid(h1 * .8, p.z + .095, .024, .014), 3));
  r = near(r, float2(solid(h2 * .8, p.z + .045, .024, .014), 4));
  r = near(r, float2(solid(h3 * .8, p.z - .000, .024, .014), 5));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0xeceef3, 0xffffff, p.y), .05, .22);
  if (id < 1.5) return body(fade(0xd4f0ff, 0x2f8fff, p.y * 1.1 + .1), .0, .6);
  if (id < 2.5) { Mat m = body(hex(0xffc01a), .05, .2); m.glow = float3(.12, .06, 0); return m; }
  if (id < 3.5) return body(fade(0x2fc6b4, 0x5fe3a2, p.y * 3.), .03, .4);
  if (id < 4.5) return body(fade(0x0f9f58, 0x32cf6c, p.y * 3. + .6), .03, .4);
  return body(fade(0x04603f, 0x118f49, p.y * 3. + 1.4), .03, .4);
}
