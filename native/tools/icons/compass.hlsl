// Compass: a brass-ringed navy dial with a pale rose, the needle red and white, on a white plate.
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float l = length(p.xy);
  // ring and dial
  r = near(r, float2(solid(abs(l - .700) - .060, p.z - .02, .075, .045), 1));
  r = near(r, float2(solid(l - .66, p.z + .02, .05, .01), 2));
  float a = atan2(p.y, p.x);
  // rose: four long points and four short ones between them, each folded to a ridge
  float2 s = abs(p.xy), d2 = abs(rot(p.xy, PI * .25));
  if (s.y > s.x) s = s.yx;
  if (d2.y > d2.x) d2 = d2.yx;
  float lng = (s.y - .115 * (1. - s.x / .56)) * .96, sht = (d2.y - .10 * (1. - d2.x / .36)) * .96;
  r = near(r, float2(solid(min(lng, sht), p.z - .028 + .10 * min(s.y, d2.y), .014, .004) * .9, 3));
  // needle: a long diamond with a ridge, turned to the north-west
  float3 n = p - float3(0, 0, .155);
  n.xy = rot(n.xy, -.62);
  float w = .125 * (1. - abs(n.y) / .57);
  float d = max((abs(n.x) - w) * .95, abs(n.z) + abs(n.x) * .35 - .05);
  r = near(r, float2(d, n.y > 0. ? 4 : 5));
  r = near(r, float2(solid(l - .065, p.z - .195, .035, .02), 6));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0xdfe2ea, 0xffffff, p.y), .05, .28);
  if (id < 1.5) return metal(hex(0xffd68a), .20);
  if (id < 2.5) return body(fade(0x0c1f5c, 0x2a56c8, p.y * 1.3), .05, .18);
  if (id < 3.5) return body(hex(0x8fb6ff), .05, .3);
  if (id < 4.5) return body(hex(0xff3a30), .06, .2);
  if (id < 5.5) return body(hex(0xffffff), .06, .2);
  return metal(hex(0xffe0a0), .2);
}
