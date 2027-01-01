// Notes: a pad of white paper with a yellow head on a white plate, a pencil across it.
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  // the paper: a slab that fills the lower part, its top edge under the yellow band
  float sq = squircle(p.xy, .92);
  // yellow band: a thick strip over the top, its lower edge straight
  float band = smax(sq + .012, .44 - p.y, .04);
  r = near(r, float2(solid(band, p.z - .01, .055, .035), 1));
  // ruled lines, pressed in
  float2 l = p.xy - float2(-.06, .16);
  float k = clamp(round(-l.y / .235), 0., 3.);
  float ln = seg2(l + float2(0, k * .235), float2(-.50, 0), float2(k > 2.5 ? .02 : .56, 0)) - .021;
  r = near(r, float2(solid(ln, p.z - .006, .016, .01), 2));
  // pencil
  float3 q = p - float3(.30, -.32, .20);
  q.xy = rot(q.xy, .72);
  q.xz = rot(q.xz, -.05);
  float hexa = max(abs(q.y) * .866 + abs(q.z) * .5, abs(q.z)) - .085;
  float shaft = smax(hexa, abs(q.x - .10) - .36, .012) - .006;
  r = near(r, float2(shaft, 3));
  float cone = smax(length(q.yz) - (.094 + (q.x + .26) * .42), max(-(q.x + .475), q.x + .255), .01);
  r = near(r, float2(cone * .9, 4));
  float cap = solid(length(q.yz) - .092, q.x - .52, .05, .03);
  r = near(r, float2(cap, 5));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0xe9e9ee, 0xffffff, p.y), .04, .4);
  if (id < 1.5) return body(fade(0xffb300, 0xffe04a, (p.y - .68) * 4.), .04, .25);
  if (id < 2.5) return body(hex(0xc3c5cd), .02, .6);
  if (id < 3.5) return body(hex(0xff9d0a), .05, .22);
  if (id < 4.5) { float3 q = p - float3(.30, -.32, .20); q.xy = rot(q.xy, .72); if (q.x < -.40) return body(hex(0x2c2c30), .04, .4); return body(hex(0xf5d3a0), .02, .6); }
  return body(hex(0xff6f7d), .03, .5);
}
