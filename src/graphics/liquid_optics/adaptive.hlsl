// Adaptive Glass veil from Ciallo-Liquid-Glass-Lab, with linear-light chromatic scattering
// and strictly neutral endpoints on grayscale backdrops.
static const float3 ADAPTIVE_LUMA = float3(0.2126, 0.7152, 0.0722);

float3 srgbToLinear(float3 c) {
    c = saturate(c);
    float3 lo = c / 12.92;
    float3 hi = pow((c + 0.055) / 1.055, 2.4);
    return lerp(lo, hi, step(0.04045, c));
}

float3 linearToSrgb(float3 c) {
    c = saturate(c);
    float3 lo = c * 12.92;
    float3 hi = 1.055 * pow(max(c, 0.0), 1.0 / 2.4) - 0.055;
    return lerp(lo, hi, step(0.0031308, c));
}

// Smooth optical light addition in linear light: exact identity at 0, preserves
// saturated midtones, and rolls bright highlights pearlescently without hard clipping.
float3 addOpticalLight(float3 baseLin, float3 lightLin) {
    float3 energy = 1.0 - exp(-max(lightLin, 0.0));
    return baseLin + energy * (1.0 - baseLin);
}

float3 adaptiveVeilLinear(float3 glassLin, float3 nearbyLin, float frost) {
    float3 nearbySrgb = linearToSrgb(nearbyLin);
    float lum = dot(nearbySrgb, ADAPTIVE_LUMA);
    float dark = min(0.015, dot(glassLin, ADAPTIVE_LUMA));
    float filmLin = lerp(dark, 0.96, smoothstep(0.22, 0.72, lum));
    // Carry a gentle fraction of the ambient hue so colorful backdrops stay luminous
    // instead of chalky gray, while neutral gray backdrops stay strictly neutral.
    float nearbyPeak = max(nearbyLin.r, max(nearbyLin.g, nearbyLin.b));
    float3 hueNorm = nearbyPeak > 1e-4 ? (nearbyLin / nearbyPeak) : float3(1.0, 1.0, 1.0);
    float3 tint = lerp(float3(1.0, 1.0, 1.0), hueNorm, 0.28);
    tint /= max(dot(tint, ADAPTIVE_LUMA), 1e-4);
    float3 filmColor = saturate(tint * filmLin);
    return lerp(glassLin, filmColor, 0.16 * saturate(frost / 0.065));
}

float3 adaptiveVeil(float3 glass, float3 nearby, float frost) {
    return linearToSrgb(adaptiveVeilLinear(srgbToLinear(glass), srgbToLinear(nearby), frost));
}

float3 liquidglassRimTinted(float3 glass, float depthDip, float backdropLuma, float amount, float3 rimTint) {
    if (amount <= 0.0 || depthDip > 2.2) return glass;
    float bright = smoothstep(0.27, 0.76, backdropLuma);
    float outer = 1.0 - smoothstep(0.35, 1.23, depthDip);
    return lerp(glass, rimTint, amount * outer * lerp(0.56, 0.04, bright));
}

float3 liquidglassRim(float3 glass, float depthDip, float backdropLuma, float amount) {
    return liquidglassRimTinted(glass, depthDip, backdropLuma, amount, float3(1.0, 1.0, 1.0));
}
