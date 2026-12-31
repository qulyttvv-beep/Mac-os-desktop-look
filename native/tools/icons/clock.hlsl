// Clock: a white dial let into a black plate, ten past ten, an orange second hand.
float2 map(float3 p) {
  float l = length(p.xy);
  float2 r = float2(smax(plate(p), -solid(l - .735, p.z, .07, .02), .03), 0);
  r = near(r, float2(solid(l - .72, p.z + .06, .035, .02), 1));
  float a = atan2(p.x, p.y), s = PI / 6., k = round(a / s), f = a - k * s;
  float2 q = float2(cos(f), sin(f)) * l;
  float big = abs(k - 3. * round(k / 3.)) < .5 ? 1. : 0.;
  r = near(r, float2(solid(seg2(q, float2(.615 - .05 * big, 0), float2(.615, 0)) - .020 - .012 * big, p.z + .022, .012, .008), 2));
  float2 h = float2(sin(-1.02), cos(-1.02)), m = float2(sin(.99), cos(.99)), t = float2(sin(2.55), cos(2.55));
  r = near(r, float2(solid(seg2(p.xy, -h * .06, h * .34) - .042, p.z - .02, .018, .014), 3));
  r = near(r, float2(solid(seg2(p.xy, -m * .06, m * .55) - .032, p.z - .06, .016, .012), 3));
  r = near(r, float2(min(solid(seg2(p.xy, -t * .16, t * .56) - .013, p.z - .10, .012, .008), solid(l - .055, p.z - .10, .03, .02)), 4));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x101114, 0x4c4e56, p.y), .05, .25);
  if (id < 1.5) return body(fade(0xe9ebf0, 0xffffff, p.y), .04, .3);
  if (id < 2.5) return body(hex(0x3a3b41), .03, .4);
  if (id < 3.5) return body(hex(0x18191c), .05, .25);
  return body(hex(0xff8a00), .05, .25);
}
