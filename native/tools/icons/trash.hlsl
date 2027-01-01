// The Trash: a frosted, ribbed can seen a little from above, open.
#define TILT .30
#define BOUNCES 14
static const float Y0 = -.82, Y1 = .62, R0 = .48, R1 = .655;
// middle and size of each paper ball
float4 ball(float i) {
  if (i < 1.) return float4(-.29, .55, .12, .235);
  if (i < 2.) return float4(.27, .57, .16, .245);
  if (i < 3.) return float4(-.05, .66, -.12, .25);
  if (i < 4.) return float4(-.01, .51, .33, .205);
  return float4(.32, .60, -.24, .22);
}
// a sheet crumpled into a ball: a sphere cut by random planes, creased where they meet
float crumple(float3 p, float r, float seed) {
  float d = length(p) - r * 1.05, e = -1.;
  if (d > .10) return d - .03;
  // bent first, so that the facets are not flat
  p += .016 * sin(p.yzx * 21. + seed * 5.) + .009 * sin(p.zxy * 43. + seed * 3.);
  [loop] for (int i = 0; i < 22; i++) {
    float t = (i + .5) / 22., z = 1. - 2. * t, a = i * 2.39996 + seed * 1.7, k = sqrt(1. - z * z);
    float3 n = float3(cos(a) * k, z, sin(a) * k);
    float c = dot(p, n) - r * (.70 + .27 * frac(sin(i * 12.98 + seed * 78.2) * 43758.5));
    if (c > d) { e = d; d = c; } else e = max(e, c);
  }
  return (d + .014 * smoothstep(.0, .05, d - e)) * .62;
}
float2 map(float3 p) {
  float k = (p.y - Y0) / (Y1 - Y0), rad = lerp(R0, R1, k), l = length(p.xz);
  float th = atan2(p.z, p.x);
  float rib = .021 * cos(th * 24.) * smoothstep(1., .93, k) * smoothstep(.0, .07, k);
  float wall = (abs(l - rad - rib) - .014) * .84;
  wall = max(wall, abs(p.y - (Y0 + Y1) * .5) - (Y1 - Y0) * .5);
  float2 r = float2(wall, 1);
  // the floor and the ring it stands on
  r = near(r, float2(solid(l - R0 - .016, p.y - Y0, .045, .035), 2));
  // the rim
  r = near(r, float2(box2(float2(l - R1 - .010, p.y - Y1), float2(.050, .055), .046), 3));
#ifdef FULL
  if (p.y > .05) {
    [loop] for (float i = 0.; i < 5.; i++) { float4 b = ball(i + .5); r = near(r, float2(crumple(p - b.xyz, b.w, i + 1.), 4)); }
  }
#endif
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < 1.5) { Mat m = body(hex(0xf2f5fa), .05, .28); m.glass = .55; return m; }
  if (id < 2.5) return body(hex(0xc9d2de), .05, .25);
  if (id < 3.5) return body(hex(0xdfe3ea), .06, .16);
  // paper: it lies right under the lamp, so white would burn out; one sheet is a yellow one
  float4 b = ball(1.5);
  return body(length(p - b.xyz) < b.w * 1.12 ? hex(0xb39a45) : hex(0x94928d), .01, .7);
}
