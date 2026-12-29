// TSL control optics derived from bilalgursen/liquid-glass.
// Copyright (c) 2026 Bilal Abdullah Gürşen. MIT. See THIRD_PARTY_NOTICES.md.

float4 compositePixel(float4 pos : SV_Position) : SV_Target {
    float4 ink = uBack.Load(int3(pos.xy, 0));
    return uTsl.w > 0.0 ? ink * uTsl.w : ink;
}

float4 backgroundPixel(float4 pos : SV_Position) : SV_Target {
    float2 uv = pos.xy / uScreen.zw;
    float time = uTsl.x;
    int mode = int(uTsl.y);
    float2 dip = pos.xy / uTsl.z;
    if (mode == 3) return float4(1, 1, 1, 1);

    if (mode == 1) {
        // Registration fixture: wet color bars, a fine grid and a high-frequency radial chart.
        float2 grid = abs(frac(dip / 22.0 + 0.5) - 0.5) * 22.0;
        float thin = 1.0 - eased(0.0, 0.85, min(grid.x, grid.y));
        float2 major = abs(frac(dip / 110.0 + 0.5) - 0.5) * 110.0;
        float thick = 1.0 - eased(0.0, 1.4, min(major.x, major.y));
        float3 c = lerp(float3(0.88, 0.93, 0.97), float3(0.14, 0.26, 0.40), thin * 0.64 + thick * 0.20);
        float bar = frac((dip.x + floor(dip.y / 54.0) * 23.0) / 178.0);
        float3 chart = 0.57 + 0.38 * cos(6.283 * (floor(bar * 7.0) / 7.0 + float3(0.11, 0.46, 0.80)));
        float strips = step(0.70, frac(dip.y / 54.0)) * 0.75;
        float2 delta = (uv - float2(0.42, 0.53)) * float2(uScreen.z/uScreen.w, 1.0);
        float r = length(delta);
        float spoke = 0.50 + 0.49 * sin(atan2(delta.y, delta.x) * 72.0);
        float ring = 0.50 + 0.49 * sin(r * 520.0);
        float disc = 1.0 - eased(0.17, 0.175, r);
        return float4(lerp(lerp(c, chart, strips), lerp(float3(0.10, 0.16, 0.31), float3(0.95, 0.97, 1.0), spoke * ring), disc), 1);
    }
    if (mode == 2) {
        float2 p = uv - float2(0.24, 0.24);
        float lightValue = exp(-dot(p, p) * 4.6);
        float2 q = uv - float2(0.78, 0.28);
        float aura = exp(-dot(q, q) * 14.0);
        float hill = 0.6 + 0.08 * cos(uv.x * 15.0) - 0.12 * sin(uv.x * 5.0);
        float front = 0.8 + 0.04 * cos(uv.x * 14.0) - 0.065 * sin(uv.x * 8.0);
        float stars = step(.997, frac(sin(dot(floor(dip / 3.0), float2(12.9898, 78.233))) * 43758.5453));
        float3 c = float3(.041, .057, .111) + lightValue * float3(.025,.11,.19) + aura * float3(.13,.055,.085);
        c += stars * (1.0 - step(hill, uv.y)) * 0.24;
        c = lerp(c, float3(.084, .12, .20), eased(hill, hill+0.012, uv.y));
        c = lerp(c, float3(.047, .069, .126), eased(front, front+0.009, uv.y));
        return float4(c, 1);
    }

    float2 a = uv - float2(0.32 + sin(time * 0.46) * 0.16, 0.32 + cos(time * 0.37) * 0.14);
    float2 b = uv - float2(0.72 + cos(time * 0.42) * 0.14, 0.67 + sin(time * 0.51) * 0.12);
    float wave = sin(uv.x * 14.0 + uv.y * 8.0 + time * 0.8) * 0.5 + 0.5;
    float3 base = lerp(float3(.67,.80,.98), float3(.89,.96,1.0), uv.y);
    base = lerp(base, float3(.34,.74,.85), exp(-dot(a,a) * 8.0) * .68);
    base = lerp(base, float3(.83,.64,.94), exp(-dot(b,b) * 7.0) * .80);
    float2 grid = abs(frac(dip / 32.0 + 0.5) - 0.5) * 32.0;
    float lineValue = (1.0 - eased(0.0, 1.0, min(grid.x,grid.y))) * 0.24;
    return float4(lerp(base + wave * .025, float3(.99,1,1), lineValue), 1);
}

float4 controlPixel(float4 position : SV_Position) : SV_Target {
    float2 px = position.xy - uScreen.xy;
    float2 p = px / uUnit;
    float2 local = (p - uCenter) / uTslStretch;
    float dist = roundRect(local, uHalf, uRadius);
    if (uProfile.z > 0.5) {
        float aa = max(fwidthExact(dist), 1e-4);
        float coverage = eased(aa, -aa, dist);
        float smoked = 1.0 - step(1.5, uProfile.z);
        float3 fill = lerp(float3(.05,.055,.06), float3(.17,.19,.21), smoked);
        float3 center = uBack.Load(int3(position.xy, 0)).rgb;
        return float4(lerp(center, fill + smoked * .18 * center, coverage), 1.);
    }

    float4 base = uBack.Load(int3(position.xy, 0));
    if (base.a <= 0.001) return float4(0, 0, 0, 0);
    float ny = local.y / uHalf.y;
    float nx = local.x / uHalf.x;
    float vFade = eased(-0.1, 0.9, ny) * 0.92 + 0.08;
    float outside = eased(-4, 14, dist);
    float nearD = roundRect(local - float2(0, uShadowOffset), uHalf, uRadius);
    float farD = roundRect(local - float2(0, 1.6 * uShadowOffset), uHalf, uRadius);
    float nearShadow = 1.0 - eased(-6, uShadowSoft, nearD);
    float farShadow = 1.0 - eased(-10, 1.5 * uShadowSoft, farD);
    float border = min(min(px.x, px.y), min(uSize.x - px.x, uSize.y - px.y));
    float shadow = clamp((nearShadow + farShadow) * uShadow * vFade * outside, 0.0, 0.85)
        * eased(0.0, 14.0, border) * uTsl.x;
    float keep = dim(1.0 - shadow);
    float4 background = float4(base.rgb * keep, base.a + (1.0 - base.a) * (1.0 - keep));
    float aa = max(fwidthExact(dist), 1e-4);
    float mask = eased(aa, -aa, dist) * uTsl.x;
    if (mask <= 0.0) return uProfile.y > 0.5 ? 0.0 : background;

    const float eps = 1.25;
    float dx = roundRect(local + float2(eps, 0), uHalf, uRadius);
    float dy = roundRect(local + float2(0, eps), uHalf, uRadius);
    float3 dep = pow(saturate(-float3(dist, dx, dy) / uBevel), 1.0 / 1.4);
    float3 heightValues = sqrt(1.0 - (1.0 - dep) * (1.0 - dep));
    float h = heightValues.x;
    float2 grad = (heightValues.yz - h) / eps;
    float3 normal = normalize(float3(-42.0 * grad, 1));
    float depth = saturate(1.0 - h);
    float edge = eased(uBevel * 0.35, 0, -dist);
    float2 dir = normalize(float2(dx - dist, dy - dist) + 1e-12);
    float2 origin = uCenter + uTslShift + local / (1.0 + uMag * h);
    float2 offset = -dir * uRefract * pow(edge, 1.6);
    float lod = max(lerp(uBlurCenter, uBlurEdge, pow(edge, 1.3)) + uBlurShift, 0.0);
    if (uProfile.y > 0.5) {
        float4 nearbySample = uBack.SampleLevel(linearMipClamp, position.xy / uScreen.zw, 5.0);
        float3 baseGlass = frosted(origin + offset, uFrostBlur);
        float3 nearby = nearbySample.a > 1e-4 ? saturate(nearbySample.rgb / nearbySample.a) : baseGlass;
        float3 adaptive = adaptiveVeil(baseGlass, nearby, uFrost);
        float rimWidth = 1.0 - smoothstep(0.0, 1.15 * uDevicePx, -dist);
        float key = saturate(dot(dir, float2(-0.707107, -0.707107)));
        adaptive = lerp(adaptive, 1.0, rimWidth * (0.12 + 0.53 * key * key));
        float depthDip = -dist / max(uCssPx, 1e-4);
        adaptive = liquidglassRim(adaptive, depthDip, dot(baseGlass, ADAPTIVE_LUMA), uLiquidGlassRim.x);
        float coverage = mask * base.a;
        return float4(saturate(adaptive) * coverage, coverage);
    }
    float3 glass = bent(origin, offset, uDisp * 0.35, lod);

    float top = eased(0.75,-0.05,ny) * (1.0 - 0.12 * nx) * uTopRefl * 0.6 + 0.02;
    glass *= dim(1.0 - float3(1,1,.72) * top);
    glass = lerp(glass, lerp(uTslFrostCenter, uTslFrostEdge, pow(depth, 1.6)), uFrost);

    float up = saturate(-dir.y), right = saturate(dir.x), left = saturate(-dir.x), down = saturate(dir.y);
    float innerBand = eased(uBevel * -0.19, uBevel * -0.024, dist);
    glass *= dim(1.0 - innerBand * (up + left*.6 + right*.3 + down*.15) * uInner * 2.2);
    float deepBand = eased(uBevel * -0.73, uBevel * -0.13, dist);
    glass *= dim(1.0 - deepBand * left * uInner * 2.0);
    float ringX = (dist + uBevel * 0.45) / (uBevel * 0.26);
    glass *= dim(1.0 - exp(-ringX*ringX) * (right*.9 + up*.5 + left*.4 + down*.3) * uInner * 1.5);

    float fresnel = pow(saturate(1.0 - normal.z), 6.0);
    float rimW = max(uDevicePx * 1.1, 1.0);
    float rim = eased(rimW * 1.6, 0.0, abs(dist + rimW * 1.8));
    float studio = right*right*exp(-local.y*local.y/900.0)*.9 + down*down*.2 + left*left*.55;
    float cosine = dot(dir, uLightDir);
    float lit = saturate(cosine), away = saturate(-cosine);
    float lean = uLightMix * 0.4;
    float rimDir = lerp(studio, lit*lit*.9 + away*away*.55, lean);
    float front = lerp(right, lit, lean), back = lerp(left, away, lean);
    float3 warmCool = lerp(float3(.82,.9,1.08), float3(1.2,.95,.78), eased(.1,-.5,nx));
    float3 rimColor = lerp(lerp(1.0, warmCool, down*.6), float3(.12,.6,1.2), back*.85);
    glass += rimColor * (rim * rimDir * uRim + fresnel * front * .02);
    glass += float3(1,.92,.86) * eased(.72,.98,depth) * down * uCaustic;
    float white = max(1.0 - length(p - uCenter - uLight.xy) / max(uLight.z, 1e-3), 0.0);
    glass = lerp(glass, 1.0, uLight.w * white);

    float4 color = lerp(background, float4(saturate(glass),1), mask);
    float4 fg = uFront.Load(int3(position.xy,0)) * (1.0 - mask * (1.0 - uFrost) * uTsl.y);
    return fg + color * (1.0 - fg.a);
}

// 保留 Studio 的共用轮廓和原始覆盖率，仅调整预乘透明度以透出桌面背景。
float4 cialloGlassPixel(float4 position : SV_Position) : SV_Target {
    float4 base = uBack.Load(int3(position.xy, 0));
    float shell = eased(0.0, 0.12, base.a);
    if (shell <= 0.001) return float4(0, 0, 0, 0);
    float transmission = clamp(base.a + 0.22, 0.60, 1.0);
    return glassPixel(position) * (shell * transmission);
}
