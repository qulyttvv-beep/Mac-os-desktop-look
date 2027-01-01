// Settings: a steel gear with a hub, on a graphite plate.
#define FRONT 1.35
float2 map(float3 p) {
  float2 r = float2(plate(p), 0);
  float3 q = p - float3(0, 0, .14);
  float l = length(q.xy), a = atan2(q.y, q.x);
  const float N = 12.;
  // teeth: folded into one, each a rounded block
  float s = 2. * PI / N, f = a - s * round(a / s);
  float2 t = float2(cos(f), sin(f)) * l;
  float tooth = box2(t - float2(.60, 0), float2(.125, .094 - (t.x - .60) * .22), .035);
  float g = smin(l - .555, tooth, .05);
  g = max(g, .375 - l);
  float k = PI / 3., fa = a - k * round(a / k);
  float2 sp = float2(cos(fa), sin(fa)) * l;
  float spoke = max(abs(sp.y) - .060, l - .45);
  float d = min(g, smin(spoke, l - .185, .05));
  d = max(d, .070 - l);
  r = near(r, float2(solid(d, q.z + .20 * l * l, .105, .05) * .88, 1));
  return r;
}
Mat mat(float id, float3 p, float3 n) {
  if (id < .5) return body(fade(0x24262c, 0x757883, p.y), .05, .28);
  // satin steel: turned on a lathe, so its shine runs around the middle
  return metal(hex(0xf4f6fb), .25);
}
