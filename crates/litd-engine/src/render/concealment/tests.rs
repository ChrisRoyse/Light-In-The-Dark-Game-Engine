use super::*;
use crate::EngineError;
use crate::render::shader::ShaderSystemSettings;

fn library() -> ConcealmentVfxLibrary {
    build_concealment_vfx_library(ShaderSystemSettings::default()).unwrap()
}

#[test]
fn library_contains_every_state() {
    let library = library();
    assert_eq!(library.state_count(), 10);
    assert_eq!(CONCEALMENT_VFX_STATES.len(), 10);
    for state in CONCEALMENT_VFX_STATES {
        assert!(library.find(state).is_some(), "missing {}", state.id());
    }
}

#[test]
fn every_fragment_entry_exists_in_wgsl() {
    for state in CONCEALMENT_VFX_STATES {
        let entry = state.fragment_entry();
        assert!(
            CONCEALMENT_EFFECTS_WGSL.contains(entry),
            "WGSL missing fragment entry {entry}"
        );
    }
    assert!(CONCEALMENT_EFFECTS_WGSL.contains("litd_conceal_vs"));
}

#[test]
fn default_materials_validate_and_bind_four_slots() {
    let library = library();
    for plan in &library.plans {
        let material = default_material(plan.state);
        validate_material(&material).unwrap();
        assert_eq!(plan.shader_plan.bindings.len(), 4);
        assert_eq!(plan.parameters.len(), material.values.len());
        assert!(!plan.parameters.is_empty());
    }
}

#[test]
fn state_to_pass_selection_is_exhaustive_and_correct() {
    use ConcealmentPass::*;
    use ConcealmentVfxState::*;
    let cases = [
        (CamouflageBlend, ForwardMaterialOverride),
        (DuoDimensionFlatten, ForwardMaterialOverride),
        (ShadowCrouchDarken, ForwardMaterialOverride),
        (DetectedShimmer, ScreenSpaceRefraction),
        (FaerieFireOutline, StencilOutline),
        (FaerieFogBurst, VolumetricBillboard),
        (DenialVolume, VolumetricBillboard),
        (TreeformSwap, TransitionDissolve),
        (MaterializeTransition, TransitionDissolve),
        (TrackTrail, DecalTrail),
    ];
    for (state, pass) in cases {
        assert_eq!(state.pass(), pass, "wrong pass for {}", state.id());
    }
}

#[test]
fn state_ids_round_trip_through_from_id() {
    for state in CONCEALMENT_VFX_STATES {
        assert_eq!(ConcealmentVfxState::from_id(state.id()), Some(state));
    }
    assert_eq!(ConcealmentVfxState::from_id("not_a_state"), None);
}

#[test]
fn each_state_has_a_distinct_pipeline_fingerprint() {
    let library = library();
    let mut fingerprints: Vec<String> = library
        .plans
        .iter()
        .map(|plan| plan.pipeline_fingerprint())
        .collect();
    let count = fingerprints.len();
    fingerprints.sort();
    fingerprints.dedup();
    assert_eq!(fingerprints.len(), count, "pipeline fingerprints collided");
    assert_eq!(count, 10);
}

#[test]
fn all_states_share_one_wgsl_module_hash() {
    let library = library();
    let hashes: std::collections::BTreeSet<_> = library
        .plans
        .iter()
        .map(|plan| plan.shader_plan.source_hash.clone())
        .collect();
    // One WGSL file => one source hash, even though pipelines differ.
    assert_eq!(hashes.len(), 1);
}

#[test]
fn scalar_out_of_range_fails_loud() {
    let mut material = default_material(ConcealmentVfxState::CamouflageBlend);
    material.values.insert(
        "blend_strength".to_string(),
        ConcealmentParamValue::Scalar(9.0),
    );
    match validate_material(&material) {
        Err(EngineError::ConcealmentVfxInvalidConfig { state, field, .. }) => {
            assert_eq!(state, "camouflage_blend");
            assert_eq!(field, "blend_strength");
        }
        other => panic!("expected ConcealmentVfxInvalidConfig, got {other:?}"),
    }
}

#[test]
fn unknown_parameter_fails_loud() {
    let mut material = default_material(ConcealmentVfxState::DetectedShimmer);
    material
        .values
        .insert("not_real".to_string(), ConcealmentParamValue::Scalar(1.0));
    match validate_material(&material) {
        Err(EngineError::ConcealmentVfxInvalidConfig {
            state,
            field,
            reason,
        }) => {
            assert_eq!(state, "detected_shimmer");
            assert_eq!(field, "not_real");
            assert!(reason.contains("unknown"));
        }
        other => panic!("expected ConcealmentVfxInvalidConfig, got {other:?}"),
    }
}

#[test]
fn color_channel_out_of_range_fails_loud() {
    let mut material = default_material(ConcealmentVfxState::FaerieFireOutline);
    material.values.insert(
        "rim_color".to_string(),
        ConcealmentParamValue::Color([2.0, 0.0, 0.0, 1.0]),
    );
    match validate_material(&material) {
        Err(EngineError::ConcealmentVfxInvalidConfig { field, .. }) => {
            assert_eq!(field, "rim_color");
        }
        other => panic!("expected ConcealmentVfxInvalidConfig, got {other:?}"),
    }
}

#[test]
fn value_type_mismatch_fails_loud() {
    let mut material = default_material(ConcealmentVfxState::TrackTrail);
    // `age` is a scalar; feeding a color must be rejected.
    material.values.insert(
        "age".to_string(),
        ConcealmentParamValue::Color([0.0, 0.0, 0.0, 1.0]),
    );
    match validate_material(&material) {
        Err(EngineError::ConcealmentVfxInvalidConfig { field, reason, .. }) => {
            assert_eq!(field, "age");
            assert!(reason.contains("type mismatch"));
        }
        other => panic!("expected ConcealmentVfxInvalidConfig, got {other:?}"),
    }
}

#[test]
fn whole_layer_fits_min_spec_budget_and_is_alloc_free() {
    let library = library();
    assert!(library.all_alloc_free(), "an effect allocates per frame");
    assert!(
        library.within_min_spec_budget(),
        "total {}us exceeds budget {}us",
        library.total_est_cost_us(),
        CONCEALMENT_VFX_FRAME_BUDGET_US
    );
    // Every per-effect estimate must be a positive, bounded microsecond figure.
    for plan in &library.plans {
        assert!(plan.cost.est_min_spec_cost_us > 0.0);
        assert_eq!(plan.cost.per_frame_heap_allocations, 0);
        assert!(plan.cost.overdraw_factor >= 1.0);
    }
}

#[test]
fn refraction_and_volumetric_carry_feature_variant_axes() {
    let library = library();
    let shimmer = library.find(ConcealmentVfxState::DetectedShimmer).unwrap();
    assert!(
        shimmer
            .variant_axes
            .iter()
            .any(|axis| axis.name == "CHROMA")
    );
    let fog = library.find(ConcealmentVfxState::FaerieFogBurst).unwrap();
    assert!(fog.variant_axes.iter().any(|axis| axis.name == "SOFT_EDGE"));
    // Every state has the min-spec QUALITY scale axis.
    for plan in &library.plans {
        assert!(plan.variant_axes.iter().any(|axis| axis.name == "QUALITY"));
    }
}

#[test]
fn gallery_readback_reports_one_pipeline_per_state() {
    let readback = build_concealment_gallery_readback(ShaderSystemSettings::default()).unwrap();
    assert_eq!(readback.state_count, 10);
    assert_eq!(readback.entries.len(), 10);
    assert_eq!(readback.distinct_pipeline_count, 10);
    // One shared bind-group layout for the whole library.
    assert_eq!(readback.distinct_bind_group_layouts, 1);
    assert!(readback.within_min_spec_budget);
    assert!(readback.all_alloc_free);
    assert!(readback.wgsl_source_bytes > 0);
    // Faerie fire adds a stencil re-draw; base states are a single draw.
    let fire = readback
        .entry(ConcealmentVfxState::FaerieFireOutline)
        .unwrap();
    assert_eq!(fire.draw_calls, 2);
    let camo = readback
        .entry(ConcealmentVfxState::CamouflageBlend)
        .unwrap();
    assert_eq!(camo.draw_calls, 1);
    // Shimmer needs a shared grab-pass copy.
    let shimmer = readback
        .entry(ConcealmentVfxState::DetectedShimmer)
        .unwrap();
    assert_eq!(shimmer.full_screen_passes, 1);
    // Every entry validated its default material.
    assert!(
        readback
            .entries
            .iter()
            .all(|entry| entry.default_material_valid)
    );
}
