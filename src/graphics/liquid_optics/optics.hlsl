// Derived from bilalgursen/liquid-glass at ac2ce0d0e7ce112b0ca603da7d106497270e0b9a.
// Copyright (c) 2026 Bilal Abdullah Gürşen. MIT. See THIRD_PARTY_NOTICES.md.

cbuffer Lens : register(b0) {
    float4 uSizeData;
    float4 uCenterData;
    float4 uHalfData;
    float4 uLightDirData;
    float4 uUnitData;
    float4 uDevicePxData;
    float4 uRadiusData;
    float4 uBevelData;
    float4 uBodyXData;
    float4 uBandData;
    float4 uFieldRadiusData;
    float4 uCornersData;
    float4 uFieldCornersData;
    float4 uDropData;
    float4 uDropsData[4];
    float4 uDropCountData;
    float4 uBlobData;
    float4 uBlobShapeData;
    float4 uBlobNeckData;
    float4 uBlobFadeData;
    float4 uRimData;
    float4 uCausticData;
    float4 uInnerData;
    float4 uTopReflData;
    float4 uTopBaseData;
    float4 uRimWidthData;
    float4 uFresnelData;
    float4 uShadowData;
    float4 uShadowSoftData;
    float4 uShadowOffsetData;
    float4 uShadowFlushData;
    float4 uLightMixData;
    float4 uEdgeClearData;
    float4 uSurfaceData;
    float4 uColorData;
    float4 uBorderData;
    float4 uBorderWidthData;
    float4 uBorderAlphaData;
    float4 uOutlineData;
    float4 uOutlineWidthData;
    float4 uTexturedData;
    float4 uRefractData;
    float4 uMagData;
    float4 uDispData;
    float4 uBlurCenterData;
    float4 uBlurEdgeData;
    float4 uBlurShiftData;
    float4 uFrostData;
    float4 uFrostBlurData;
    float4 uFrostMixData;
    float4 uFrostEdgeData;
    float4 uSaturationData;
    float4 uBendCurveData;
    float4 uEdgeBandData;
    float4 uRadialData;
    float4 uBezelData;
    float4 uBezelShineData;
    float4 uGlowData;
    float4 uGlowHaloData;
    float4 uGlowBlobData;
    float4 uLightData;
    float4 uBlobMatData;
    float4 uBlobLineData;
    float4 uBlobLookData;
    float4 uFrostPassData;
    float4 uBackSkipData;
    float4 uCssPxData;
    float4 uAroundBoxData;
    float4 uAroundScaleData;
    float4 uReachData;
    float4 uMirrorData;
    float4 uSeenData;
    float4 uBounceData;
    float4 uFallData;
    float4 uSoftData;
    float4 uUnderData;
    float4 uNearCountData;
    float4 uNearData[4];
    float4 uNearShapeData[4];
    float4 uNearTintData[4];
    float4 uNearLineData[4];
    float4 uNearLookData[4];
    float4 uNearShadeData[4];
    float4 uNearMirrorData[4];
    float4 uNearGlowData[4];
    float4 uNearLightData[4];
    float4 uNearPairData[4];
    float4 uNearFadeData;
    float4 uScreenData;
    float4 uTslData;
    float4 uTslFrostCenterData;
    float4 uTslFrostEdgeData;
    float4 uTslStretchData;
    float4 uTslShiftData;
    float4 uShellSample;
    float4 uShellEffects;
    float4 uShellPointer; // Window pixel xy, intensity, encoded contour depth in physical pixels.
    float4 uShellStyle;   // x: 0 = Classic, 1 = Liquid Glass.
    float4 uProfile;      // continuous corners, adaptive veil, Lab finish, flowing contour.
    float4 uLiquidGlassOptics;
    float4 uLiquidGlassRim;     // x: neutral contour strength.
    float4 uLiquidGlassFace;
    float4 uLiquidGlassBevel;
    float4 uLiquidGlassInner;   // Shared shell layout.
    float4 uLiquidGlassDepth;   // Inner shadow, width in pixels, seam, IOR.
    float4 uLiquidGlassLens;    // Dome, spectral softness, caustic, reserved.
    float4 uLiquidGlassEdge;    // Shared shell layout.
};

#define uSize uSizeData.xy
#define uCenter uCenterData.xy
#define uHalf uHalfData.xy
#define uLightDir uLightDirData.xy
#define uUnit uUnitData.x
#define uDevicePx uDevicePxData.x
#define uRadius uRadiusData.x
#define uBevel uBevelData.x
#define uBodyX uBodyXData.x
#define uBand uBandData.x
#define uFieldRadius uFieldRadiusData.x
#define uCorners uCornersData
#define uFieldCorners uFieldCornersData
#define uDrop uDropData.xyz
#define uDrops uDropsData
#define uDropCount uDropCountData.x
#define uBlob uBlobData
#define uBlobShape uBlobShapeData.xy
#define uBlobNeck uBlobNeckData.xy
#define uBlobFade uBlobFadeData.xy
#define uRim uRimData.x
#define uCaustic uCausticData.x
#define uInner uInnerData.x
#define uTopRefl uTopReflData.x
#define uTopBase uTopBaseData.x
#define uRimWidth uRimWidthData.x
#define uFresnel uFresnelData.x
#define uShadow uShadowData.x
#define uShadowSoft uShadowSoftData.x
#define uShadowOffset uShadowOffsetData.x
#define uShadowFlush uShadowFlushData.x
#define uLightMix uLightMixData.x
#define uEdgeClear uEdgeClearData.x
#define uSurface uSurfaceData.xyz
#define uColor uColorData.xyz
#define uBorder uBorderData.xyz
#define uBorderWidth uBorderWidthData.x
#define uBorderAlpha uBorderAlphaData.x
#define uOutline uOutlineData
#define uOutlineWidth uOutlineWidthData.x
#define uTextured uTexturedData.x
#define uRefract uRefractData.x
#define uMag uMagData.x
#define uDisp uDispData.x
#define uBlurCenter uBlurCenterData.x
#define uBlurEdge uBlurEdgeData.x
#define uBlurShift uBlurShiftData.x
#define uFrost uFrostData.x
#define uFrostBlur uFrostBlurData.x
#define uFrostMix uFrostMixData.x
#define uFrostEdge uFrostEdgeData.x
#define uSaturation uSaturationData.x
#define uBendCurve uBendCurveData.x
#define uEdgeBand uEdgeBandData.x
#define uRadial uRadialData.xy
#define uBezel uBezelData
#define uBezelShine uBezelShineData.x
#define uGlow uGlowData
#define uGlowHalo uGlowHaloData.xy
#define uGlowBlob uGlowBlobData.x
#define uLight uLightData
#define uBlobMat uBlobMatData
#define uBlobLine uBlobLineData
#define uBlobLook uBlobLookData
#define uFrostPass uFrostPassData
#define uBackSkip uBackSkipData.x
#define uCssPx uCssPxData.x
#define uAroundBox uAroundBoxData
#define uAroundScale uAroundScaleData.x
#define uReach uReachData.x
#define uMirror uMirrorData
#define uSeen uSeenData
#define uBounce uBounceData.xy
#define uFall uFallData.x
#define uSoft uSoftData.x
#define uUnder uUnderData.xy
#define uNearCount uNearCountData.x
#define uNear uNearData
#define uNearShape uNearShapeData
#define uNearTint uNearTintData
#define uNearLine uNearLineData
#define uNearLook uNearLookData
#define uNearShade uNearShadeData
#define uNearMirror uNearMirrorData
#define uNearGlow uNearGlowData
#define uNearLight uNearLightData
#define uNearPair uNearPairData
#define uNearFade uNearFadeData.x
#define uScreen uScreenData
#define uTsl uTslData
#define uTslFrostCenter uTslFrostCenterData.xyz
#define uTslFrostEdge uTslFrostEdgeData.xyz
#define uTslStretch uTslStretchData.xy
#define uTslShift uTslShiftData.xy

// The card uses the same pixel model with a single rounded box and radial bend.
#ifdef STUDIO_CARD
#undef uTextured
#undef uBezel
#undef uDrop
#undef uDropCount
#undef uNearCount
#undef uBlobShape
#undef uGlow
#undef uGlowHalo
#undef uLight
#define uTextured 1.0
#define uBezel float4(0,0,0,0)
#define uDrop float3(0,0,0)
#define uDropCount 0.0
#define uNearCount 0.0
#define uBlobShape float2(0,0)
#define uGlow float4(0,0,1,0)
#define uGlowHalo float2(0,0)
#define uLight float4(0,0,1,0)
#endif

Texture2D<float4> uBack : register(t0);
Texture2D<float4> uFront : register(t1);
Texture2D<float4> uAround : register(t2);
Texture2D<float4> uFrostPic : register(t3);
SamplerState linearMipClamp : register(s0);

float4 fullscreen(uint id : SV_VertexID) : SV_Position {
    return float4(id == 2 ? 3.0 : -1.0, id == 1 ? -3.0 : 1.0, 0.0, 1.0);
}

float eased(float lo, float hi, float x) {
    float t = saturate((x - lo) / (hi - lo));
    return t * t * (3.0 - 2.0 * t);
}

float fwidthExact(float d) { return abs(ddx(d)) + abs(ddy(d)); }


// Design units to top-left UV in the shared scene.
float2 toUv(float2 d) {
  float2 q = d * uUnit;
#ifdef CIALLO_SHELL
  return q / uSize;
#else
  return clamp(q / uSize, 0.0005, 0.9995);
#endif
}
float3 backdrop(float2 st, float lod) {
#ifdef CIALLO_SHELL
  float4 c = uBack.SampleLevel(linearMipClamp, (st * uSize + uScreen.xy + uShellSample.xy) / uShellSample.zw, 0.0);
#else
  float4 c = uBack.SampleLevel(linearMipClamp, (st * uSize + uScreen.xy) / uScreen.zw, max(lod, uBackSkip));
#endif
  return c.rgb + (1.0 - c.a) * uSurface;
}
// What surrounds the glass (GlassLens.reflection), at a pointValue of the canvas in design units and
// blurred over spread. Where the picture is empty, or there is none, it is the surface colour.
float3 around(float2 d, float spread) {
#ifdef CIALLO_SHELL
  return backdrop(toUv(d), 0.0);
#else
  float2 st = clamp((d - uAroundBox.xy) / uAroundBox.zw, 0.002, 0.998);
  float4 c = uAround.SampleLevel(linearMipClamp, st, log2(max(spread * uAroundScale, 1.0)));
  return c.rgb + (1.0 - c.a) * uSurface;
#endif
}
// Frosted glass: the backdrop under a gaussian blur of deviation sigma (design units),
// gathered from 32 taps on a golden-angle spiral out to 2.5 deviations. Each tap reads a
// mip about as wide as the gap between taps, so the frost stays smooth while the backdrop moves.
static const float3 frostKernel[32] = {
    float3(0.113242153, 0.291260132, 0.952344800),
    float3(-0.485397941, -0.239494444, 0.863739228),
    float3(0.670921434, -0.195309190, 0.783377464),
    float3(-0.429255512, 0.706635306, 0.710492509),
    float3(-0.182336451, -0.919597558, 0.644388725),
    float3(0.835378682, 0.613482850, 0.584435196),
    float3(-1.120145452, 0.121677511, 0.530059707),
    float3(0.798935440, -0.909145705, 0.480743279),
    float3(0.026624082, 1.288195408, 0.436015221),
    float3(-0.940681125, -0.985184131, 0.395448635),
    float3(1.428854054, 0.095693998, 0.358656338),
    float3(-1.170271228, 0.936247298, 0.325287174),
    float3(0.240308296, -1.543910027, 0.295022656),
    float3(0.899662225, 1.351786459, 0.267573931),
    float3(-1.633847513, -0.403204112, 0.242679017),
    float3(1.527194408, -0.833679189, 0.220100312),
    float3(-0.580839716, 1.698611631, 0.199622315),
    float3(-0.740573002, -1.693965873, 0.181049578),
    float3(1.737957321, 0.769925711, 0.164204837),
    float3(-1.849643896, 0.622423656, 0.148927320),
    float3(0.967316758, -1.751629110, 0.135071214),
    float3(0.481264650, 1.991884305, 0.122504272),
    float3(-1.739462119, -1.169958455, 0.111106550),
    float3(2.118484955, -0.319163356, 0.100769266),
    float3(-1.374863879, 1.701442201, 0.091393755),
    float3(-0.138264029, -2.227409214, 0.082890537),
    float3(1.637742856, 1.579107212, 0.075178452),
    float3(-2.316806022, -0.059191281, 0.068183896),
    float3(1.779827657, -1.548747804, 0.061840108),
    float3(-0.270855767, 2.385027443, 0.056086543),
    float3(-1.435063975, -1.974239762, 0.050868285),
    float3(2.430644126, 0.494280165, 0.046135532)
};

float3 frosted(float2 p, float sigma) {
  float lod = max(log2(sigma * 0.8 * uUnit) - 0.5, 0.0);
  float3 sum = 0.0;
  float total = 0.0;
  [loop] for (int i = 0; i < 32; i++) {
    float3 tap = frostKernel[i];
    sum += backdrop(toUv(p + sigma * tap.xy), lod) * tap.z;
    total += tap.z;
  }
  return sum / total;
}
// The sharp bend: the backdrop at p pushed by bend, its colours split slightly.
float3 bent(float2 p, float2 bend, float split, float lod) {
  return float3(
    backdrop(toUv(p + bend * (1.0 + split)), lod).r,
    backdrop(toUv(p + bend), lod).g,
    backdrop(toUv(p + bend * (1.0 - split)), lod).b);
}
float roundRect(float2 p, float2 b, float r) {
  float2 q = abs(p) - b + r;
  float2 a = max(q, 0.0);
  if (uProfile.x > 0.5) {
    float2 sq = a*a;
    float quartic = sqrt(sqrt(dot(sq,sq)));
    // Normalize the implicit field by its gradient near the contour.
    float norm = quartic > 1e-4 ? length(a*sq) / (quartic*quartic*quartic) : 1.0;
    return (quartic - r + min(max(q.x,q.y),0.0)) / max(norm, 0.5);
  }
  return length(a) + min(max(q.x, q.y), 0.0) - r;
}
// The body: a rounded box with a radius of its own in each corner. (The four distances agree
// where the quadrants meet: away from a corner, a rounded box does not depend on its radius.)
float bodyRect(float2 p, float4 r) {
  return roundRect(p, uHalf, p.x < 0.0 ? (p.y < 0.0 ? r.x : r.w) : (p.y < 0.0 ? r.y : r.z));
}
float melt(float a, float b, float k) {
  float h = clamp(0.5 + 0.5 * (a - b) / k, 0.0, 1.0);
  return lerp(a, b, h) - k * h * (1.0 - h);
}
// The glass shape: a pill body, smoothly unioned with a separating droplet.
float bodyShape(float2 p) {
  float body = bodyRect(p - float2(uBodyX, 0.0), uCorners);
  if (uDrop.y > 0.0) {
    float d = length(p - float2(uDrop.x, 0.0)) - uDrop.y;
    float k = max(uDrop.z, 1e-3);
    float h = clamp(0.5 + 0.5 * (d - body) / k, 0.0, 1.0);
    body = lerp(d, body, h) - k * h * (1.0 - h);
  }
  // A row of droplets: each melts into the body and the droplets before it, so they leave as a chain.
  for (int i = 0; i < 4; i++) {
    if (float(i) >= uDropCount) break;
    body = melt(length(p - uDrops[i].xy) - uDrops[i].z, body, max(uDrops[i].w, 1e-3));
  }
  return body;
}
// ...and with the optional second box (uBlobShape.y = its bridge softness, 0 = none).
float blobSoft(float2 p) {
  float k = uBlobShape.y;
  if (uBlobNeck.y > 0.0) {
    float n = (p.x - uBlobNeck.x) / uBlobNeck.y;
    // A peaked falloff: as the softness drops, the bridge thins into a thread before it breaks.
    k *= exp(0.2 - sqrt(n * n + 0.04));
  }
  // On a small body the bridge belongs to the side that faces the second box: towards the far
  // edge the softness fades out (uBlobFade: how much, and how far in), or it raises a ridge there.
  if (uBlobFade.x > 0.0) {
    float back = eased(-uHalf.y, -uHalf.y + 2.0 * uHalf.y * max(uBlobFade.y, 0.01), p.y * sign(uBlob.y));
    k *= lerp(1.0, back, uBlobFade.x);
  }
  return max(k, 1e-3);
}
// The glass's own shape: the body, its droplet and its blob.
float selfShape(float2 p) {
  float s = bodyShape(p);
  if (uBlobShape.y <= 0.0) return s;
  return melt(roundRect(p - uBlob.xy, uBlob.zw, uBlobShape.x), s, blobSoft(p));
}
// A glass this one melts into (COHESION): a rounded box.
float nearBox(int i, float2 p) {
  return roundRect(p - uNear[i].xy, uNear[i].zw, uNearShape[i].x);
}
// The shape: its own, melted into every glass within reach.
float shape(float2 p) {
#ifdef STUDIO_CARD
  return bodyRect(p, uCorners);
#else
  float s = selfShape(p);
  for (int i = 0; i < 4; i++) {
    if (float(i) >= uNearCount) break;
    s = melt(nearBox(i, p), s, max(uNearShape[i].z, 1e-3));
  }
  return s;
#endif
}
// What casts the drop shadow: the body alone once a blob has a glass of its own.
float caster(float2 p) {
  return uBlobShape.y > 0.0 && uBlobLine.z > 0.5 ? bodyShape(p) : shape(p);
}
// The body with corners at least as round as the bend is deep (see uBand in main).
float field(float2 p) {
  float f = bodyRect(p - float2(uBodyX, 0.0), uFieldCorners);
  if (uBlobShape.y > 0.0) f = melt(roundRect(p - uBlob.xy, uBlob.zw, uBlobShape.x), f, blobSoft(p));
  for (int i = 0; i < 4; i++) {
    if (float(i) >= uNearCount) break;
    f = melt(roundRect(p - uNear[i].xy, uNear[i].zw, uNearShape[i].y), f, max(uNearShape[i].z, 1e-3));
  }
  return f;
}
// The reference darkens linearValue colour; on sRGB values the same factor is k^(1/2.2).
float dim(float k) { return pow(clamp(k, 0.0, 1.0), 1.0 / 2.2); }
float3 dim(float3 k) { return pow(clamp(k, 0.0, 1.0), (1.0 / 2.2)); }
float height(float2 p, float bevel) {
  float t = pow(clamp(-shape(p) / bevel, 0.0, 1.0), 1.0 / 1.4);
  return sqrt(1.0 - (1.0 - t) * (1.0 - t));
}
// Radial bend (the SVG card's): towards the centre, strongest at the rim, fading over the
// halfValue size. uRadial is the full bend per axis (design units); uEdgeBand / 0.35 = bendDepth.
float radialRatio(float d) {
  return clamp(1.0 - abs(d) / (min(uHalf.x, uHalf.y) * uEdgeBand / 0.35), 0.0, 1.0);
}
// d = shape(q): the caller has it already.
float2 radialBend(float2 q, float d) {
  float2 c = q - float2(uBodyX, 0.0);
  float k = pow(radialRatio(d), uBendCurve) * eased(1.5 * uCssPx, -0.5 * uCssPx, d);
  return -c / max(length(c), 1e-4) * k * uRadial;
}
// Frost after the bend: every tap is bent on its own, and taps outside the glass are left
// out (the SVG filter saw nothing beyond the card), so the rim keeps its colour.
float3 frostedRadial(float2 q, float dq, float sigma) {
  float lod = max(log2(sigma * 0.8 * uUnit) - 0.5, 0.0);
  float3 sum = 0.0;
  float total = 0.0;
  [loop] for (int i = 0; i < 32; i++) {
    float3 tap = frostKernel[i];
    float2 t = q + sigma * tap.xy;
    // One shape per tap: it masks the tap and bends it.
    float dt = shape(t);
    float w = tap.z * step(dt, 0.0);
    sum += backdrop(toUv(uCenter + t + radialBend(t, dt)), lod) * w;
    total += w;
  }
  return total > 1e-4 ? sum / total : backdrop(toUv(uCenter + q + radialBend(q, dq)), lod);
}
// How much of the frost this deep in the glass is read from the picture (0 = worked out here).
// Within four of the picture's texels of the rim it is worked out in full: it changes too fast
// there for a smaller picture. The picture fades in over the inner halfValue of that band.
float frostDeep(float d) {
  if (uFrostPass.x < 1.5) return 0.0;
  float band = 4.0 * uFrostPass.y * uDevicePx;
  return 1.0 - eased(-band, -0.5 * band, d);
}
float3 frostPicture(float2 frostCoord) {
  return uFrostPic.SampleLevel(linearMipClamp, frostCoord * uFrostPass.zw, 0.0).rgb;
}

#ifdef CIALLO_SHELL
// Nine nearby samples soften the background. The foreground is composed separately.
float3 shellBackdrop(float2 st) {
  float3 center = backdrop(st, 0.0);
  if (uShellEffects.x == 0.0) return center;
  float2 axis = uShellEffects.x * 0.55 / uSize;
  float2 diagonal = uShellEffects.x * 0.94 / uSize;
  float3 crossSamples =
      backdrop(st + float2(axis.x, 0.0), 0.0) + backdrop(st - float2(axis.x, 0.0), 0.0)
    + backdrop(st + float2(0.0, axis.y), 0.0) + backdrop(st - float2(0.0, axis.y), 0.0);
  float3 cornerSamples =
      backdrop(st + diagonal, 0.0) + backdrop(st - diagonal, 0.0)
    + backdrop(st + float2(diagonal.x, -diagonal.y), 0.0)
    + backdrop(st + float2(-diagonal.x, diagonal.y), 0.0);
  return 0.28 * center + 0.15 * crossSamples + 0.03 * cornerSamples;
}

// The shell uses the frost-pass slot for its premultiplied foreground.
float4 shellOutput(float3 color, float2 position, float coverage) {
  float4 ink = uFrostPic.Load(int3(int2(position), 0));
  return float4((ink.rgb + saturate(color) * (1.0 - ink.a)) * coverage, coverage);
}
#endif

float4 glassPixel(float4 position : SV_Position) : SV_Target {
#ifdef CIALLO_SHELL
  float clipAlpha = uFront.Load(int3(int2(position.xy), 0)).a;
  if (clipAlpha <= 0.0) return 0.0;
#endif
  // The frost's own pass draws one texel for every uFrostPass.y pixels each way, and a little
  // past the rim, so that a pixel on the rim finds its neighbours in the picture.
  bool pre = uFrostPass.x > 0.5 && uFrostPass.x < 1.5;
  float2 fc = pre ? position.xy * uFrostPass.y : position.xy - uScreen.xy;
  float frostReach = pre ? 1.0 + 2.0 * uFrostPass.y * uDevicePx : 1.0;
  float2 px = fc;
  float2 local = px / uUnit - uCenter;
  float dist = shape(local);
#ifndef CIALLO_SHELL
  // The three finishes share the same signed distance and pixel coverage.
  // A solid or smoked surface never samples a refracted copy of its own ink.
  if (uProfile.z > 0.5 && !pre) {
    float width = max(fwidth(dist), uDevicePx * 0.5);
    float coverage = 1.0 - smoothstep(-width, width, dist);
    float smoked = 1.0 - step(1.5, uProfile.z);
    float edge = 1.0 - smoothstep(0.0, width * 2.0, abs(dist));
    float3 dark = lerp(float3(.012,.014,.019), float3(.092,.104,.121), smoked);
    dark += smoked * 0.16 * backdrop(px / uSize, 2.6);
    float3 color = dark + edge * lerp(.08,.15,smoked);
    return float4(color * coverage, coverage);
  }
  // One normal and one coverage value across the entire changing contour.
  if (uProfile.w > 0.5 && !pre) {
    const float h = 120.0;
    float aaWidth = max(fwidth(dist), uDevicePx * 0.5);
    float coverage = 1.0 - smoothstep(-aaWidth, aaWidth, dist);
    float e = max(uDevicePx,0.55);
    float2 grad = float2(shape(local+float2(e,0))-shape(local-float2(e,0)),
                         shape(local+float2(0,e))-shape(local-float2(0,e)));
    float2 n = grad / max(length(grad), 0.0001);
    float edgeDepth = max(-dist,0.0);
    float shoulder = exp(-edgeDepth / (h*0.080));
    float thinRim = exp(-edgeDepth / max(1.0*uDevicePx,h*0.012));
    float energy = saturate((uFrost-0.15)/0.82);
    float2 displacement = -n * (h*0.16*shoulder);
    float3 body = bent(px / uUnit, displacement, .021*shoulder, .5+1.8*shoulder);
    float lightAngle = abs(dot(n,normalize(float2(.26,.966))));
    float direction = .12 + .88*lightAngle*lightAngle;
    body = lerp(body, float3(.955,.971,.982), .17 + shoulder*.13);
    body = lerp(body, 1.0, direction*(.33*shoulder+.50*thinRim));
    body = lerp(body, float3(.994,1.,1.), energy);
    float projected = max(shape(local-float2(h*.035,h*.15)),0.);
    float sh = .095*exp(-projected*projected/(h*h*.13))*(1.-energy) * lerp(.32,1.,smoothstep(-.38*h,.7*h,local.y));
    float haloDist = max(shape(local-float2(0,h*.17)),0.);
    float halo = pow(energy,3.3)*.93*exp(-haloDist*haloDist/(h*h*.18)) * smoothstep(-.64*h,.47*h,local.y);
    float4 outside = float4(halo.xxx,halo+(1.-halo)*sh);
    return lerp(outside,float4(body,1.),coverage);
  }
#endif
#ifdef CIALLO_SHELL
  float depthInside = -dist;
  // At rest, the center has the exact color and detail of the point on the desktop
  // directly behind it. Optical shading and displacement are confined to the bevel.
  if (depthInside >= uBezel.x) {
    return shellOutput(shellBackdrop(px / uSize), position.xy, clipAlpha);
  }
#endif

  // Melted into other glass (COHESION), both canvases draw one body: each its own side of the lineValue
  // where the two glasses are as near (side: how much nearer the nearest neighbour is here). What
  // the look depends on is shared across the bridge: a neighbour takes r / (1 + Σ r) of it, none
  // deep in this glass, halfValue on that lineValue, all of it deep in its own glass. Both canvases work out
  // the same values on the lineValue, so it does not show. Without neighbours, each is this glass's own.
  float side = -1.0;
  float share = 1.0;
  float mine = dist;
  float nearTotal = 1.0;
  float nearT[4] = {0.0, 0.0, 0.0, 0.0};
  float nearD[4] = {0.0, 0.0, 0.0, 0.0};
  float scale = 1.0;
  float bevel = uBevel;
  float refract = uRefract;
  float blurShift = uBlurShift;
  float shadowAmount = uShadow;
  float shadowSoft = uShadowSoft;
  float shadowOffset = uShadowOffset;
  float ny = local.y / uHalf.y;
  float nx = (local.x - uBodyX) / uHalf.x;
  float ly = local.y;
  float2 lightDir = uLightDir;
  float3 lineColor = uBorder;
  float lineAlpha = step(1e-4, uBorderWidth) * uBorderAlpha;
  float lineWidth = uBorderWidth;
  float3 mirrorShape = float3(uMirror.z, uReach, uSoft);
  float glowNear = 0.0;
  float lightNear = 0.0;
  float ownLight = 1.0;
  if (uNearCount > 0.0) {
    mine = selfShape(local);
    float nearest = 1e9;
    float sumScale = 1.0;
    float sumBevel = uBevel;
    float sumRefract = uRefract;
    float3 sumShadow = float3(uShadow, uShadowSoft, uShadowOffset);
    float3 sumPlace = float3(ny, nx, ly);
    float2 sumDir = uLightDir;
    float3 sumLine = uBorder * lineAlpha;
    float sumAlpha = lineAlpha;
    float sumWidth = uBorderWidth * lineAlpha;
    float3 sumMirror = mirrorShape;
    float apartAll = 0.0;
    float glowJoined = 0.0;
    float lightJoined = 0.0;
    for (int i = 0; i < 4; i++) {
      if (float(i) >= uNearCount) break;
      float d = nearBox(i, local);
      nearD[i] = d;
      nearest = min(nearest, d);
      // How far this pointValue has gone over to the neighbour: 0 to 1 across the bridge's softness.
      float t = clamp(0.5 + (mine - d) / max(uNearShape[i].z, 1e-3), 0.0, 1.0);
      nearT[i] = t;
      float r = t / max(1.0 - t, 1e-4);
      nearTotal += r;
      float4 n = uNear[i];
      sumScale += r * uNearShade[i].w;
      sumBevel += r * uNearShape[i].w;
      sumRefract += r * uNearLook[i].x;
      sumShadow += r * uNearShade[i].xyz;
      sumPlace += r * float3((local.y - n.y) / n.w, (local.x - n.x) / n.z, local.y - n.y);
      sumDir += r * float2(cos(uNearLook[i].w), sin(uNearLook[i].w));
      float a = uNearLine[i].w;
      sumLine += r * a * uNearLine[i].rgb;
      sumAlpha += r * a;
      sumWidth += r * a * uNearLook[i].z;
      sumMirror += r * uNearMirror[i].xyz;
      // The light of a press on either glass: shared like the rest while they are apart, and all of
      // it everywhere once they are joined, so it runs on through the whole body.
      // ...fading as it goes deeper into this glass from the lineValue between them, as a reflection would.
      float join = uNearPair[i].xy.y * exp(-max(d - mine, 0.0) / max(uHalf.y * uNearFade, 0.5));
      float apart = r * (1.0 - join);
      apartAll += apart;
      float2 gd = (local - uNearGlow[i].xy) / max(uNearGlow[i].z, 1.0);
      float glow = uNearGlow[i].w * exp(-dot(gd, gd));
      float light = uNearLight[i].w * max(1.0 - length(local - uNearLight[i].xy) / max(uNearLight[i].z, 1e-3), 0.0);
      glowNear += apart * glow;
      lightNear += apart * light;
      glowJoined += join * glow;
      lightJoined += join * light;
    }
    side = mine - nearest;
    share = clamp(0.5 - side / (4.0 * uDevicePx), 0.0, 1.0);
    // Lengths built into the look (in design units) follow the shared design unit.
    scale = sumScale / nearTotal;
    bevel = sumBevel / nearTotal;
    refract = sumRefract / nearTotal;
    blurShift = uBlurShift + log2(max(scale, 1e-3));
    shadowAmount = sumShadow.x / nearTotal;
    shadowSoft = sumShadow.y / nearTotal;
    shadowOffset = sumShadow.z / nearTotal;
    ny = sumPlace.x / nearTotal;
    nx = sumPlace.y / nearTotal;
    ly = sumPlace.z / nearTotal;
    if (dot(sumDir, sumDir) > 1e-6) lightDir = normalize(sumDir);
    lineAlpha = sumAlpha / nearTotal;
    if (sumAlpha > 1e-4) {
      lineColor = sumLine / sumAlpha;
      lineWidth = sumWidth / sumAlpha;
    }
    mirrorShape = sumMirror / nearTotal;
    glowNear = glowNear / nearTotal + glowJoined;
    lightNear = lightNear / nearTotal + lightJoined;
    ownLight = 1.0 - apartAll / nearTotal;
  }

  // Drop shadow: tight + ambient, kept near the glass, faded before the canvas edge.
  float vFade = eased(-0.1, 0.9, ny) * 0.92 + 0.08;
  // (uShadowFlush: the shadow is whole from the edge on, with no lighter band between it and the glass.)
  float outside = lerp(eased(-4.0 * scale, 14.0 * scale, dist), 1.0, uShadowFlush);
  float near = 1.0 - eased(-6.0 * scale, shadowSoft, caster(local - float2(0.0, shadowOffset)));
  float far = 1.0 - eased(-10.0 * scale, shadowSoft * 1.5, caster(local - float2(0.0, shadowOffset * 1.6)));
  float border = min(min(px.x, px.y), min(uSize.x - px.x, uSize.y - px.y));
  float sh = clamp((near + far) * shadowAmount * vFade * outside, 0.0, 0.85) * eased(0.0, 14.0, border);
  float4 outsideCol = float4(0.0, 0.0, 0.0, 1.0 - dim(1.0 - sh));

  // Glow (see below): its strength here. It stays inside the glass unless a halo is asked for
  // (uGlowHalo: 1 = around the body, 2 = around the blob; and how much).
  float glowAt = 0.0;
  if (uGlow.w > 0.0) {
    float2 gd = (local - uGlow.xy) / max(uGlow.z, 1.0);
    glowAt = uGlow.w * exp(-dot(gd, gd));
    if (uGlowHalo.x > 0.5) {
      // Past that edge it brightens the page the same way: the page's own colour at its
      // brightest, laid over just thick enough to lift the surface colour to L^(1 / (1 + halo)).
      float edgeDist = uGlowHalo.x > 1.5 ? roundRect(local - uBlob.xy, uBlob.zw, uBlobShape.x) : bodyRect(local - float2(uBodyX, 0.0), uCorners);
      float halo = glowAt * uGlowHalo.y * exp(-max(edgeDist, 0.0) / 28.0) * eased(0.0, 14.0, border);
      float pageL = max(dot(uSurface, float3(0.2126, 0.7152, 0.0722)), 1e-4);
      float pageMax = max(max(uSurface.r, uSurface.g), uSurface.b);
      float cover = clamp((pow(pageL, 1.0 / (1.0 + halo)) / pageL - 1.0) * pageMax / max(1.0 - pageMax, 1e-3), 0.0, 1.0);
      outsideCol = float4(uSurface / max(pageMax, 1e-3) * cover, cover + outsideCol.a * (1.0 - cover));
    }
  }

  // Outside the glass the shadow (and the halo) is the whole pixel: about halfValue of every canvas
  // stops here, before the bevel, the bend and the light are worked out.
  float aa = max(fwidthExact(dist), 1e-4);
#ifdef CIALLO_SHELL
  // The native path is the coverage source, including the existing split animation.
  float mask = 1.0;
#else
  float mask = 1.0 - eased(-aa, aa, dist);
#endif
  // Past the lineValue, the neighbour's own canvas draws the body: here only this glass's share of the
  // shadow the two cast together. Along the lineValue the two canvases cross-fade over a few px: the
  // one beneath draws its glass a little past the lineValue, and the one above fades in over it, so
  // what little the two pictures differ by (each blurs its own picture of the page) does not show
  // as a lineValue. cover: how much of the glass this canvas draws here.
  float cover = 1.0;
  if (uNearCount > 0.0) {
    outsideCol *= share;
    float fade = 4.0 * uCssPx;
    for (int i = 0; i < 4; i++) {
      if (float(i) >= uNearCount) break;
      float s = mine - nearD[i];
      if (uNearPair[i].xy.x > 0.5) cover *= step(s, fade + 2.0 * uDevicePx);
      else cover *= eased(fade, -fade, s);
    }
    if (cover <= 0.0 && !pre) {
      return outsideCol * (1.0 - mask);
    }
  }
  if (mask <= 0.0 && !pre) {
    return outsideCol;
  }

  // The lighting belongs to the body. A melted blob takes none of it (no reflection, inner
  // shading, rim light or caustic): its face stays flat, and the light fades out where it begins.
  float lit = 1.0;
  if (uBlobShape.y > 0.0) lit = 1.0 - eased(-2.0, 8.0, bodyRect(local - float2(uBodyX, 0.0), uCorners));
  // A blob with a glass of its own: its tint, frost and bend take over where the light leaves.
  float own = (1.0 - lit) * uBlobLine.z;
  float frostCover = lerp(uFrost, uBlobMat.x, own);
  float frostBlur = lerp(uFrostBlur, uBlobMat.y, own);
  float bendCurve = lerp(uBendCurve, uBlobMat.z, own);
  float edgeBand = lerp(uEdgeBand, uBlobMat.w, own);

  // Surface normal from the bevel height field.
  float e = 1.25 * scale;
  float h = height(local, bevel);
  float2 grad = float2(height(local + float2(e, 0.0), bevel) - h, height(local + float2(0.0, e), bevel) - h) / e;
  float3 normal = normalize(float3(-grad * 42.0 * scale, 1.0));
  float depth = clamp(1.0 - h, 0.0, 1.0);
  float edge = 1.0 - eased(0.0, bevel * edgeBand, -dist);
  float2 dir = normalize(float2(shape(local + float2(e, 0.0)) - dist, shape(local + float2(0.0, e)) - dist) + 1e-6);

  float3 glass;
  if (uTextured > 0.5 && uBezel.x > 0.0) {
    // Bezel bend (Glisse's optics, MIT). uBezel: the bevel's width, the pull at the very edge
    // (design units), the zoom, and how far apart the colours are read along the pull.
    // The way in from the rim turns smoothly round each corner: that of a shape whose corners
    // are at least as round as the bevel is wide (the field; see uFieldRadius).
    float fd = field(local);
    float2 way = normalize(float2(field(local + float2(e, 0.0)) - fd, field(local + float2(0.0, e)) - fd) + 1e-6);
    float x = clamp(-dist / uBezel.x, 0.0, 1.0);
    float pull = uBezel.y * (1.0 - sqrt((2.0 - x) * x));
    float2 middle = uCenter + float2(uBodyX, 0.0);
    float2 base = middle + (local - float2(uBodyX, 0.0)) / uBezel.z - way * pull;
#ifdef CIALLO_SHELL
    glass = shellBackdrop(toUv(base));
    // Dispersion has its own edge displacement when refraction is turned off.
    float spectralShift = uShellEffects.y * (1.0 - sqrt((2.0 - x) * x));
    if (spectralShift > 0.12) {
      float2 fringe = way * spectralShift / uUnit;
      glass.r = shellBackdrop(toUv(base + fringe)).r;
      glass.b = shellBackdrop(toUv(base - fringe)).b;
    }
#else
    float2 spread = way * pull * uBezel.w;
    // (Read apart by under a fifth of a device px, the colours are one reading.)
    bool split = dot(spread, spread) * uUnit * uUnit >= 0.04;
    if (frostBlur > 0.0 && dist < frostReach) {
      // Frosted: each colour gathers its own patch, where the weight of its readings lies.
      // (Deep in large glass it is read from the frost's own picture, as on every other bend.)
      float deep = frostDeep(dist);
      float3 frost = deep > 0.0 ? frostPicture(fc) : 0.0;
      if (deep < 1.0) {
        float3 here = split
          ? float3(frosted(base + spread * 0.7778, frostBlur).r, frosted(base, frostBlur).g, frosted(base - spread * 0.7778, frostBlur).b)
          : frosted(base, frostBlur);
        frost = lerp(here, frost, deep);
      }
      if (pre) {
        return float4(frost, 1.0);
      }
      glass = frost;
    } else if (split) {
      // Seven readings along the bend: red weighted to the far end, blue to the near, green
      // between, each as soft as the readings are apart, so the colours run into each other.
      float wide = max(log2(max(length(spread) * uUnit / 3.0, 1.0)), 0.0);
      float3 a = backdrop(toUv(base + spread), wide);
      float3 b = backdrop(toUv(base + spread * 0.6667), wide);
      float3 c = backdrop(toUv(base + spread * 0.3333), wide);
      float3 d = backdrop(toUv(base), wide);
      float3 f = backdrop(toUv(base - spread * 0.3333), wide);
      float3 g = backdrop(toUv(base - spread * 0.6667), wide);
      float3 k = backdrop(toUv(base - spread), wide);
      glass = float3(
        (a.r + b.r * 0.6667 + c.r * 0.3333) * 0.5,
        (b.g * 0.3333 + c.g * 0.6667 + d.g + f.g * 0.6667 + g.g * 0.3333) / 3.0,
        (f.b * 0.3333 + g.b * 0.6667 + k.b) * 0.5);
    } else {
      glass = backdrop(toUv(base), 0.0);
    }
#endif
    if (uSaturation != 1.0) glass = max(lerp(dot(glass, float3(0.2126, 0.7152, 0.0722)), glass, uSaturation), 0.0);
  } else if (uTextured > 0.5 && (uRadial.x > 0.0 || uRadial.y > 0.0)) {
    // Radial bend, then frost: the old SVG card's rim.
    float ratio = radialRatio(dist);
    float sharpLod = max(uBlurShift, 0.0);
    if (uFrostBlur > 0.0 && dist < frostReach) {
      float deep = frostDeep(dist);
      float3 frost = deep > 0.0 ? frostPicture(fc) : 0.0;
      if (deep < 1.0) frost = lerp(frostedRadial(local, dist, uFrostBlur * lerp(1.0, uFrostEdge, pow(ratio, 1.3))), frost, deep);
      if (pre) {
        return float4(frost, 1.0);
      }
      glass = uFrostMix < 1.0 ? lerp(bent(uCenter + local, radialBend(local, dist), uDisp * 0.35, sharpLod), frost, uFrostMix) : frost;
    } else {
      glass = bent(uCenter + local, radialBend(local, dist), uDisp * 0.35, sharpLod);
    }
    if (uSaturation != 1.0) glass = max(lerp(dot(glass, float3(0.2126, 0.7152, 0.0722)), glass, uSaturation), 0.0);
  } else if (uTextured > 0.5) {
    // Refraction: magnify the middle, bend inwards at the rim, split colours slightly.
    // A lens with square corners (uBand > 0) bends deeper than its corner radius. The
    // bend then follows a shape whose corners are at least that round: on the real
    // shape its direction would break along the diagonals. Mask and light keep the real shape.
    float bendEdge = edge;
    float2 bendDir = dir;
    if (uBand > 0.0) {
      float fd = field(local);
      bendDir = normalize(float2(field(local + float2(e, 0.0)) - fd, field(local + float2(0.0, e)) - fd) + 1e-6);
      bendEdge = 1.0 - eased(0.0, uBand, -fd);
    }
    float2 magnified = local / (uMag * h + 1.0);
    float2 bend = -bendDir * refract * pow(bendEdge, bendCurve);
    float split = uDisp * 0.35 * (1.0 - own);
    float lod = max(lerp(uBlurCenter, uBlurEdge, pow(bendEdge, 1.3)) + blurShift, 0.0);
    float2 at = uCenter + magnified;
    if (frostBlur > 0.0 && dist < frostReach) {
      // Frosted (inside the glass only: outside, nothing of it shows). The frost hides the
      // colour split, so one bent pointValue is enough; uFrostMix lets the sharp bend show through.
      float deep = frostDeep(dist);
      float3 frost = deep > 0.0 ? frostPicture(fc) : 0.0;
      if (deep < 1.0) frost = lerp(frosted(at + bend, frostBlur * lerp(1.0, uFrostEdge, pow(bendEdge, 1.3))), frost, deep);
      if (pre) {
        return float4(frost, 1.0);
      }
      glass = uFrostMix < 1.0 ? lerp(bent(at, bend, split, lod), frost, uFrostMix) : frost;
    } else {
      glass = bent(at, bend, split, lod);
    }
    // Vibrancy: what shows through, more (or less) saturated; a blob's own glass has its own.
    float vivid = lerp(uSaturation, uBlobLook.w, own);
    if (vivid != 1.0) glass = max(lerp(dot(glass, float3(0.2126, 0.7152, 0.0722)), glass, vivid), 0.0);
  } else {
    // Tinted glass: its own colour in the middle, thinning towards the rim.
    glass = lerp(uSurface, uColor, 1.0 - edge * uEdgeClear);
  }

  // (The frost's own pass ends here: where there is no frost, its picture is empty.)
  if (pre) {
    return float4(0,0,0,0);
  }

  // Top reflection.
  float top = ((1.0 - eased(-0.05, 0.75, ny)) * (1.0 - nx * 0.12) * uTopRefl * 0.6 + uTopBase) * lit;
  float3 topDim = uProfile.y > 0.5 ? 1.0 : dim(1.0 - float3(1.0, 1.0, 0.72) * top);
  glass *= topDim;
  float3 seenThrough = glass;

  // Frosted resting state: a still lens is the flat highlight colour.
  if (uProfile.y > 0.5) {
    float4 nearbySample = uBack.SampleLevel(linearMipClamp, position.xy / uScreen.zw, 5.0);
    float3 nearby = nearbySample.a > 1e-4 ? saturate(nearbySample.rgb / nearbySample.a) : glass;
    glass = adaptiveVeil(glass, nearby, frostCover);
  } else {
    glass = lerp(glass, lerp(uColor, uBlobLook.rgb, own), frostCover * step(0.5, uTextured));
  }
  // Melted into a neighbour (COHESION), the glass turns into that one's tint or colour across the
  // bridge. Clear glass beside tinted turns all the way by the lineValue, for the tinted side cannot
  // draw what lies behind: that one keeps its own look, and the clear side meets it there.
  float mirrorShare = 1.0;
  if (uNearCount > 0.0) {
    float3 sumLook = glass;
    float sumW = 1.0;
    float sumMirrors = 1.0;
    for (int i = 0; i < 4; i++) {
      if (float(i) >= uNearCount) break;
      bool clearNear = uNearLook[i].y > 0.5;
      float t = clearNear == (uTextured > 0.5) ? nearT[i] : (clearNear ? 0.0 : min(1.0, 2.0 * nearT[i]));
      float w = t / max(1.0 - t, 1e-4);
      float3 look = clearNear ? lerp(seenThrough, uNearTint[i].rgb, uNearTint[i].a) : lerp(uSurface, uNearTint[i].rgb, 1.0 - edge * uEdgeClear) * topDim;
      sumLook += w * look;
      sumW += w;
      sumMirrors += w * uNearMirror[i].w;
    }
    glass = sumLook / sumW;
    // What it mirrors is shared the same way: towards tinted glass, which mirrors nothing, it fades
    // out. Each canvas mirrors its own picture of the surroundings, so the mirror fades out across
    // the bridge too, to nothing on the lineValue: the middle of one body mirrors nothing anyway.
    mirrorShare = sumMirrors / sumW;
    for (int i = 0; i < 4; i++) {
      if (float(i) >= uNearCount) break;
      mirrorShare *= 1.0 - 4.0 * nearT[i] * (1.0 - nearT[i]);
    }
  }

  // Inner shading: just inside the rim, a wide band on the left, a deep ring.
  float up = clamp(-dir.y, 0.0, 1.0);
  float right = clamp(dir.x, 0.0, 1.0);
  float left = clamp(-dir.x, 0.0, 1.0);
  float down = clamp(dir.y, 0.0, 1.0);
  float inner = uInner * lit;
  float innerBand = eased(bevel * -0.19, bevel * -0.024, dist);
  glass *= dim(1.0 - innerBand * (up + left * 0.6 + right * 0.3 + down * 0.15) * inner * 2.2);
  float deepBand = eased(bevel * -0.73, bevel * -0.13, dist);
  glass *= dim(1.0 - deepBand * left * inner * 2.0);
  float hx = (dist + bevel * 0.45) / (bevel * 0.26);
  float ring = exp(-hx * hx);
  glass *= dim(1.0 - ring * (right * 0.9 + up * 0.5 + left * 0.4 + down * 0.3) * inner * 1.5);

  // Rim light + fresnel; leans a little towards the cursor when there is one.
  float fresnel = pow(clamp(1.0 - normal.z, 0.0, 1.0), 6.0);
  float rimW = max(uDevicePx * 1.1, scale) * uRimWidth;
  float rimLine = 1.0 - eased(0.0, rimW * 1.6, abs(dist + rimW * 1.8));
  float fall = exp(-(ly / (30.0 * scale)) * (ly / (30.0 * scale)));
  float studio = right * right * fall * 0.9 + down * down * 0.2 + left * left * 0.55;
  float lightCos = dot(dir, lightDir);
  float facing = clamp(lightCos, 0.0, 1.0);
  float away = clamp(-lightCos, 0.0, 1.0);
  float aimed = facing * facing * 0.9 + away * away * 0.55;
  float lean = uLightMix * 0.4;
  float rimDir = lerp(studio, aimed, lean);
  float front = lerp(right, facing, lean);
  float back = lerp(left, away, lean);
  // What this pointValue of the glass mirrors. The bevel is a curved mirror: its very edge looks far
  // out, the way the rim faces there, and the look shortens with depth, down to nothing at the
  // band's inner end (uMirror.z). So a neighbour's picture is squeezed into the rim, deepest
  // where it is nearest and thinner as the rim turns away from it: a crescent on a round glass,
  // on a pill a band that tapers round the ends. Each pointValue gathers a soft patch of the
  // surroundings (uSoft wide) at three places along its look, so the picture has no hard edge.
  // What the glass lies on is gathered the same way on the rim's inner side, as far in as the
  // look goes out (no further than the glass's shorter halfValue): the mirror shows what differs from
  // that, so a picture the glass lies on is not taken for a neighbour. It counts once it differs
  // from the page's surface by more than a neighbour's colour can reach in through those soft
  // patches (uUnder: from where, and where in full): on a plain page it is the surface itself.
#ifndef STUDIO_CARD
  if (uProfile.y > 0.5) {
    float backdropLuma = dot(glass, ADAPTIVE_LUMA);
    glass = lerp(glass, 1.0, saturate((rimLine * rimDir * uRim + fresnel * front * uFresnel) * lit));
    float depthDip = -dist / max(uCssPx, 1e-4);
    glass = liquidglassRim(glass, depthDip, backdropLuma, uLiquidGlassRim.x);
  } else {
  float into = clamp(-dist / mirrorShape.x, 0.0, 1.0);
  float look = mirrorShape.y * (1.0 - into);
  float2 rimAt = uCenter + local - dir * dist;
  float2 across = float2(-dir.y, dir.x) * mirrorShape.z * 0.7;
  bool mirrors = uMirror.x + uMirror.y > 0.0 && into < 1.0;
  float inside = min(uHalf.x, uHalf.y);
  float3 seen = 0.0;
  float3 under = mirrors ? 0.0 : uSurface;
  for (int i = 0; i < 3; i++) {
    float ahead = look * (0.4 + 0.3 * float(i));
    float2 at = rimAt + dir * ahead;
    seen += (around(at, mirrorShape.z) * 0.4 + around(at + across, mirrorShape.z) * 0.3 + around(at - across, mirrorShape.z) * 0.3) * uSeen[i];
    if (mirrors) {
      float2 below = rimAt - dir * min(ahead, inside);
      under += (around(below, mirrorShape.z) * 0.4 + around(below + across, mirrorShape.z) * 0.3 + around(below - across, mirrorShape.z) * 0.3) * uSeen[i];
    }
  }
  float3 lies = abs(under - uSurface);
  under = lerp(uSurface, under, eased(uUnder.x, uUnder.y, max(max(lies.r, lies.g), lies.b)));
  // The light is white where it lands; the far side and the bottom are lit by what bounces back
  // from the surroundings, and take their colour (white from anything dark or grey).
  float seenMax = max(max(seen.r, seen.g), seen.b);
  float3 bounce = lerp(1.0, seen / max(seenMax, 1e-3), eased(0.08, 0.5, seenMax) * uBounce.y);
  float3 rimCol = lerp(1.0, bounce, down * 0.6);
  rimCol = lerp(rimCol, bounce * uBounce.x, back * 0.85);
  glass += rimCol * (rimLine * rimDir * uRim + fresnel * front * uFresnel * step(0.001, uRim)) * lit;

  // Reflection: the rim mirrors what differs from what the glass lies on (the page's surface, or
  // the picture under it). A neighbour of another colour shows on the rim that faces it; a darker
  // one dims it a little. What lies under the glass itself shows through it and is mirrored
  // nowhere: the tint covers the glass to its edge.
  // (uMirror: on the lineValue, in the band inside it, that band's depth, the dimming. uSeen.w: the gain.)
  // much: how far what is seen differs from what is under; hue: that difference at full strength.
  float3 differs = (seen - under) * uSeen.w;
  float much = max(max(abs(differs.r), abs(differs.g)), abs(differs.b));
  float3 hue = differs / max(much, 1e-4);
  much = min(much, 1.0);
  // On the rim it is the rim light's own lineValue, no thicker; the band begins inside that lineValue.
  float band = pow(1.0 - into, uFall) * uMirror.y * eased(0.0, rimW * 1.8, -dist);
  float mirror = min(lit * max(rimLine * uMirror.x, band), 1.0) * much * mirrorShare;
  // What it lacks of the colour under the glass is taken out of the glass; then the glass is
  // lifted towards the neighbour's colour: dark glass mirrors it on any page.
  glass *= 1.0 - max(-hue, 0.0) * mirror * uMirror.w;
  glass += max(clamp(under + hue, 0.0, 1.0) - glass, 0.0) * mirror;
  }
#endif

  // Glow: light let in at one pointValue, fading smoothly with distance. It brightens whatever glass
  // is near, evenly from the middle to the rim, a melted blob included (the halo is above),
  // unless the light is kept to the body (uGlowBlob: how much of it the blob takes).
  // Melted, the light of a press on a neighbour runs on into this side of the bridge.
  float glassL = max(dot(glass, float3(0.2126, 0.7152, 0.0722)), 1e-4);
  float glowHere = glowAt * lerp(uGlowBlob, 1.0, lit);
  if (uNearCount > 0.0) glowHere = glowHere * ownLight + glowNear;
  glass *= pow(glassL, 1.0 / (1.0 + glowHere)) / glassL;

  // Pointer light (LIGHT): white laid over the glass, strongest where the press landed and falling
  // off evenly to nothing at its radius. (uLight: its centre, its radius, how white.)
  float white = uLight.w > 0.0 ? uLight.w * max(1.0 - length(local - uLight.xy) / max(uLight.z, 1e-3), 0.0) : 0.0;
  if (uNearCount > 0.0) white = white * ownLight + lightNear;
  if (white > 0.0) glass = lerp(glass, 1.0, min(white, 1.0));

  // Caustic: warm light gathering inside the bottom edge.
  if (uProfile.y <= 0.5) glass += float3(1.0, 0.92, 0.86) * eased(0.72, 0.98, depth) * down * uCaustic * lit;

  // Bordered body (outline buttons): a flat lineValue just inside the edge.
  glass = lerp(glass, lineColor, eased(-lineWidth - aa, -lineWidth + aa, dist) * lineAlpha);
  // An outline on the very edge, over that lineValue: what is left of the lineValue shows just inside it.
  if (uOutlineWidth > 0.0) glass = lerp(glass, uOutline.rgb, eased(-uOutlineWidth - aa, -uOutlineWidth + aa, dist) * uOutline.a);
  // The light on a bezel's rim (Glisse's, as iOS draws it): a lineValue brightest at the very edge
  // and gone 1.22px in, slightly bowed. A light from the upper left lights the left side and the
  // top, its echo the right side and the bottom; it fades out over the corners between and is a
  // little wider on the two it faces.
  if (uBezelShine > 0.0) {
    float toLight = abs(dir.x + dir.y);
    float along = max(-dist, 0.0) / (1.22 * uCssPx * sqrt(max(1.0, toLight)));
    if (along < 1.0) glass = lerp(glass, 1.0, uBezelShine * pow(min(1.0, toLight), 1.5) * (1.0 - pow(along, 1.5)));
  }
  // ...and the lineValue of a blob with its own glass, in its own shade.
  glass = lerp(glass, uBlobLine.w, eased(-uBlobLine.x - aa, -uBlobLine.x + aa, dist) * uBlobLine.y * own);
#ifdef CIALLO_SHELL
  float edgeFade = eased(uBezel.x * 0.62, uBezel.x, depthInside);
  if (edgeFade > 0.0) glass = lerp(glass, shellBackdrop(px / uSize), edgeFade);
  return shellOutput(glass, position.xy, clipAlpha);
#else
  float4 col = lerp(outsideCol, float4(clamp(glass, 0.0, 1.0), 1.0), mask * cover);
  // Front layer (selected labels) sits on the frosted pill and fades as the lens clears.
  float4 fg = uFront.SampleLevel(linearMipClamp, position.xy / uScreen.zw, 0.0) * mask * cover * uFrost * step(0.5, uTextured);
  return fg + col * (1.0 - fg.a);
#endif
}
