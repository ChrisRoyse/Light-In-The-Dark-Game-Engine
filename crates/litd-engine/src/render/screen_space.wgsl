struct TaaSettings {
    feedback: f32,
    motion_rejection: f32,
    _pad0: vec2<f32>,
};

fn litd_fxaa_luma(color: vec3<f32>) -> f32 {
    return dot(color, vec3<f32>(0.299, 0.587, 0.114));
}

fn litd_motion_vector_uv(current_ndc: vec2<f32>, previous_ndc: vec2<f32>) -> vec2<f32> {
    return (current_ndc - previous_ndc) * 0.5;
}

fn litd_taa_resolve(current_color: vec3<f32>, history_color: vec3<f32>, motion_vector: vec2<f32>, settings: TaaSettings) -> vec3<f32> {
    let rejection = clamp(length(motion_vector) * settings.motion_rejection, 0.0, 1.0);
    let history_weight = settings.feedback * (1.0 - rejection);
    return clamp(mix(current_color, history_color, history_weight), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn litd_ssao_occlusion(sample_depth: f32, neighbor_depth: f32, radius: f32, bias: f32) -> f32 {
    let delta = sample_depth - neighbor_depth;
    if (delta <= bias) {
        return 0.0;
    }
    return clamp(delta / radius, 0.0, 1.0);
}

fn litd_stylized_ssr_fade(step_index: u32, max_steps: u32, intensity: f32) -> f32 {
    let t = f32(step_index) / max(f32(max_steps), 1.0);
    return intensity * (1.0 - smoothstep(0.65, 1.0, t));
}
