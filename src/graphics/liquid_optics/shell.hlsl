// Dedicated lightweight liquid-glass shell pipeline for Ciallo.
// Skia supplies premultiplied foreground pixels at native window resolution.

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
    float4 uShellEffects; // Blur, classic dispersion, enhanced, classic profile.
    float4 uShellPointer; // Window pixel xy, intensity, encoded contour depth in physical pixels.
    float4 uShellStyle;   // Liquid Glass flag, bare readouts, Adaptive frost, child glass mip.
    float4 uProfile;      // Shared layout with optics.hlsl.
    float4 uLiquidGlassOptics;  // Center magnification, bevel pixels, reflection, roughness.
    float4 uLiquidGlassRim;     // Neutral outline, dim, lift, inner glint.
    float4 uLiquidGlassFace;    // Saturation, diffusion, face sheen, local adaptation.
    float4 uLiquidGlassBevel;   // Curvature, spectral band pixels, refraction pixels, spectral offset pixels.
    float4 uLiquidGlassInner;   // Inner frame filter variance and weight.
    float4 uLiquidGlassDepth;   // Inner shadow, width in pixels, seam.
    float4 uLiquidGlassLens;    // Dome, spectral softness, caustic, corner reach.
    float4 uLiquidGlassEdge;    // x: grazing reflection, y: uNearData holds an animated island pair.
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
#define uCorners uCornersData
#define uFieldCorners uFieldCornersData
#define uRim uRimData.x
#define uCaustic uCausticData.x
#define uInner uInnerData.x
#define uTopRefl uTopReflData.x
#define uTopBase uTopBaseData.x
#define uRimWidth uRimWidthData.x
#define uFresnel uFresnelData.x
#define uLightMix uLightMixData.x
#define uSurface uSurfaceData.xyz
#define uBorder uBorderData.xyz
#define uBorderWidth uBorderWidthData.x
#define uBorderAlpha uBorderAlphaData.x
#define uOutline uOutlineData
#define uOutlineWidth uOutlineWidthData.x
#define uSaturation uSaturationData.x
#define uBezel uBezelData
#define uBezelShine uBezelShineData.x
#define uCssPx uCssPxData.x
#define uReach uReachData.x
#define uMirror uMirrorData
#define uSeen uSeenData
#define uBounce uBounceData.xy
#define uFall uFallData.x
#define uUnder uUnderData.xy
#define uScreen uScreenData

Texture2D<float4> uBack : register(t0);
Texture2D<float4> uFront : register(t1);
Texture2D<float4> uAround : register(t2);
Texture2D<float4> uFrostPic : register(t3);
SamplerState linearMipClamp : register(s0);

static const float3 LUMA_WEIGHTS = float3(0.2126, 0.7152, 0.0722);

float4 fullscreen(uint id : SV_VertexID) : SV_Position {
    return float4(id == 2 ? 3.0 : -1.0, id == 1 ? -3.0 : 1.0, 0.0, 1.0);
}

float eased(float lo, float hi, float x) {
    float t = saturate((x - lo) / (hi - lo));
    return t * t * (3.0 - 2.0 * t);
}

float fwidthExact(float d) {
    return abs(ddx(d)) + abs(ddy(d));
}

float dim(float k) {
    return pow(clamp(k, 0.0, 1.0), 1.0 / 2.2);
}

float3 dim3(float3 k) {
    return pow(clamp(k, 0.0, 1.0), 1.0 / 2.2);
}

float roundRect(float2 p, float2 b, float r) {
    float2 q = abs(p) - b + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

float shellShape(float2 p) {
    float r = p.x < 0.0 ? (p.y < 0.0 ? uCorners.x : uCorners.w)
                        : (p.y < 0.0 ? uCorners.y : uCorners.z);
    return roundRect(p - float2(uBodyX, 0.0), uHalf, r);
}

float shellField(float2 p) {
    float r = p.x < 0.0 ? (p.y < 0.0 ? uFieldCorners.x : uFieldCorners.w)
                        : (p.y < 0.0 ? uFieldCorners.y : uFieldCorners.z);
    return roundRect(p - float2(uBodyX, 0.0), uHalf, r);
}

float shellHeight(float2 p, float bevel) {
    float t = pow(clamp(-shellShape(p) / bevel, 0.0, 1.0), 1.0 / 1.4);
    return sqrt(1.0 - (1.0 - t) * (1.0 - t));
}

float2 backdropUvFromPx(float2 roiPx) {
    return clamp((roiPx + uScreen.xy + uShellSample.xy) / uShellSample.zw, 0.0005, 0.9995);
}

float2 backdropUvFromDesign(float2 designPt) {
    return backdropUvFromPx(designPt * uUnit);
}

float3 sampleRawBackdrop(float2 uv) {
    float4 c = uBack.SampleLevel(linearMipClamp, uv, 0.0);
    return c.rgb + (1.0 - c.a) * uSurface;
}

float3 sampleBlurBackdrop(float2 uv, float lod) {
    float4 c = uAround.SampleLevel(linearMipClamp, uv, lod);
    return c.rgb + (1.0 - c.a) * uSurface;
}

float3 sampleRawBackdropLinear(float2 uv) {
    return srgbToLinear(sampleRawBackdrop(uv));
}

float3 sampleBlurBackdropLinear(float2 uv, float lod) {
    return srgbToLinear(sampleBlurBackdrop(uv, lod));
}

// ---------------------------------------------------------------------------
// 1. 局部双 Kawase 模糊（1/2 -> 1/4 分辨率，线性光能量守恒滤波）+ 16x8 统计与脏检测
// ---------------------------------------------------------------------------

float4 shellBlurDownPixel(float4 pos : SV_Position) : SV_Target {
    // uShellSample: [src_w, src_h, dst_w, dst_h], uShellEffects.x: offset_scale
    float2 uv = pos.xy / uShellSample.zw;
    float2 hp = (0.5 / uShellSample.zw) * max(uShellEffects.x, 0.5);
    float3 sum = srgbToLinear(uBack.SampleLevel(linearMipClamp, uv, 0.0).rgb) * 4.0;
    sum += srgbToLinear(uBack.SampleLevel(linearMipClamp, uv - hp, 0.0).rgb);
    sum += srgbToLinear(uBack.SampleLevel(linearMipClamp, uv + hp, 0.0).rgb);
    sum += srgbToLinear(uBack.SampleLevel(linearMipClamp, uv + float2(hp.x, -hp.y), 0.0).rgb);
    sum += srgbToLinear(uBack.SampleLevel(linearMipClamp, uv - float2(hp.x, -hp.y), 0.0).rgb);
    return float4(linearToSrgb(sum * 0.125), 1.0);
}

float4 shellBlurUpPixel(float4 pos : SV_Position) : SV_Target {
    // uShellSample: [src_w, src_h, dst_w, dst_h], uShellEffects.x: offset_scale
    float2 uv = pos.xy / uShellSample.zw;
    float2 hp = (0.5 / uShellSample.xy) * max(uShellEffects.x, 0.5);
    float3 sum = 0.0;
    sum += srgbToLinear(uBack.SampleLevel(linearMipClamp, uv + float2(-hp.x * 2.0, 0.0), 0.0).rgb);
    sum += srgbToLinear(uBack.SampleLevel(linearMipClamp, uv + float2(-hp.x, hp.y), 0.0).rgb) * 2.0;
    sum += srgbToLinear(uBack.SampleLevel(linearMipClamp, uv + float2(0.0, hp.y * 2.0), 0.0).rgb);
    sum += srgbToLinear(uBack.SampleLevel(linearMipClamp, uv + float2(hp.x, hp.y), 0.0).rgb) * 2.0;
    sum += srgbToLinear(uBack.SampleLevel(linearMipClamp, uv + float2(hp.x * 2.0, 0.0), 0.0).rgb);
    sum += srgbToLinear(uBack.SampleLevel(linearMipClamp, uv + float2(hp.x, -hp.y), 0.0).rgb) * 2.0;
    sum += srgbToLinear(uBack.SampleLevel(linearMipClamp, uv + float2(0.0, -hp.y * 2.0), 0.0).rgb);
    sum += srgbToLinear(uBack.SampleLevel(linearMipClamp, uv + float2(-hp.x, -hp.y), 0.0).rgb) * 2.0;
    return float4(linearToSrgb(sum / 12.0), 1.0);
}

float3 crystalBodyForSurface(float3 color, float regular, bool supportReadouts);

float encodeShellLuminance(float3 rgb) {
    rgb = saturate(rgb);
    float3 lo = rgb / 12.92;
    float3 hi = pow((rgb + 0.055) / 1.055, 2.4);
    float y = dot(lerp(lo, hi, step(0.04045, rgb)), LUMA_WEIGHTS);
    return y <= 0.0031308 ? 12.92 * y : 1.055 * pow(y, 1.0 / 2.4) - 0.055;
}

float4 shellStatsPixel(float4 pos : SV_Position) : SV_Target {
    // uShellSample: [uv_left, uv_top, uv_width, uv_height], uScreen.zw: [stats_w, stats_h]
    bool quotaRow = pos.y >= uScreen.w;
    float2 cell = floor(pos.xy) - float2(0.0, quotaRow ? uScreen.w : 0.0);
    float2 stepUv = uShellSample.zw / max(uScreen.zw, 1.0);
    float2 baseUv = uShellSample.xy + cell * stepUv;
    float2 offsets[4] = {
        float2(0.25, 0.25),
        float2(0.75, 0.25),
        float2(0.25, 0.75),
        float2(0.75, 0.75)
    };
    float3 avgRgb = 0.0;
    float detail = 0.0;
    float coverage = 0.0;
    [unroll] for (int i = 0; i < 4; i++) {
        float2 uv = clamp(baseUv + offsets[i] * stepUv, 0.001, 0.999);
        float4 sharp = uBack.SampleLevel(linearMipClamp, uv, 0.0);
        float3 soft = uAround.SampleLevel(linearMipClamp, uv, 0.5).rgb;
        avgRgb += soft;
        coverage += sharp.a;
        detail += dot(abs(sharp.rgb - soft), LUMA_WEIGHTS);
    }
    avgRgb *= 0.25;
    if (quotaRow) {
        // The lower 16x8 grid feeds foreground selection. BGRA byte order is
        // capsule, clear, regular, raw. Keep the original change detector above it.
        float3 capsule = crystalBodyForSurface(avgRgb, 0.0, true);
        float3 clear = crystalBodyForSurface(avgRgb, 0.0, false);
        float3 panel = crystalBodyForSurface(avgRgb, 1.0, false);
        return float4(encodeShellLuminance(panel), encodeShellLuminance(clear),
            encodeShellLuminance(capsule), encodeShellLuminance(avgRgb));
    }
    // Reserve detail 255 for an uninitialized, fully transparent sample.
    // Opaque black is ordinary desktop content and must stay valid.
    bool empty = coverage == 0.0 && detail == 0.0 && all(avgRgb == 0.0);
    return float4(avgRgb, empty ? 1.0 : min(detail * 1.15, 254.0 / 255.0));
}

// ---------------------------------------------------------------------------
// Only the desktop image passes through these optics. Renderer-supplied color is premultiplied.
float3 crystalBodyForSurface(float3 color, float regular, bool supportReadouts) {
    if (uShellStyle.x > 0.5) return color;
    float enhanced = uShellEffects.z * regular;
    float luma = dot(color, LUMA_WEIGHTS);
    float shoulder = saturate((luma - 0.72) / 0.28);
    float gain = 1.0 - shoulder * shoulder * (0.08 + 0.10 * regular + 0.04 * enhanced);
    float3 vivid = max(0.0, lerp(luma, color, lerp(1.12, 1.18, regular)));
    float3 body = lerp(vivid * gain, float3(0.035, 0.055, 0.085), 0.09 + 0.13 * regular + 0.04 * enhanced);
    if (supportReadouts) {
        // These readouts sit directly on the outer glass. Retain the dark Clear
        // response and compress only brighter samples, including saturated taskbar colors.
        float level = lerp(dot(body, LUMA_WEIGHTS), max(body.r, max(body.g, body.b)), 0.72);
        const float knee = 0.23;
        if (level > knee) {
            float over = level - knee;
            float mapped = knee + over / (1.0 + (3.80 + 0.55 * uShellEffects.z) * over);
            body *= mapped / level;
        }
    }
    return body;
}

float3 crystalBody(float3 color) {
    return crystalBodyForSurface(color, uShellEffects.w, uShellStyle.y > 0.5);
}

// x: backdrop mip, y: mix between the sharp and soft samples.
float2 shellBlur(float blur) {
    float regular = uShellEffects.w;
    float enhanced = uShellEffects.z * regular;
    // Keep the knob continuous at zero. At the default 20%, a Regular panel suppresses fine type.
    float strength = saturate(blur * (5.0 - 4.0 * blur));
    float lod = lerp(0.20, 1.20, regular) + blur * 1.3 + 0.24 * enhanced;
    float weight = lerp(0.47 * blur, max(blur, strength * (0.87 + 0.10 * enhanced)), regular);
    return float2(lod, weight);
}

float3 sampleShellGlass(float2 uv, bool isBezel) {
    float3 sharp = sampleRawBackdrop(uv);
    float blur = saturate(uShellEffects.x);
    if (blur <= 0.0) return sharp;
    float2 kernel = shellBlur(blur);
    return lerp(sharp, sampleBlurBackdrop(uv, kernel.x), isBezel ? kernel.y * 0.55 : kernel.y);
}

static const float LIQUIDGLASS_FROST_SIGMA = 2.6;

float3 adaptiveSubglassLinear(float3 shellLin, float2 uv, float cover, float outerVariance) {
    if (cover <= 0.0) return shellLin;
    float variance = exp2(uShellStyle.w * 2.0) + outerVariance;
    float3 softLin = sampleBlurBackdropLinear(uv, 0.5 * log2(variance));
    if (uShellStyle.z <= 0.0) return lerp(shellLin, softLin, cover);
    float3 vicinityLin = sampleBlurBackdropLinear(uv, 3.0);
    return lerp(shellLin, adaptiveVeilLinear(softLin, vicinityLin, uShellStyle.z), cover);
}

float3 innerGlassLinear(float3 shellLin, float2 uv, float cover, float outerVariance) {
    if (cover <= 0.0 || uLiquidGlassInner.y <= 0.0) return shellLin;
    float variance = outerVariance + uLiquidGlassInner.x;
    float lod = 0.5 * log2(max(variance, 1.0));
    return lerp(shellLin, sampleBlurBackdropLinear(uv, lod), cover * uLiquidGlassInner.y);
}

float4 shellOutput(float3 bgColor, float2 position, float coverage) {
    float4 ink = uFrostPic.Load(int3(int2(position), 0));
    return float4((ink.rgb + saturate(bgColor) * (1.0 - ink.a)) * coverage, coverage);
}

// Hue-preserving vibrancy in linear light: lifts chromatic richness while keeping
// neutral gray bit-exact and preventing out-of-gamut channel clipping.
float3 boostLinearChroma(float3 lin, float saturation) {
    if (saturation == 1.0) return lin;
    float gray = dot(lin, ADAPTIVE_LUMA);
    float3 chroma = lin - gray;
    float high = max(chroma.r, max(chroma.g, chroma.b));
    float low = min(chroma.r, min(chroma.g, chroma.b));
    if (high - low <= 1e-5) return lin;
    float limit = min((1.0 - gray) / max(high, 1e-5), gray / max(-low, 1e-5));
    float boost = saturation - 1.0;
    float strength = boost > 0.0
        ? boost * lerp(1.55, 0.55, smoothstep(0.35, 0.88, gray))
        : boost;
    float factor = max(0.0, min(1.0 + strength, max(1.0, limit)));
    return saturate(gray + chroma * factor);
}

float3 liquidglassFaceLinear(float3 glassLin, float2 neighborhoodUv, float2 surfacePt, float across,
                       out float3 outNearbyLin) {
    float vibrancy = max(uLiquidGlassFace.x - 1.0, 0.0);
    glassLin = boostLinearChroma(glassLin, uLiquidGlassFace.x);
    outNearbyLin = glassLin;

    // Wide-radius linear-light neighborhood sample shared by chromatic subsurface
    // scattering, frosted diffusion, adaptive veil, and tinted optical highlights.
    [branch] if (uLiquidGlassFace.y > 0.0 || uLiquidGlassFace.w > 0.0 || vibrancy > 0.0 || uLiquidGlassFace.z > 0.0) {
        float3 nearbyLin = sampleBlurBackdropLinear(neighborhoodUv, 2.45);
        outNearbyLin = nearbyLin;
        float3 vividNearby = boostLinearChroma(nearbyLin, max(uLiquidGlassFace.x, 1.24));
        float3 nearbySrgb = linearToSrgb(vividNearby);
        float srgbMax = max(nearbySrgb.r, max(nearbySrgb.g, nearbySrgb.b));
        float srgbMin = min(nearbySrgb.r, min(nearbySrgb.g, nearbySrgb.b));
        float srgbSpan = srgbMax - srgbMin;
        float srgbSat = srgbSpan / max(srgbMax, 1e-4);
        // Perceptual chroma gate: strictly 0 on neutral gray, while rich dark colors
        // (navy, rose, indigo) and light pastels still receive luminous linear scattering.
        float chromaticPower = smoothstep(0.025, 0.28, srgbSpan) * smoothstep(0.05, 0.34, srgbSat);
        float nearbyPeak = max(vividNearby.r, max(vividNearby.g, vividNearby.b));

        // Luminous chromatic subsurface scattering & internal ambient bloom:
        // bright or colorful surroundings softly diffuse color energy through the glass slab.
        if (vibrancy > 0.0 && chromaticPower > 0.0) {
            float scatterMix = saturate(vibrancy * 0.68) * chromaticPower;
            glassLin = lerp(glassLin, max(glassLin, vividNearby), 0.16 * scatterMix);
            // Boost subtle luminous color glow in linear light so dark rich gradients feel lit from within.
            float3 bloomLight = vividNearby * (0.30 * saturate(vibrancy * 2.5) * chromaticPower);
            glassLin = addOpticalLight(glassLin, bloomLight);
        }

        // Color-preserving bi-polar frosted subsurface diffusion:
        // stays deep & velvety on dark backdrops, lifts into sunlit pearlescent quartz on light ones.
        if (uLiquidGlassFace.y > 0.0) {
            float nearbyLum = dot(nearbyLin, ADAPTIVE_LUMA);
            float3 pureHue = nearbyPeak > 1e-4 ? (vividNearby / nearbyPeak) : float3(1.0, 1.0, 1.0);
            float scatterLum = lerp(0.048, 0.985, smoothstep(0.02, 0.92, pow(saturate(nearbyLum), 0.56)));
            float3 frostedTint = lerp(scatterLum.xxx, pureHue * max(scatterLum, nearbyPeak), 0.80);
            float3 scatterTarget = lerp(vividNearby, frostedTint, 0.68);
            glassLin = lerp(glassLin, scatterTarget, uLiquidGlassFace.y * 0.42);
        }

        // Hue-preserving adaptive glass veil.
        if (uLiquidGlassFace.w > 0.0) {
            glassLin = adaptiveVeilLinear(glassLin, nearbyLin, 0.065 * uLiquidGlassFace.w);
        }
    }

    // Preserve exact sRGB dim/lift calibration when user sliders are active.
    if (uLiquidGlassRim.y > 0.0 || uLiquidGlassRim.z > 0.0) {
        float3 srgb = linearToSrgb(glassLin);
        srgb = lerp(srgb * (1.0 - uLiquidGlassRim.y), 1.0, uLiquidGlassRim.z);
        glassLin = srgbToLinear(srgb);
    }

    if (uLiquidGlassFace.z > 0.0) {
        // Broad glancing optical window over the face, subtly tinted by transmitted
        // glass color so highlights look luminous instead of chalky white paint.
        float2 p = (surfacePt - float2(uBodyX, 0.0)) / max(uHalf, 1e-4);
        float up = p.y + 0.48;
        float light = saturate(1.0 - 0.64 * p.x * p.x - 1.35 * up * up);
        float sheen = light * light * smoothstep(0.0, 0.90, across);
        float nearbyPeak = max(outNearbyLin.r, max(outNearbyLin.g, outNearbyLin.b));
        float3 sheenHue = nearbyPeak > 0.02
            ? lerp(float3(1.0, 1.0, 1.0), outNearbyLin / nearbyPeak, 0.34)
            : float3(1.0, 1.0, 1.0);
        glassLin = addOpticalLight(glassLin, sheenHue * (0.24 * uLiquidGlassFace.z * sheen));
    }
    return glassLin;
}

float2 liquidglassFieldNormal(float2 local) {
    float r = local.x < 0.0 ? (local.y < 0.0 ? uFieldCorners.x : uFieldCorners.w)
                            : (local.y < 0.0 ? uFieldCorners.y : uFieldCorners.z);
    float2 p = local - float2(uBodyX, 0.0);
    float2 q = abs(p) - uHalf + r;
    float2 corner = max(q, 0.0);
    float lengthSq = dot(corner, corner);
    float2 flat = q.x > q.y ? float2(1.0, 0.0) : float2(0.0, 1.0);
    return (lengthSq > 1e-8 ? corner * rsqrt(max(lengthSq, 1e-8)) : flat) * sign(p);
}

float2 liquidglassCornerKnot(uint slot) {
    float4 pair = uNearShapeData[slot >> 1u];
    return (slot & 1u) == 0u ? pair.xy : pair.zw;
}

float2 liquidglassCornerProfile(float d) {
    float coord = saturate(d) * 7.0;
    uint slot = min(uint(coord), 6u);
    float t = coord - float(slot);
    float2 a = liquidglassCornerKnot(slot);
    float2 b = liquidglassCornerKnot(slot + 1u);
    float m0 = a.y / 7.0;
    float m1 = b.y / 7.0;
    float c2 = 3.0 * (b.x - a.x) - 2.0 * m0 - m1;
    float c3 = 2.0 * (a.x - b.x) + m0 + m1;
    return float2(a.x + t * (m0 + t * (c2 + t * c3)),
                  (m0 + t * (2.0 * c2 + 3.0 * t * c3)) * 7.0);
}

float3 liquidglassRoundedField(float2 local) {
    float reach = uLiquidGlassLens.w;
    if (reach <= 0.0) return float3(-shellShape(local), liquidglassFieldNormal(local));

    float2 p = local - float2(uBodyX, 0.0);
    float2 inset = uHalf - abs(p);
    float2 corner = reach - inset;
    [branch] if (min(corner.x, corner.y) >= 0.0) {
        // Project to the outline before evaluating the tangent. Both straight
        // joins use the end knot even for pixels underneath the curved surface.
        float diagonal = corner.y - corner.x;
        float ratio = abs(diagonal) / max(corner.x + corner.y, 1e-6);
        float d = abs(diagonal) * rsqrt(max(dot(corner, corner), 1e-12));
        float2 first = liquidglassCornerProfile(d);
        d = saturate(d - (d - ratio * (2.0 - first.x)) / (1.0 + ratio * first.y));
        float2 profile = liquidglassCornerProfile(d);
        float slope = sign(diagonal) * profile.y;
        float2 normal = normalize(float2(1.0 - slope, 1.0 + slope));
        float signedD = sign(diagonal) * d;
        float2 outline = 0.5 * reach * (profile.x + float2(signedD, -signedD));
        return float3(dot(inset - outline, normal), normal * sign(p));
    }
    float2 flat = inset.x < inset.y ? float2(1.0, 0.0) : float2(0.0, 1.0);
    return float3(min(inset.x, inset.y), flat * sign(p));
}

float smoother(float x) {
    return x * x * x * (x * (6.0 * x - 15.0) + 10.0);
}

float3 liquidglassFilteredSampleLinear(float2 uv, float sigma) {
    float3 colorLin = 0.0;
    [branch] if (sigma <= 0.20) {
        colorLin = sampleRawBackdropLinear(uv);
    } else if (sigma >= LIQUIDGLASS_FROST_SIGMA) {
        colorLin = sampleBlurBackdropLinear(uv, log2(sigma / LIQUIDGLASS_FROST_SIGMA));
    } else {
        // A separable five-tap Gaussian in linear light, paired into nine bilinear samples.
        // Preserves physical highlight energy and transitions smoothly to the Kawase pyramid.
        float spacing = max(1.0, sigma / 1.35);
        float weight1 = exp(-0.5 * (spacing * spacing) / (sigma * sigma));
        float ratio = weight1 * weight1 * weight1;
        float side = weight1 * (1.0 + ratio);
        float2 offset = (spacing * (1.0 + ratio / (1.0 + ratio))) / uShellSample.zw;
        float2 x = float2(offset.x, 0.0);
        float2 y = float2(0.0, offset.y);
        float3 axial = sampleRawBackdropLinear(uv - x) + sampleRawBackdropLinear(uv + x)
                     + sampleRawBackdropLinear(uv - y) + sampleRawBackdropLinear(uv + y);
        float3 diagonal = sampleRawBackdropLinear(uv - x - y) + sampleRawBackdropLinear(uv - x + y)
                        + sampleRawBackdropLinear(uv + x - y) + sampleRawBackdropLinear(uv + x + y);
        float norm = rcp(1.0 + 2.0 * side);
        colorLin = (sampleRawBackdropLinear(uv) + side * (axial + side * diagonal)) * (norm * norm);
        float broad = smoothstep(1.5, LIQUIDGLASS_FROST_SIGMA, sigma);
        [branch] if (broad > 0.0) colorLin = lerp(colorLin, sampleBlurBackdropLinear(uv, 0.0), broad);
    }
    return colorLin;
}

// (signed distance, outward unit gradient) of the same horizontal capsules as LiquidFlow.
float3 islandCap(float2 p, float4 cap) {
    float2 d = p - float2(clamp(p.x, cap.x, cap.y), cap.z);
    float len = length(d);
    return float3(len - cap.w, d / max(len, 1e-4));
}

float3 islandSurface(float2 position) {
    float4 frame = uNearData[0];
    float2 p = (position - frame.xy) * float2(frame.z, 1.0) / frame.w;
    float4 l = uNearData[1], r = uNearData[2], neck = uNearData[3];
    float3 a = islandCap(p, l);
    float3 b = islandCap(p, r);
    float radius = min(l.w, r.w);
    float2 offset = p - float2(neck.x, 0.5 * r.z);
    float2 range = float2(17.0, 0.54 * radius);
    float2 t = saturate((abs(offset) - float2(8.0, 0.45 * radius)) / range);
    float2 w = 1.0 - t * t * (3.0 - 2.0 * t);
    float k = neck.y * w.x * w.y;
    float2 dk = -6.0 * t * (1.0 - t) * sign(offset) / range * neck.y * w.yx;
    float h = saturate(0.5 + 0.5 * (a.x - b.x) / max(k, 1e-4));
    float sd = lerp(a.x, b.x, h) - k * h * (1.0 - h);
    float2 g = lerp(a.yz, b.yz, h) - dk * h * (1.0 - h);
    // Fade the horizontal deflection through the saddle. A vanishing slope cannot
    // provide a direction and must never flip between two full-strength normals.
    float s2 = dot(g, g);
    float flatten = saturate(1.0 - s2);
    float2 normal = g * rsqrt(max(1e-6, s2 + 0.32 * flatten * flatten));
    float depth = -sd * frame.w / clamp(sqrt(s2), 0.42, 1.35);
    return float3(depth, normal * float2(frame.z, 1.0));
}

float3 liquidglass(float2 position, float2 px, float2 local, float depthPx,
                  float2 fieldNormal, float childCoverage, float innerCoverage) {
    float dip = max(uCssPx * uUnit, 1e-4);
    float width = uLiquidGlassOptics.y;
    float across = width > 0.0 ? saturate(depthPx / width) : 1.0;
    float edge = 1.0 - across;
    float curve = uLiquidGlassBevel.x;
    float bendExponent = 1.1 + curve;
    float2 fromCenter = local - float2(uBodyX, 0.0);
    float2 u = fromCenter / max(uHalf, 1e-4);
    float counterLight = 0.0;
    float pinch = 0.0;
    [branch] if (uLiquidGlassEdge.y > 0.5) {
        // Anchor magnification and highlight position to each lobe *before* detachment.
        float4 frame = uNearData[0], a = uNearData[1], b = uNearData[2], neck = uNearData[3];
        float2 p = (position - frame.xy) * float2(frame.z, 1.0) / frame.w;
        float reach = clamp(neck.y * 0.60, 1.0, 8.0);
        float blend = smoothstep(neck.x - reach, neck.x + reach, p.x) * neck.z;
        float2 centerA = float2(0.5 * (a.x + a.y), a.z);
        float2 centerB = float2(0.5 * (b.x + b.y), b.z);
        float2 halfA = float2(0.5 * (a.y - a.x) + a.w, a.w);
        float2 halfB = float2(0.5 * (b.y - b.x) + b.w, b.w);
        float2 signAxis = float2(frame.z, 1.0);
        fromCenter = (p - lerp(centerA, centerB, blend)) * signAxis * (frame.w / uUnit);
        u = lerp((p - centerA) / halfA, (p - centerB) / halfB, blend) * signAxis;
        local = float2(uBodyX, 0.0) + u * uHalf;
        // The two facing surfaces return some light to one another as the neck rolls apart.
        float nx = (p.x - neck.x) / 14.0;
        float facing = saturate(dot(fieldNormal, fieldNormal));
        counterLight = neck.w * exp(-nx * nx) * facing;
        pinch = neck.w * (1.0 - smoothstep(0.08, 0.94, facing)) * exp(-2.0 * nx * nx);
    }
    // Ease the face magnification across its full area before adding the rim bend.
    float invCenter = rcp(1.0 + uLiquidGlassOptics.x);
    float2 squared = u * u;
    float faceCurve = lerp(0.04, 0.24, uLiquidGlassLens.x) * 0.5 * dot(squared, squared);
    float inverseScale = lerp(invCenter, 1.0, saturate(faceCurve));
    float2 bent = px + fromCenter * ((inverseScale - 1.0) * uUnit);

    float seamAt = lerp(1.2, 2.8, saturate(width / (24.0 * dip))) * dip;
    float2 normal = fieldNormal;
    bool shadowWall = uLiquidGlassDepth.x > 0.0 && depthPx < uLiquidGlassDepth.y;
    bool seamWall = uLiquidGlassDepth.z > 0.0 && abs(depthPx - seamAt) < 2.4 * dip;
    float shoulder = 0.0;
    float bend = 0.0;
    [branch] if (edge > 0.0 && uLiquidGlassBevel.z > 0.0) {
        // UI Lab samples along the SDF normal. A steep bend can fold the backdrop at the rim.
        shoulder = 1.0 - smoothstep(0.0, 1.0, across);
        bend = pow(saturate(shoulder), bendExponent) * (1.0 - 0.72 * pinch);
        bent -= normal * (uLiquidGlassBevel.z * bend);
    }
    float spectralPx = 0.0;
    [branch] if (uLiquidGlassBevel.w > 0.0 && depthPx < uLiquidGlassBevel.y) {
        float spectralEdge = 1.0 - smoothstep(0.0, uLiquidGlassBevel.y, depthPx);
        spectralPx = uLiquidGlassBevel.w * pow(saturate(spectralEdge), bendExponent) * (1.0 - 0.72 * pinch);
    }

    float2 uv = backdropUvFromPx(bent);
    float shortDip = 2.0 * min(uHalf.x, uHalf.y) * uUnit / dip;
    float regular = smoothstep(48.0, 110.0, shortDip);
    float sigma = dip * saturate(uShellEffects.x) * lerp(9.0, 17.0, regular) * (1.0 - 0.20 * edge * edge);
    sigma = max(sigma, uLiquidGlassLens.y * max(1.25 * dip * shoulder, 0.67 * spectralPx));
    // Only the collapsing strip can compress several backdrop pixels into one sample.
    sigma = max(sigma, min(1.6 * dip, (bend * uLiquidGlassBevel.z + spectralPx) * 0.32) * pinch);
    float variance = (sigma / LIQUIDGLASS_FROST_SIGMA) * (sigma / LIQUIDGLASS_FROST_SIGMA);
    float3 glassLin = liquidglassFilteredSampleLinear(uv, sigma);
    [branch] if (spectralPx > 0.0) {
        // Red reads farther into the bend and blue nearer, around the green sample.
        float2 fringe = normal * spectralPx;
        glassLin.r = liquidglassFilteredSampleLinear(backdropUvFromPx(bent - fringe), sigma).r;
        glassLin.b = liquidglassFilteredSampleLinear(backdropUvFromPx(bent + fringe), sigma).b;
    }
    [branch] if (bend > 0.0) {
        float3 difference = abs(glassLin - sampleRawBackdropLinear(backdropUvFromPx(px)));
        float detail = max(difference.r, max(difference.g, difference.b));
        float vividness = 0.22 * bend * smoothstep(0.025, 0.18, detail);
        glassLin = boostLinearChroma(glassLin, 1.0 + vividness);
    }
    glassLin = innerGlassLinear(glassLin, uv, innerCoverage, variance);
    glassLin = adaptiveSubglassLinear(glassLin, uv, childCoverage, variance);

    float3 nearbyLin = glassLin;
    glassLin = liquidglassFaceLinear(glassLin, backdropUvFromPx(px), local, across, nearbyLin);
    [branch] if (edge > 0.0 || shadowWall || seamWall || depthPx <= 2.2 * dip) {
        float backdropLuma = dot(linearToSrgb(glassLin), ADAPTIVE_LUMA);
        float depthDip = depthPx / dip;
        float along = smoothstep(-0.85, 0.88, u.x);
        float roughness = uLiquidGlassOptics.w;
        float gloss = lerp(11.0, 4.0, sqrt(roughness));
        float primary = pow(saturate(dot(normal, float2(-0.6, -0.8))), gloss);
        float secondary = pow(saturate(dot(normal, float2(0.6, 0.8))), gloss);
        float reflection = uLiquidGlassOptics.z;
        primary *= lerp(1.0, 0.44, along * (1.0 - regular));
        secondary *= lerp(1.0, 0.42, (1.0 - along) * (1.0 - regular));

        if (shadowWall || seamWall) {
            float wall = uLiquidGlassDepth.x * (1.0 - smoother(saturate(depthPx / uLiquidGlassDepth.y)));
            float wallFacing = saturate(dot(normal, float2(0.447214, 0.894427)));
            glassLin *= saturate(1.0 - wall * (0.12 + 0.30 * wallFacing));
            // Retain a soft contact line on light backgrounds. On dark backdrops
            // it catches a little light. Leave the lower rim to the caustic.
            float delta = (depthPx - seamAt) / (0.82 * dip);
            float seam = uLiquidGlassDepth.z * 0.15 * exp(-delta * delta);
            seam *= 1.0 - smoothstep(0.10, 0.82, normal.y);
            float lightGround = smoothstep(0.18, 0.55, backdropLuma);
            float3 darkSeam = addOpticalLight(glassLin, (0.28 * seam).xxx);
            float3 lightSeam = glassLin * pow(saturate(1.0 - seam), 2.2);
            glassLin = lerp(darkSeam, lightSeam, lightGround);
        }

        // Fine dark silhouette on bright desktops + directional chromatic rim under specular peaks.
        float outline = uLiquidGlassRim.x;
        float hairline = 1.0 - smoothstep(0.32, 1.12, depthDip);
        float hairlineDim = saturate(1.0 - 0.17 * outline * hairline * smoothstep(0.48, 0.90, backdropLuma));
        glassLin *= hairlineDim * hairlineDim;
        // Let non-lit arcs recede cleanly when directional specular reflection is active
        // so dark glass avoids a flat uniform gray wireframe outline.
        float directionalOutline = saturate(0.16 + 0.68 * primary + 0.24 * secondary);
        float outlineLight = lerp(1.0, directionalOutline, saturate(2.0 * reflection));
        float3 envRefLin = max(glassLin, nearbyLin);
        if (outline * outlineLight > 0.0 && depthDip <= 2.2) {
            float3 rimSrgb = linearToSrgb(envRefLin);
            float rimPeak = max(rimSrgb.r, max(rimSrgb.g, rimSrgb.b));
            float3 rimTint = rimPeak > 0.04
                ? lerp(float3(1.0, 1.0, 1.0), rimSrgb / rimPeak, 0.24)
                : float3(1.0, 1.0, 1.0);
            glassLin = srgbToLinear(liquidglassRimTinted(
                linearToSrgb(glassLin), depthDip, backdropLuma, outline * outlineLight, rimTint));
        }

        // Tinted transmitted bevel caustic: refracted ambient light focused onto the lower bevel,
        // pooling organically toward curved ends & the lit exit axis rather than a rigid bar.
        if (edge > 0.0 && uLiquidGlassLens.z > 0.0) {
            float bottom = saturate(dot(normal, float2(0.32, 0.947418)));
            float focus = smoothstep(0.55, 1.75, depthDip) * (1.0 - smoothstep(2.2, 4.8, depthDip));
            float curvePool = lerp(saturate(0.24 + 0.76 * pow(abs(u.x), 1.35)), 1.0, regular);
            float axisSculpt = lerp(0.48, 1.0, smoothstep(-0.75, 0.82, u.x)) * curvePool;
            float tPeak = max(envRefLin.r, max(envRefLin.g, envRefLin.b));
            float3 causticHue = tPeak > 0.02
                ? lerp(float3(1.0, 1.0, 1.0), envRefLin / tPeak, 0.62)
                : float3(1.0, 1.0, 1.0);
            glassLin = addOpticalLight(
                glassLin, causticHue * (0.40 * uLiquidGlassLens.z * bottom * bottom * focus * axisSculpt));
        }

        // Wide chromatic edge bleed & Fresnel grazing reflection:
        // Fresnel stays tightly anchored to the outer lip (keeping refracted dark text crisp
        // on white paper), while colorful external content bleeds softly deeper across the bevel.
        float grazingReflection = uLiquidGlassEdge.x;
        float grazingReach = clamp(width / dip * 0.68, 3.4, 8.2);
        [branch] if (edge > 0.0 && grazingReflection > 0.0 && depthDip < grazingReach) {
            float tilt = (3.8 + curve) * edge * edge;
            float fresnel = 0.04 + 0.96 * pow(1.0 - rsqrt(1.0 + tilt * tilt), 5.0);
            float3 envNear = sampleBlurBackdropLinear(backdropUvFromPx(px + normal * (5.0 * dip)),
                                                      lerp(0.20, 1.35, roughness));
            float3 envWide = sampleBlurBackdropLinear(backdropUvFromPx(px + normal * (14.0 * dip)),
                                                      lerp(1.15, 2.35, roughness));
            float3 environmentLin = boostLinearChroma(lerp(envNear, envWide, 0.42), max(uLiquidGlassFace.x, 1.20));
            envRefLin = max(envRefLin, environmentLin);
            float3 envSrgb = linearToSrgb(environmentLin);
            float envSrgbMax = max(envSrgb.r, max(envSrgb.g, envSrgb.b));
            float envSrgbMin = min(envSrgb.r, min(envSrgb.g, envSrgb.b));
            float envSpan = envSrgbMax - envSrgbMin;
            float envSat = envSpan / max(envSrgbMax, 1e-4);
            float envChroma = smoothstep(0.03, 0.28, envSpan) * smoothstep(0.05, 0.34, envSat);
            float lipBand = 1.0 - smoothstep(0.45, 2.35, depthDip);
            float bleedBand = 1.0 - smoothstep(0.85, grazingReach, depthDip);
            // Attenuate achromatic white-paper bleed over dark refracted ink; preserve vivid color bleed.
            float paperWashGuard = lerp(1.0, 0.45, (1.0 - envChroma) * smoothstep(0.60, 0.92, envSrgbMax));
            float mixW = grazingReflection * saturate(
                lipBand * (0.08 + 0.88 * fresnel) * paperWashGuard + bleedBand * 0.26 * envChroma);
            glassLin = lerp(glassLin, environmentLin, mixW);
            glassLin = addOpticalLight(
                glassLin, environmentLin * (0.24 * grazingReflection * fresnel * lipBand * envChroma));
        }

        if (edge > 0.0 && (reflection > 0.0 || uLiquidGlassRim.w > 0.0)) {
            float facet = 1.0 - smoothstep(0.42, lerp(0.96, 2.05, sqrt(roughness)), depthDip);
            float returnFacet = smoothstep(0.15, 0.55, depthDip) *
                               (1.0 - smoothstep(0.90, 1.65, depthDip));
            float2 delta = (position - uShellPointer.xy) / dip;
            float nearPointer = saturate(1.0 - dot(delta, delta) / (76.0 * 76.0));
            float pointer = uShellPointer.z * nearPointer * nearPointer;
            float envPeak = max(envRefLin.r, max(envRefLin.g, envRefLin.b));
            float3 envHue = envPeak > 0.02 ? (envRefLin / envPeak) : float3(1.0, 1.0, 1.0);
            // Primary front-surface specular stays crisp pearlescent white; secondary
            // internal return glint carries warm/cool transmitted glass color.
            float3 keyTint = lerp(float3(1.0, 1.0, 1.0), envHue, 0.12);
            float3 returnTint = lerp(float3(1.0, 1.0, 1.0), envHue, 0.42);
            float keyEnergy = reflection * facet * (0.035 + 1.45 * primary + 0.26 * pointer);
            float returnEnergy = (0.22 * reflection * facet + 0.58 * uLiquidGlassRim.w * returnFacet) * secondary;
            returnEnergy += counterLight * reflection * (0.29 * facet + 0.09 * returnFacet) * (1.0 - primary);
            glassLin = addOpticalLight(glassLin, keyTint * keyEnergy + returnTint * returnEnergy);
        }
    }
    return linearToSrgb(glassLin);
}

float4 shellGlassPixel(float4 position : SV_Position) : SV_Target {
    float4 mask = uFront.Load(int3(int2(position.xy), 0));
    float clipAlpha = mask.a;
    bool contour = uShellPointer.w > 0.0;
    float pathDepth = uShellPointer.w * saturate(mask.r / max(clipAlpha, 1.0 / 255.0));
    float2 pathSlope = float2(ddx(pathDepth), ddy(pathDepth));
    if (clipAlpha <= 0.0) {
        return 0.0;
    }

    float2 px = position.xy - uScreen.xy;
    float2 local = px / uUnit - uCenter;
    float dist = contour ? -pathDepth * uDevicePx : shellShape(local);
    float depthInside = -dist;
    float2 centerUv = backdropUvFromPx(px);
    if (uShellStyle.x > 1.5) {
        // Match the native DarkGlass backdrop tint for windows already using Studio.
        float3 softened = sampleBlurBackdrop(centerUv, uShellStyle.w);
        float gray = dot(softened, ADAPTIVE_LUMA);
        float3 glass = lerp(gray.xxx, softened, 0.84) * 0.87
                     + float3(37, 49, 67) * (0.13 / 255.0);
        glass = lerp(glass, float3(15, 22, 32) / 255.0, 110.0 / 255.0);
        float rim = 1.0 - smoothstep(0.0, 1.5 * uDevicePx, depthInside);
        return shellOutput(lerp(glass, 1.0, 0.18 * rim), position.xy, clipAlpha);
    }
    if (uShellStyle.x > 0.5) {
        float2 glassMask = saturate(mask.gb / max(clipAlpha, 1.0 / 255.0));
        float3 field = liquidglassRoundedField(local);
        float slopeSq = dot(pathSlope, pathSlope);
        float2 normal = contour && slopeSq > 1e-5 ? -pathSlope * rsqrt(max(slopeSq, 1e-5)) : field.yz;
        float depth = contour ? pathDepth : field.x * uUnit;
        [branch] if (uLiquidGlassEdge.y > 0.5) {
            float3 island = islandSurface(position.xy);
            depth = island.x;
            normal = island.yz;
        }
        float3 glass = liquidglass(position.xy, px, local, max(0.0, depth), normal, glassMask.x, glassMask.y);
        return shellOutput(glass, position.xy, clipAlpha);
    }

    // 中心平整区快速早退：桌面采样与原色前景合成，保留极致通透干净感。
    if (depthInside >= uBezel.x) {
        float3 glass = crystalBody(sampleShellGlass(centerUv, false));
        return shellOutput(glass, position.xy, clipAlpha);
    }

    // 边缘斜角光学区（仅占外壳外圈一圈像素）
    float bevel = uBevel;
    float e = 1.25;
    float h = shellHeight(local, bevel);
    float2 grad = float2(
        shellHeight(local + float2(e, 0.0), bevel) - h,
        shellHeight(local + float2(0.0, e), bevel) - h
    ) / e;
    if (contour) {
        float t = saturate(depthInside / max(uBezel.x, 1e-3));
        h = sqrt(t * (2.0 - t));
        grad = pathSlope * ((1.0 - t) / max(h * uBezel.x, 1e-3));
    }
    float3 normal = normalize(float3(-grad * 42.0, 1.0));
    float depth = saturate(1.0 - h);
    float2 dir = normalize(float2(
        shellShape(local + float2(e, 0.0)) - dist,
        shellShape(local + float2(0.0, e)) - dist
    ) + 1e-6);

    // 光滑斜角折射方向场
    float fd = shellField(local);
    float2 way = normalize(float2(
        shellField(local + float2(e, 0.0)) - fd,
        shellField(local + float2(0.0, e)) - fd
    ) + 1e-6);
    if (contour && dot(pathSlope, pathSlope) > 1e-5) {
        dir = -normalize(pathSlope);
        way = dir;
    }
    float x = saturate(depthInside / max(uBezel.x, 1e-4));
    // A tight outer shoulder over a broad inner lens. Both have zero curvature at the flat join.
    float innerCurve = 1.0 - x * x * x * (x * (6.0 * x - 15.0) + 10.0);
    float edge = 1.0 - x;
    float outerCurve = edge * edge * edge * edge;
    float curve = 0.28 * innerCurve + 0.72 * outerCurve;
    float pull = uBezel.y * curve;
    float2 middle = uCenter + float2(uBodyX, 0.0);
    float2 base = middle + (local - float2(uBodyX, 0.0)) / max(uBezel.z, 1e-4) - way * pull;
    float2 baseUv = backdropUvFromDesign(base);

    float3 glass = sampleShellGlass(baseUv, true);

    // 轻量色散：仅追加 2 次采样（替代原来 18 次 9-tap 重复采样）
    float depthPx = depthInside * uUnit;
    float fringeWidth = 3.5;
    float spectralShift = uShellEffects.y * (1.0 - smoothstep(0.0, fringeWidth, depthPx));
    if (spectralShift > 0.05) {
        float2 fringe = way * (spectralShift / uUnit);
        glass.r = sampleRawBackdrop(backdropUvFromDesign(base + fringe)).r;
        glass.b = sampleRawBackdrop(backdropUvFromDesign(base - fringe)).b;
    }
    glass = crystalBody(glass);

    // 顶部柔和反光
    float ny = local.y / uHalf.y;
    float nx = (local.x - uBodyX) / uHalf.x;
    float top = (1.0 - eased(-0.05, 0.75, ny)) * (1.0 - nx * 0.12) * uTopRefl * 0.6 + uTopBase;
    glass *= dim3(1.0 - float3(1.0, 1.0, 0.72) * top);

    // 边缘内暗影
    float up = saturate(-dir.y);
    float right = saturate(dir.x);
    float left = saturate(-dir.x);
    float down = saturate(dir.y);
    float innerBand = eased(bevel * -0.19, bevel * -0.024, dist);
    glass *= dim(1.0 - innerBand * (up + left * 0.6 + right * 0.3 + down * 0.15) * uInner * 2.2);
    float deepBand = eased(bevel * -0.73, bevel * -0.13, dist);
    glass *= dim(1.0 - deepBand * left * uInner * 2.0);
    float hx = (dist + bevel * 0.45) / (bevel * 0.26);
    float ring = exp(-hx * hx);
    glass *= dim(1.0 - ring * (right * 0.9 + up * 0.5 + left * 0.4 + down * 0.3) * uInner * 1.5);

    // 边缘高光 + 菲涅尔 + 2 次低分辨率环境色反光（替代原来 18 次全分辨率采样）
    float fresnel = pow(saturate(1.0 - normal.z), 6.0);
    float rimW = max(uDevicePx * 1.1, 1.0) * uRimWidth;
    float rimLine = 1.0 - eased(0.0, rimW * 1.6, abs(dist + rimW * 1.8));
    float fall = exp(-(local.y / 30.0) * (local.y / 30.0));
    float studio = right * right * fall * 0.9 + down * down * 0.2 + left * left * 0.55;
    float lightCos = dot(dir, uLightDir);
    float facing = saturate(lightCos);
    float away = saturate(-lightCos);
    float aimed = facing * facing * 0.9 + away * away * 0.55;
    float lean = uLightMix * 0.4;
    float rimDir = lerp(studio, aimed, lean);
    float front = lerp(right, facing, lean);
    float back = lerp(left, away, lean);

    float into = saturate(depthInside / max(uMirror.z, 1e-3));
    float look = uReach * (1.0 - into);
    float2 rimAt = uCenter + local - dir * dist;
    float inside = min(uHalf.x, uHalf.y);
    float ahead = look * 0.65;
    float3 seen = sampleBlurBackdrop(backdropUvFromDesign(rimAt + dir * ahead), 1.6);
    float3 under = uMirror.x + uMirror.y > 0.0 && into < 1.0
        ? sampleBlurBackdrop(backdropUvFromDesign(rimAt - dir * min(ahead, inside)), 1.6)
        : uSurface;
    float3 lies = abs(under - uSurface);
    under = lerp(uSurface, under, eased(uUnder.x, uUnder.y, max(max(lies.r, lies.g), lies.b)));

    float seenMax = max(max(seen.r, seen.g), seen.b);
    float3 bounce = lerp(1.0, seen / max(seenMax, 1e-3), eased(0.08, 0.5, seenMax) * uBounce.y);
    float3 rimCol = lerp(1.0, bounce, down * 0.6);
    rimCol = lerp(rimCol, bounce * uBounce.x, back * 0.85);
    glass += rimCol * (rimLine * rimDir * uRim + fresnel * front * uFresnel * step(0.001, uRim));

    float3 differs = (seen - under) * uSeen.w;
    float much = max(max(abs(differs.r), abs(differs.g)), abs(differs.b));
    float3 hue = differs / max(much, 1e-4);
    much = min(much, 1.0);
    float band = pow(1.0 - into, uFall) * uMirror.y * eased(0.0, rimW * 1.8, depthInside);
    float mirror = min(max(rimLine * uMirror.x, band), 1.0) * much;
    glass *= 1.0 - max(-hue, 0.0) * mirror * uMirror.w;
    glass += max(saturate(under + hue) - glass, 0.0) * mirror;

    // 底部暖色焦散
    glass += float3(1.0, 0.92, 0.86) * eased(0.72, 0.98, depth) * down * uCaustic;

    // 细微边框与 iOS 风格 1.22px 斜角高光棱
    float aa = max(fwidthExact(dist), 1e-4);
    float lineAlpha = step(1e-4, uBorderWidth) * uBorderAlpha;
    if (lineAlpha > 0.0) {
        glass = lerp(glass, uBorder, eased(-uBorderWidth - aa, -uBorderWidth + aa, dist) * lineAlpha);
    }
    if (uOutlineWidth > 0.0) {
        glass = lerp(glass, uOutline.rgb, eased(-uOutlineWidth - aa, -uOutlineWidth + aa, dist) * uOutline.a);
    }
    float diagonal = saturate(abs(dir.x + dir.y) * 0.707107);
    float facet = 1.0 - smoothstep(0.12, 1.22, depthPx);
    float seam = saturate(1.0 - abs(depthPx - 1.65) / 1.05);
    glass *= 1.0 - 0.13 * seam * seam;
    float pointer = 0.0;
    if (uShellPointer.z > 0.0 && depthPx < 3.5) {
        float2 delta = (position.xy - uShellPointer.xy) / max(uCssPx * uUnit, 1.0);
        float nearPointer = saturate(1.0 - dot(delta, delta) / (76.0 * 76.0));
        pointer = uShellPointer.z * nearPointer * nearPointer;
    }
    float shine = uBezelShine * (0.28 + 0.72 * diagonal * diagonal);
    glass = lerp(glass, 1.0, saturate(facet * (shine + 0.56 * pointer)
        + seam * 0.045 * pointer));

    // 与中心区无缝衔接
    float edgeFade = eased(uBezel.x * 0.62, uBezel.x, depthInside);
    if (edgeFade > 0.0) {
        float3 centerColor = crystalBody(sampleShellGlass(centerUv, false));
        glass = lerp(glass, centerColor, edgeFade);
    }

    return shellOutput(glass, position.xy, clipAlpha);
}
