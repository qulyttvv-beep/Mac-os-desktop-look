// Headphones: white over-ears, turned a little, on an orange plate.
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float3 q = (p - float3(0, .0, .30)) / 1.10;
  q.xz = rot(q.xz, .30);
  // band
  float3 b = q - float3(0, .04, 0);
  float ring = b.y > 0. ? abs(length(b.xy) - .50) : abs(abs(b.x) - .50);
  float bd = box2(float2(ring, b.z), float2(.042, .085), .04);
  bd = max(bd, -b.y - .10);
  r = near(r, float2(bd * 1.1, 1));
  // cups: a shell outside, a cushion inside
  float3 c = float3(abs(q.x) - .50, q.y + .20, q.z);
  float shell = solid(box2(c.yz, float2(.265, .195), .19), c.x - .055 + .35 * dot(c.yz, c.yz), .09, .065);
  float pad = solid(box2(c.yz, float2(.245, .175), .17), c.x + .09, .065, .06);
  r = near(r, float2(shell * 1.1, 1));
  r = near(r, float2(pad * 1.1, 2));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0xff5a12, 0xffb63e, p.y), .05, .26);
  if (id < 1.5) return body(hex(0xffffff), .07, .16);
  return body(hex(0x33343b), .04, .45);
}
