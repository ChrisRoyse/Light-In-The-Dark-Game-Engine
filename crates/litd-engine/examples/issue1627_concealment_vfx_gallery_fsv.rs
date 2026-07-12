//! FSV: concealment VFX gallery (issue #1627, stealth epic #1597).
//!
//! Builds a gallery scene with one entity per concealment visual state, then
//! writes a structured source-of-truth report of pipeline / bind-group creation
//! and per-state draw evidence (counts, shader-module + pipeline fingerprints)
//! plus three edge-case validation probes with before/after state. The file is
//! read back independently to prove the result (#800).
//!
//! Run: cargo run -p litd-engine --features fsv \
//!        --example issue1627_concealment_vfx_gallery_fsv
//!
//! Pixel-level gallery screenshots (one per state) are a separate main-session
//! GPU FSV; this headless example proves the pipeline-selection + cost + shader
//! vocabulary is real and readable.

use std::{env, fmt::Write as _, fs, path::PathBuf};

use litd_engine::{
    EngineError,
    render::{
        concealment::{
            ConcealmentParamValue, ConcealmentVfxState, build_concealment_gallery_readback,
            default_material, validate_material,
        },
        shader::ShaderSystemSettings,
    },
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let path = env::var("LITD_CONCEALMENT_VFX_FSV_STATS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("tmp/issue1627-concealment-vfx-gallery-fsv.txt"));

    let readback = build_concealment_gallery_readback(ShaderSystemSettings::default())?;

    // Three edge cases: bad drive values must fail loud with the structured code.
    let scalar_code = probe_scalar_out_of_range();
    let unknown_code = probe_unknown_parameter();
    let mismatch_code = probe_type_mismatch();

    let mut report = String::new();
    writeln!(report, "state_count={}", readback.state_count)?;
    writeln!(report, "state_ids={}", readback.state_ids)?;
    writeln!(report, "distinct_pipeline_count={}", readback.distinct_pipeline_count)?;
    writeln!(
        report,
        "distinct_bind_group_layouts={}",
        readback.distinct_bind_group_layouts
    )?;
    writeln!(report, "total_draw_calls={}", readback.total_draw_calls)?;
    writeln!(report, "total_full_screen_passes={}", readback.total_full_screen_passes)?;
    writeln!(report, "total_variant_count={}", readback.total_variant_count)?;
    writeln!(report, "total_est_cost_us={:.1}", readback.total_est_cost_us)?;
    writeln!(report, "frame_budget_us={:.1}", readback.frame_budget_us)?;
    writeln!(report, "within_min_spec_budget={}", readback.within_min_spec_budget)?;
    writeln!(report, "all_alloc_free={}", readback.all_alloc_free)?;
    writeln!(report, "wgsl_source_bytes={}", readback.wgsl_source_bytes)?;
    writeln!(report, "wgsl_source_hash={}", readback.wgsl_source_hash)?;
    for entry in &readback.entries {
        writeln!(
            report,
            "state[{}] display='{}' entry={} pass={} shader_id={} \
             pipeline_fp={} bindings={} variants={} params={} \
             draw_calls={} full_screen_passes={} tex_samples={} \
             overdraw={:.2} allocs={} est_cost_us={:.1} default_material_valid={}",
            entry.state_id,
            entry.display_name,
            entry.fragment_entry,
            entry.pass_id,
            entry.shader_id,
            entry.pipeline_fingerprint,
            entry.binding_count,
            entry.variant_count,
            entry.parameter_count,
            entry.draw_calls,
            entry.full_screen_passes,
            entry.texture_samples_per_fragment,
            entry.overdraw_factor,
            entry.per_frame_heap_allocations,
            entry.est_min_spec_cost_us,
            entry.default_material_valid,
        )?;
    }
    writeln!(report, "edge_scalar_out_of_range_code={scalar_code}")?;
    writeln!(report, "edge_unknown_parameter_code={unknown_code}")?;
    writeln!(report, "edge_type_mismatch_code={mismatch_code}")?;

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, &report)?;

    // Independent readback of the source of truth we just wrote.
    let disk = fs::read_to_string(&path)?;
    assert!(disk.contains("state_count=10"), "gallery must render 10 states");
    assert!(disk.contains("distinct_pipeline_count=10"), "one pipeline per state");
    assert!(disk.contains("within_min_spec_budget=true"), "must fit min-spec budget");
    assert!(
        disk.contains("edge_scalar_out_of_range_code=LITD-RENDER-CONCEALMENT-VFX-INVALID-CONFIG"),
        "edge cases must fail with the structured code"
    );
    println!("wrote concealment VFX gallery FSV stats to {}", path.display());
    println!("{report}");
    Ok(())
}

/// Edge case 1: a scalar pushed outside its range. before: default in-range;
/// after: rejected with the structured code.
fn probe_scalar_out_of_range() -> &'static str {
    let mut material = default_material(ConcealmentVfxState::CamouflageBlend);
    println!(
        "edge1 before: blend_strength={:?} (valid={})",
        material.values.get("blend_strength"),
        validate_material(&material).is_ok()
    );
    material
        .values
        .insert("blend_strength".to_string(), ConcealmentParamValue::Scalar(9.0));
    let code = expect_invalid(validate_material(&material));
    println!("edge1 after: blend_strength=Scalar(9.0) -> {code}");
    code
}

/// Edge case 2: an unknown parameter key.
fn probe_unknown_parameter() -> &'static str {
    let mut material = default_material(ConcealmentVfxState::DetectedShimmer);
    println!("edge2 before: keys={:?}", material.values.keys().collect::<Vec<_>>());
    material
        .values
        .insert("ghost_param".to_string(), ConcealmentParamValue::Scalar(1.0));
    let code = expect_invalid(validate_material(&material));
    println!("edge2 after: inserted ghost_param -> {code}");
    code
}

/// Edge case 3: a value whose type does not match the parameter kind.
fn probe_type_mismatch() -> &'static str {
    let mut material = default_material(ConcealmentVfxState::TrackTrail);
    println!(
        "edge3 before: age={:?} (valid={})",
        material.values.get("age"),
        validate_material(&material).is_ok()
    );
    material
        .values
        .insert("age".to_string(), ConcealmentParamValue::Color([0.0, 0.0, 0.0, 1.0]));
    let code = expect_invalid(validate_material(&material));
    println!("edge3 after: age=Color([..]) -> {code}");
    code
}

fn expect_invalid(result: Result<(), EngineError>) -> &'static str {
    match result {
        Err(err @ EngineError::ConcealmentVfxInvalidConfig { .. }) => err.code(),
        other => panic!("expected ConcealmentVfxInvalidConfig, got {other:?}"),
    }
}
