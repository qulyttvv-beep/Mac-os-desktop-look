// Calendar: a white pad, its head red with two rings; the page stays empty for the date.
float2 map(float3 p) {
  float sq = squircle(p.xy, .92);
  float2 r = float2(plate(p), 0);
  float band = smax(sq + .012, .40 - p.y, .04);
  r = near(r, float2(solid(band, p.z - .012, .055, .035), 1));
  // the pages below stick out a little
  float2 h = float2(abs(p.x) - .36, p.y - .64);
  r.x = r.y > .5 ? smax(r.x, .062 - length(h), .02) : r.x;
  float3 q = float3(h.x, p.y - .72, p.z - .05);
  float ring = length(float2(length(q.yz) - .115, q.x)) - .030;
  r = near(r, float2(ring, 2));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0xeaebef, 0xffffff, p.y * 1.2), .04, .35);
  if (id < 1.5) return body(fade(0xf22a35, 0xff6f66, (p.y - .64) * 4.), .05, .22);
  return metal(hex(0xf0f1f5), .18);
}
