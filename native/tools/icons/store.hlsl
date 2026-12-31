// App Store: a white shopping bag with a star let into it, on a blue plate.
float star(float2 p, float r) {
  // five points, rounded: folded into one tenth
  const float2 k1 = float2(.809016994, -.587785252), k2 = float2(-k1.x, k1.y);
  p.x = abs(p.x); p -= 2. * max(dot(k1, p), 0.) * k1; p -= 2. * max(dot(k2, p), 0.) * k2; p.x = abs(p.x); p.y -= r;
  float2 ba = .48 * float2(-k1.y, k1.x) - float2(0, 1); float h = clamp(dot(p, ba) / dot(ba, ba), 0., r);
  return length(p - ba * h) * sign(p.y * ba.x - p.x * ba.y);
}
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float3 q = p - float3(0, -.15, .16);
  // the bag gets a little wider towards the bottom
  float w = .485 - q.y * .08;
  float2 a = float2(q.x * .48 / w, q.y);
  float bag = solid(box2(a, float2(.48, .44), .12), q.z + .05 * dot(q.xy, q.xy), .14, .07) * .95;
  // star, sunken
  float st = star(q.xy - float2(0, -.03), .235) - .035;
  bag = smax(bag, -solid(st, q.z - .15, .055, .01), .02);
  r = near(r, float2(bag, 1));
  r = near(r, float2(solid(st + .003, q.z - .075, .03, .01), 2));
  // handle: half a ring standing on the bag
  float2 hq = q.xy - float2(0, .44);
  float ring = hq.y > 0. ? abs(length(hq) - .225) : abs(abs(hq.x) - .225);
  float hd = length(float2(ring, q.z)) - .050;
  hd = max(hd, -(hq.y + .08));
  r = near(r, float2(hd, 3));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x0a50ee, 0x2fbfff, p.y), .05, .26);
  if (id < 1.5) return body(fade(0xeaf2ff, 0xffffff, p.y * 2.), .05, .22);
  if (id < 2.5) return body(hex(0x1270f5), .04, .3);
  return body(hex(0xffffff), .06, .18);
}
