// Finder: a white folder with a smile, standing out of a blue plate.
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float3 q = p - float3(0, -.05, .02);
  // back: a card with a tab
  float b = box2(q.xy - float2(0, -.01), float2(.62, .44), .11);
  b = smin(b, box2(q.xy - float2(-.34, .40), float2(.27, .14), .10), .07);
  r = near(r, float2(solid(b, q.z - .07, .05, .035), 1));
  // front: a thicker card, leaning out at its top
  float3 f = q - float3(0, -.45, .15);
  f.yz = rot(f.yz, .12);
  float fr = box2(f.xy - float2(0, .37), float2(.645, .37), .12);
  r = near(r, float2(solid(fr, f.z - .05 + .04 * dot(f.xy, f.xy), .065, .05), 2));
  // the face: eyes and a smile
  float e = seg2(float2(abs(f.x), f.y), float2(.185, .475), float2(.185, .555)) - .046;
  float m = arc2(f.xy - float2(0, .47), .265, .95) - .038;
  r = near(r, float2(solid(min(e, m), f.z - .108, .022, .014), 3));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x0a5cf0, 0x66ccff, p.y), .05, .26);
  if (id < 1.5) return body(hex(0xb4dbff), .04, .3);
  if (id < 2.5) return body(fade(0xeaf3ff, 0xffffff, p.y * 2.), .05, .22);
  return body(hex(0x166cf0), .04, .25);
}
