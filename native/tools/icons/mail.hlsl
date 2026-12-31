// Mail: a white envelope, its flap closed over it, on a sky-blue plate.
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float3 q = p - float3(0, 0, .13);
  float2 b = float2(.665, .455);
  float e = box2(q.xy, b, .11);
  // the body: two side folds meet the lower one along a shallow V
  float fold = abs(q.y + b.y - (b.x - abs(q.x)) * .72);
  r = near(r, float2(solid(e, q.z + .012 * smoothstep(.03, 0., fold) + .05 * dot(q.xy, q.xy), .085, .05), 1));
  // the flap: a triangle pointing down, thickest at its tip
  float t = tri2(q.xy - float2(0, .04), float2(-.76, .50), float2(.76, .50), float2(0, -.155)) - .045;
  t = smax(t, e + .004, .03);
  r = near(r, float2(solid(t, q.z - .092 + .05 * dot(q.xy, q.xy), .042, .032), 2));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x1263f4, 0x6fd2ff, p.y), .05, .26);
  if (id < 1.5) return body(fade(0xd6e8ff, 0xf2f9ff, p.y * 2.), .04, .28);
  return body(hex(0xffffff), .05, .22);
}
