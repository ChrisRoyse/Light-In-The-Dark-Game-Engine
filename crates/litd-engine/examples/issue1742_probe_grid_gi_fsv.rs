//! FSV harness for issue #1742: baked probe-grid GI (DDGI-style irradiance + visibility
//! volumes), day/night baked states, half-res evaluation, and the stealth light-level
//! query.
//!
//! Reality proof: bake an analytic sealed room (bright ceiling panel over the right half,
//! a full-height wall splitting the room, a dark floor), read back probe texels and the
//! query API, and assert:
//!
//! - the probe beside the panel reads strictly brighter than the probe behind the wall,
//! - the light-level query is strictly higher beside the panel than behind the occluder
//!   (Chebyshev visibility term working -- no light leak through the wall),
//! - swapping the day baked state for the night baked state lowers the readback,
//! - half-resolution evaluation + upsample matches the full-resolution field,
//! - empty-scene, single-probe, and out-of-bounds edge cases behave correctly.
//!
//! Every verdict gates the process (assert/Err -> non-zero exit); the report is written,
//! read back from disk, and its expected lines are re-asserted.

use std::{env, fs, path::PathBuf};

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    math::{Aabb, Vec3},
    render::probe_gi::{
        BakeScene, BakedGiStateSet, EmissiveBox, GiTimeOfDay, LightLevelBand, OccluderBox,
        ProbeGiError, ProbeGridConfig, bake_probe_volume, evaluate_light_field_slice,
        light_level_at, upsample_slice_2x,
    },
};

fn aabb(min: [f32; 3], max: [f32; 3]) -> Result<Aabb, Box<dyn std::error::Error>> {
    Ok(Aabb::new(Vec3::from_array(min), Vec3::from_array(max))?)
}

fn room_scene(emission: Vec3) -> Result<BakeScene, Box<dyn std::error::Error>> {
    Ok(BakeScene::sealed_room(
        vec![EmissiveBox::new(
            aabb([0.5, 3.6, -2.0], [3.5, 3.9, 2.0])?,
            emission,
        )],
        vec![
            OccluderBox::new(aabb([-0.15, 0.0, -4.0], [0.15, 3.5, 4.0])?),
            OccluderBox::new(aabb([-4.0, -0.2, -4.0], [4.0, 0.0, 4.0])?),
        ],
        30.0,
    ))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let path = match env::var("LITD_PROBE_GI_FSV_STATS") {
        Ok(path) => PathBuf::from(path),
        Err(_) => begin_issue_run("issue1742_probe_grid_gi")?
            .run_dir()
            .join("probe-gi-fsv-stats.txt"),
    };

    // x in -4..4, y in 0..4, z in -4..4; 5x3x5 = 75 probes, 512 bake rays each.
    let config = ProbeGridConfig::new([5, 3, 5], Vec3::new(-4.0, 0.0, -4.0), Vec3::splat(2.0), 512);

    // Bake day and night baked states of the same room.
    let day = bake_probe_volume(&config, &room_scene(Vec3::splat(5.0))?)?;
    let night = bake_probe_volume(&config, &room_scene(Vec3::new(0.15, 0.18, 0.35))?)?;
    day.validate()?;
    night.validate()?;
    let states = BakedGiStateSet::new(day.clone(), night.clone())?;

    // --- Probe-texture readback (source of truth: the baked octahedral texels) ---
    let lit_idx = config.probe_index(3, 1, 2); // world (2, 2, 0): beside/under panel
    let occ_idx = config.probe_index(1, 1, 2); // world (-2, 2, 0): behind the wall
    let probe_lit = day.probe_light_level(lit_idx);
    let probe_occ = day.probe_light_level(occ_idx);

    // --- Stealth light-level query at sampled positions ---
    let beside = Vec3::new(2.0, 1.0, 0.0);
    let behind = Vec3::new(-2.0, 1.0, 0.0);
    // Read the same position through the day/night state swap to prove the swap changes it.
    let day_beside = states.light_level_in(GiTimeOfDay::Day, beside)?;
    let day_behind = states.light_level_in(GiTimeOfDay::Day, behind)?;
    let night_beside = states.light_level_in(GiTimeOfDay::Night, beside)?;
    let blend_beside = states.light_level_blend(beside, 0.5)?;

    // --- Half-resolution evaluation vs full resolution ---
    // Faithful in the smooth lit interior; hard occluder edges need temporal/edge-aware
    // upsampling in production, so the slice stays inside the lit right half.
    let corner = Vec3::new(1.0, 1.5, -1.0);
    let full = evaluate_light_field_slice(&day, corner, Vec3::X, Vec3::Z, 2.0, 2.0, 17, 17)?;
    let half = evaluate_light_field_slice(&day, corner, Vec3::X, Vec3::Z, 2.0, 2.0, 9, 9)?;
    let upsampled = upsample_slice_2x(&half, 17, 17);
    let peak = full.values.iter().cloned().fold(0.0_f32, f32::max);
    let half_res_max_diff = full
        .values
        .iter()
        .zip(&upsampled.values)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);

    // --- Edge cases ---
    let empty = bake_probe_volume(&config, &BakeScene::sealed_room(vec![], vec![], 30.0))?;
    let empty_level = light_level_at(&empty, Vec3::new(0.0, 2.0, 0.0))?;
    let single_cfg = ProbeGridConfig::new([1, 1, 1], Vec3::ZERO, Vec3::splat(2.0), 128);
    let single_scene = BakeScene::new(
        vec![EmissiveBox::new(
            aabb([-1.0, 2.0, -1.0], [1.0, 3.0, 1.0])?,
            Vec3::splat(4.0),
        )],
        vec![],
        Vec3::ZERO,
        30.0,
    );
    let single = bake_probe_volume(&single_cfg, &single_scene)?;
    let single_level = light_level_at(&single, Vec3::ZERO)?;
    let oob_code = match light_level_at(&day, Vec3::splat(100.0)) {
        Err(err @ ProbeGiError::QueryOutOfBounds { .. }) => err.code().to_string(),
        other => panic!("expected QueryOutOfBounds, got {other:?}"),
    };
    let bad_cfg_code = match ProbeGridConfig::new([0, 3, 3], Vec3::ZERO, Vec3::ONE, 64).validate() {
        Err(err @ ProbeGiError::InvalidConfig { .. }) => err.code().to_string(),
        other => panic!("expected InvalidConfig, got {other:?}"),
    };

    // --- Verdicts (each gates the process) ---
    assert!(
        probe_lit > probe_occ * 3.0 && probe_lit > 0.05,
        "lit probe {probe_lit} must dominate occluded probe {probe_occ}"
    );
    assert!(
        day_beside > day_behind * 2.0,
        "beside={day_beside} must exceed behind-occluder={day_behind} (no leak)"
    );
    assert!(
        matches!(
            LightLevelBand::classify(day_beside),
            LightLevelBand::Lit | LightLevelBand::Bright
        ),
        "beside-panel band should read lit/bright"
    );
    assert!(
        day_beside > night_beside * 2.0,
        "day {day_beside} must exceed night {night_beside} at the same position"
    );
    assert!(
        night_beside < blend_beside && blend_beside < day_beside,
        "0.5 blend {blend_beside} must sit between night {night_beside} and day {day_beside}"
    );
    assert!(
        half_res_max_diff < 0.15 * peak.max(1.0e-3),
        "half-res upsample diverged: max_diff={half_res_max_diff}, peak={peak}"
    );
    assert!(
        empty_level.is_finite() && empty_level < 1.0e-4,
        "empty room must be dark"
    );
    assert!(
        single_level.is_finite() && single_level > 0.0,
        "single-probe grid must light up"
    );
    assert_ne!(
        day.fingerprint(),
        night.fingerprint(),
        "day/night must fingerprint apart"
    );
    assert_eq!(day.fingerprint(), states.day().fingerprint());

    // --- Persist report, then read it back from disk and re-assert ---
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let stats = format!(
        "probe_count={}\n\
         irradiance_texels_per_probe={}\n\
         distance_texels_per_probe={}\n\
         probe_light_beside_panel={:.5}\n\
         probe_light_behind_wall={:.5}\n\
         query_day_beside={:.5}\n\
         query_day_behind={:.5}\n\
         query_night_beside={:.5}\n\
         query_blend_half_beside={:.5}\n\
         beside_band={}\n\
         half_res_max_diff={:.6}\n\
         half_res_peak={:.5}\n\
         empty_scene_level={:.8}\n\
         single_probe_level={:.5}\n\
         day_fingerprint={}\n\
         night_fingerprint={}\n\
         fingerprints_differ={}\n\
         out_of_bounds_code={}\n\
         invalid_config_code={}\n",
        day.probes.len(),
        day.probes[0].irradiance.len(),
        day.probes[0].distance.len(),
        probe_lit,
        probe_occ,
        day_beside,
        day_behind,
        night_beside,
        blend_beside,
        LightLevelBand::classify(day_beside).label(),
        half_res_max_diff,
        peak,
        empty_level,
        single_level,
        day.fingerprint(),
        night.fingerprint(),
        day.fingerprint() != night.fingerprint(),
        oob_code,
        bad_cfg_code,
    );
    fs::write(&path, &stats)?;
    let persisted = fs::read_to_string(&path)?;
    if persisted != stats {
        return Err("probe GI FSV stats changed after physical write".into());
    }
    for expected in [
        "probe_count=75",
        "irradiance_texels_per_probe=64",
        "distance_texels_per_probe=256",
        "fingerprints_differ=true",
        "out_of_bounds_code=LITD-PROBE-GI-QUERY-OUT-OF-BOUNDS",
        "invalid_config_code=LITD-PROBE-GI-INVALID-CONFIG",
    ] {
        if !persisted.lines().any(|line| line.trim() == expected) {
            return Err(format!("probe GI FSV readback missing {expected:?}").into());
        }
    }

    println!(
        "ISSUE1742_PROBE_GRID_GI_FSV report={} probes=75 beside={day_beside:.4} behind={day_behind:.4} \
         night_beside={night_beside:.4} half_res_max_diff={half_res_max_diff:.5} ok=true",
        path.display()
    );
    Ok(())
}
