// Bagley: a glass ball with ribbons of light turning inside it, set into a deep dark plate.
#define BOUNCES 9
#define INSIDE 1
#define STRIP 3.
#define LAMP -.35
static const float3 BC = float3(0, 0, .57);
static const float BR = .67;
float2 map(float3 p) {
  float l = length(p - BC);
  // the plate has a dish for the ball, so the two never touch
  float2 r = float2(smax(plate(p), BR + .02 - l, .05), 0);
  return near(r, float2(l - BR, 1));
}
// light of the ribbons along a way through the ball
float3 inside(float3 o, float3 d, float t) {
  float3 L = 0;
  const int N = 48;
  float dt = t / N, s = dt * rnd();
  [loop] for (int i = 0; i < N; i++, s += dt) {
    float3 p = (o + d * s - BC) / BR;
    float f = smoothstep(1., .84, length(p));
    p.xy = rot(p.xy, .42);
    [loop] for (int k = 0; k < 3; k++) {
      // a curtain hanging across the ball: a bright hem, its light fading away below it
      float w = k == 0 ? .50 + .20 * sin(p.x * 2.3 + .9) : k == 1 ? .04 + .30 * sin(p.x * 2.2 - .5) : -.44 + .20 * sin(p.x * 2.9 + 2.3);
      w += .05 * sin(p.x * 6.3 + p.z * 4. + k * 2.);
      float h = w - p.y, z = p.z - .28 * sin(p.x * 2.1 + k * 1.9);
      float edge = smoothstep(.42, .04, abs(z));
      float den = (h > 0. ? exp(-h * 5.2) : exp(h * 42.)) * 2.1 + exp(-h * h * 3200.) * 9.;
      float m = saturate(p.x * .75 + .5);
      float3 c = k == 0 ? lerp(float3(1.5, .62, .04), float3(1.5, .22, .10), m) : k == 1 ? lerp(float3(1, .05, .20), float3(.62, .03, .95), m) : lerp(float3(.30, .10, 1), float3(.0, .55, 1), m);
      L += c * den * edge * f * dt;
    }
  }
  return L * 3.2;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x07060e, 0x2c2746, p.y), .05, .24);
  return glass(.40, .008, 1.20);
}
