use super::*;

#[test]
fn library_contains_all_curated_presets() {
    let library = build_stylized_shader_library(ShaderSystemSettings::default()).unwrap();
    assert_eq!(library.preset_count(), 6);
    assert!(library.find(StylizedPresetKind::Water).is_some());
    assert!(library.find(StylizedPresetKind::Fire).is_some());
    assert!(library.find(StylizedPresetKind::Glow).is_some());
    assert!(library.find(StylizedPresetKind::Toon).is_some());
    assert!(library.find(StylizedPresetKind::Dissolve).is_some());
    assert!(library.find(StylizedPresetKind::ForceField).is_some());
}

#[test]
fn default_materials_validate_for_every_preset() {
    let library = build_stylized_shader_library(ShaderSystemSettings::default()).unwrap();
    for plan in &library.presets {
        let material = default_material(&plan.preset);
        validate_material(&plan.preset, &material).unwrap();
        assert_eq!(plan.shader_plan.bindings.len(), 4);
    }
}

#[test]
fn scalar_out_of_range_fails_loud() {
    let library = build_stylized_shader_library(ShaderSystemSettings::default()).unwrap();
    let water = &library.find(StylizedPresetKind::Water).unwrap().preset;
    let mut material = default_material(water);
    material
        .values
        .insert("wave_strength".to_string(), StylizedValue::Scalar(9.0));

    match validate_material(water, &material) {
        Err(EngineError::StylizedShaderInvalidConfig { preset, field, .. }) => {
            assert_eq!(preset, "water");
            assert_eq!(field, "wave_strength");
        }
        other => panic!("expected StylizedShaderInvalidConfig, got {other:?}"),
    }
}

#[test]
fn wgsl_contains_all_effect_entry_points() {
    assert!(STYLIZED_EFFECTS_WGSL.contains("litd_stylized_water_fs"));
    assert!(STYLIZED_EFFECTS_WGSL.contains("litd_stylized_fire_fs"));
    assert!(STYLIZED_EFFECTS_WGSL.contains("litd_stylized_glow_fs"));
    assert!(STYLIZED_EFFECTS_WGSL.contains("litd_stylized_toon_fs"));
    assert!(STYLIZED_EFFECTS_WGSL.contains("litd_stylized_dissolve_fs"));
    assert!(STYLIZED_EFFECTS_WGSL.contains("litd_stylized_force_field_fs"));
}
