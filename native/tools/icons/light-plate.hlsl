// Not an icon: how the studio lights an empty plate, for the plates sys/relief.rs makes for
// other people's apps. Red: light on a white, dull plate. Green: the shine of the lacquer
// (its square root). Blue: how much of the pixel the plate covers.
#define LIGHT 1
#ifndef BALL
float2 map(float3 p) { return float2(plate(p), 0); }
#else
float2 map(float3 p) { return float2(length(p) - .96, 0); }
#endif
static bool gShine;
Mat mat(float id, float3 p, float3 n) { if (gShine) return body(0, .05, .26); return body(1, 0, 1); }
float4 psBake(VO i) : SV_Target {
  gPix = uint2(i.pos.xy) + uint2(uTile.xy);
  float4 sum = uAcc.Load(int3(i.pos.xy, 0));
  if (i.pos.y < uPass.z || i.pos.y > uPass.w) return sum;
  [loop] for (uint s = 0; s < (uint)uPass.y; s++) {
    gI = (uint)uPass.x + s;
    gSeed = mix32(gPix.x + gPix.y * 8191u) ^ mix32(gI * 2654435761u + 77u);
    float3 o, d;
    eye((gPix + even(0)) / uTile.w, o, d);
    gShine = false;
    float4 a = trace(o, d);
    gShine = true;
    float4 b = trace(o, d);
    sum += float4(dot(a.rgb, .3333), dot(b.rgb, .3333), a.a, a.a);
  }
  return sum;
}
