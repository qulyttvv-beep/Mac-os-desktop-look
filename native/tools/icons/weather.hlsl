// Weather: a sun behind a white cloud on a sky-blue plate.
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float3 s = p - float3(.26, .27, .10);
  r = near(r, float2(length(s) - .31, 1));
  float3 q = p - float3(-.06, -.17, .24);
  float c = length(q - float3(-.33, -.05, 0)) - .205;
  c = smin(c, length(q - float3(-.09, .13, 0)) - .27, .07);
  c = smin(c, length(q - float3(.21, .03, .02)) - .225, .07);
  c = smin(c, length(q - float3(.44, -.09, 0)) - .165, .07);
  c = smin(c, seg3(q, float3(-.32, -.105, 0), float3(.44, -.105, 0)) - .15, .06);
  c = smax(c, -q.y - .235, .08);
  r = near(r, float2(c, 2));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x1c7cf2, 0x74d3ff, p.y), .04, .28);
  if (id < 1.5) { Mat m = body(hex(0xffbf1a), .05, .22); m.glow = float3(.20, .11, .0); return m; }
  return body(hex(0xffffff), .04, .3);
}
