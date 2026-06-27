struct PostSettings {
    exposure_ev: f32,
    bloom_threshold: f32,
    bloom_knee: f32,
    bloom_intensity: f32,
    lut_strength: f32,
    saturation: f32,
    contrast: f32,
    output_gamma: f32,
};

fn litd_tonemap_aces(color: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp(
        (color * (vec3<f32>(a) * color + vec3<f32>(b))) /
            (color * (vec3<f32>(c) * color + vec3<f32>(d)) + vec3<f32>(e)),
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
}

fn litd_tonemap_reinhard(color: vec3<f32>) -> vec3<f32> {
    return color / (vec3<f32>(1.0) + color);
}

fn litd_bloom_prefilter(color: vec3<f32>, threshold: f32, knee: f32) -> vec3<f32> {
    let brightness = max(max(color.r, color.g), color.b);
    let safe_knee = max(knee, 0.0001);
    let soft = pow(clamp(brightness - threshold + safe_knee, 0.0, safe_knee * 2.0), 2.0) / (4.0 * safe_knee);
    let contribution = max(max(brightness - threshold, soft), 0.0) / max(brightness, 0.0001);
    return color * contribution;
}

fn litd_apply_lut_grade(color: vec3<f32>, lift: vec3<f32>, gamma: vec3<f32>, gain: vec3<f32>, settings: PostSettings) -> vec3<f32> {
    let lifted = max(color + lift, vec3<f32>(0.0));
    let corrected = pow(lifted, vec3<f32>(1.0) / gamma) * gain;
    let luma = dot(corrected, vec3<f32>(0.2126, 0.7152, 0.0722));
    let saturated = mix(vec3<f32>(luma), corrected, settings.saturation);
    let contrasted = (saturated - vec3<f32>(0.5)) * settings.contrast + vec3<f32>(0.5);
    return clamp(mix(color, contrasted, settings.lut_strength), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn litd_gamma_encode(color: vec3<f32>, gamma: f32) -> vec3<f32> {
    return pow(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / gamma));
}
