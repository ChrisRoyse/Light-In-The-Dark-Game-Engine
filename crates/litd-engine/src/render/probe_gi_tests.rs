use crate::math::{Aabb, Vec2, Vec3};

use super::probe_gi_bake::bake_probe_volume;
use super::probe_gi_daynight::{BakedGiStateSet, GiTimeOfDay};
use super::probe_gi_query::{
    LightLevelBand, evaluate_light_field_slice, light_level_at, sample_irradiance,
    upsample_slice_2x,
};
use super::probe_gi_scene::{BakeScene, EmissiveBox, OccluderBox};
use super::probe_gi_volume::ProbeGiVolume;
use super::{
    ProbeGiError, ProbeGridConfig, direction_texel, oct_decode, oct_encode, texel_direction,
};

fn aabb(min: [f32; 3], max: [f32; 3]) -> Aabb {
    Aabb::new(Vec3::from_array(min), Vec3::from_array(max)).unwrap()
}

fn test_config() -> ProbeGridConfig {
    // x in -4..4, y in 0..4, z in -4..4; 5x3x5 = 75 probes.
    ProbeGridConfig::new([5, 3, 5], Vec3::new(-4.0, 0.0, -4.0), Vec3::splat(2.0), 256)
}

/// Sealed room: a bright ceiling panel over the right half, a full-height wall at x=0
/// splitting the room, and a dark floor.
fn room_scene(emission: Vec3) -> BakeScene {
    BakeScene::sealed_room(
        vec![EmissiveBox::new(
            aabb([0.5, 3.6, -2.0], [3.5, 3.9, 2.0]),
            emission,
        )],
        vec![
            OccluderBox::new(aabb([-0.15, 0.0, -4.0], [0.15, 3.5, 4.0])),
            OccluderBox::new(aabb([-4.0, -0.2, -4.0], [4.0, 0.0, 4.0])),
        ],
        30.0,
    )
}

#[test]
fn octahedral_round_trip_is_stable() {
    for dir in [
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        -Vec3::X,
        -Vec3::Y,
        -Vec3::Z,
        Vec3::new(0.3, -0.7, 0.5).normalize(),
        Vec3::new(-0.2, 0.4, -0.9).normalize(),
    ] {
        let decoded = oct_decode(oct_encode(dir));
        assert!(
            decoded.dot(dir) > 0.999,
            "oct round trip drifted for {dir:?} -> {decoded:?}"
        );
    }
}

#[test]
fn texel_direction_and_inverse_agree() {
    for ty in 0..8 {
        for tx in 0..8 {
            let dir = texel_direction(8, tx, ty);
            let (rx, ry) = direction_texel(8, dir);
            assert_eq!((rx, ry), (tx, ty), "texel {tx},{ty} did not round-trip");
        }
    }
}

#[test]
fn config_index_coords_round_trip() {
    let config = test_config();
    for index in 0..config.probe_count() {
        let coord = config.probe_coords(index);
        assert_eq!(config.probe_index(coord[0], coord[1], coord[2]), index);
    }
    assert_eq!(config.probe_position([0, 0, 0]), Vec3::new(-4.0, 0.0, -4.0));
    assert_eq!(config.grid_max(), Vec3::new(4.0, 4.0, 4.0));
}

#[test]
fn config_validation_rejects_bad_input() {
    let mut cfg = test_config();
    cfg.counts = [0, 3, 3];
    assert_eq!(
        cfg.validate().unwrap_err().code(),
        "LITD-PROBE-GI-INVALID-CONFIG"
    );
    let mut cfg = test_config();
    cfg.spacing = Vec3::new(2.0, 0.0, 2.0);
    assert_eq!(
        cfg.validate().unwrap_err().code(),
        "LITD-PROBE-GI-INVALID-CONFIG"
    );
    let mut cfg = test_config();
    cfg.rays_per_probe = 0;
    assert_eq!(
        cfg.validate().unwrap_err().code(),
        "LITD-PROBE-GI-INVALID-CONFIG"
    );
}

#[test]
fn bake_lights_the_probe_beside_the_panel() {
    let volume = bake_probe_volume(&test_config(), &room_scene(Vec3::splat(5.0))).unwrap();
    volume.validate().unwrap();

    let lit = volume.probe_light_level(volume.config.probe_index(3, 1, 2)); // world (2,2,0)
    let dark = volume.probe_light_level(volume.config.probe_index(1, 1, 2)); // world (-2,2,0), behind wall
    assert!(
        lit > dark * 3.0 && lit > 0.05,
        "lit probe {lit} should dominate occluded probe {dark}"
    );
}

#[test]
fn light_level_query_is_higher_beside_panel_than_behind_occluder() {
    let volume = bake_probe_volume(&test_config(), &room_scene(Vec3::splat(5.0))).unwrap();
    let beside = light_level_at(&volume, Vec3::new(2.0, 1.0, 0.0)).unwrap();
    let behind = light_level_at(&volume, Vec3::new(-2.0, 1.0, 0.0)).unwrap();
    assert!(
        beside > behind,
        "beside={beside} must exceed behind-occluder={behind} (Chebyshev visibility)"
    );
    assert!(beside > behind * 2.0, "occluder should meaningfully darken");
    assert!(matches!(
        LightLevelBand::classify(beside),
        LightLevelBand::Lit | LightLevelBand::Bright
    ));
}

#[test]
fn sample_irradiance_faces_the_light() {
    let volume = bake_probe_volume(&test_config(), &room_scene(Vec3::splat(5.0))).unwrap();
    let pos = Vec3::new(2.0, 1.0, 0.0);
    let up = sample_irradiance(&volume, pos, Vec3::Y).unwrap(); // toward panel
    let down = sample_irradiance(&volume, pos, -Vec3::Y).unwrap(); // toward floor
    assert!(
        up.length() > down.length(),
        "normal toward panel {up:?} should catch more than toward floor {down:?}"
    );
}

#[test]
fn day_night_states_swap_and_differ() {
    let cfg = test_config();
    let day = bake_probe_volume(&cfg, &room_scene(Vec3::splat(5.0))).unwrap();
    let night = bake_probe_volume(&cfg, &room_scene(Vec3::new(0.15, 0.18, 0.35))).unwrap();
    let states = BakedGiStateSet::new(day, night).unwrap();

    let pos = Vec3::new(2.0, 1.0, 0.0);
    let day_lvl = states.light_level_in(GiTimeOfDay::Day, pos).unwrap();
    let night_lvl = states.light_level_in(GiTimeOfDay::Night, pos).unwrap();
    assert!(
        day_lvl > night_lvl * 2.0,
        "day {day_lvl} must exceed night {night_lvl}"
    );

    // Blend is monotone between the two frozen states.
    let mid = states.light_level_blend(pos, 0.5).unwrap();
    assert!(
        night_lvl < mid && mid < day_lvl,
        "blend {mid} between {night_lvl}..{day_lvl}"
    );

    assert_ne!(
        states.day().fingerprint(),
        states.night().fingerprint(),
        "day and night bakes must fingerprint differently"
    );
}

#[test]
fn fingerprint_is_deterministic() {
    let cfg = test_config();
    let a = bake_probe_volume(&cfg, &room_scene(Vec3::splat(5.0))).unwrap();
    let b = bake_probe_volume(&cfg, &room_scene(Vec3::splat(5.0))).unwrap();
    assert_eq!(
        a.fingerprint(),
        b.fingerprint(),
        "same bake -> same fingerprint"
    );
    assert_eq!(a.fingerprint().len(), 64);
}

#[test]
fn half_res_evaluation_matches_full_res() {
    // Half-res eval + upsample is faithful in the SMOOTH interior of the lit zone; hard
    // occluder edges (the wall at x=0) are discontinuous and need temporal/edge-aware
    // upsampling in production, so the slice stays inside the lit right half.
    let volume = bake_probe_volume(&test_config(), &room_scene(Vec3::splat(5.0))).unwrap();
    let corner = Vec3::new(1.0, 1.5, -1.0);
    let (u, v) = (Vec3::X, Vec3::Z);
    let (span, w, h) = (2.0, 17, 17);

    let full = evaluate_light_field_slice(&volume, corner, u, v, span, span, w, h).unwrap();
    let half = evaluate_light_field_slice(&volume, corner, u, v, span, span, 9, 9).unwrap();
    let upsampled = upsample_slice_2x(&half, w, h);

    let max_diff = full
        .values
        .iter()
        .zip(&upsampled.values)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    let peak = full.values.iter().cloned().fold(0.0_f32, f32::max);
    assert!(
        max_diff < 0.15 * peak.max(1.0e-3),
        "half-res upsample diverged: max_diff={max_diff}, peak={peak}"
    );
}

#[test]
fn empty_scene_is_dark_and_finite() {
    let scene = BakeScene::sealed_room(vec![], vec![], 30.0);
    let volume = bake_probe_volume(&test_config(), &scene).unwrap();
    volume.validate().unwrap();
    let level = light_level_at(&volume, Vec3::new(0.0, 2.0, 0.0)).unwrap();
    assert!(
        level.is_finite() && level < 1.0e-4,
        "empty room must be dark, got {level}"
    );
    assert_eq!(LightLevelBand::classify(level), LightLevelBand::Dark);
}

#[test]
fn single_probe_grid_bakes_and_queries() {
    let cfg = ProbeGridConfig::new([1, 1, 1], Vec3::ZERO, Vec3::splat(2.0), 128);
    let scene = BakeScene::new(
        vec![EmissiveBox::new(
            aabb([-1.0, 2.0, -1.0], [1.0, 3.0, 1.0]),
            Vec3::splat(4.0),
        )],
        vec![],
        Vec3::ZERO,
        30.0,
    );
    let volume = bake_probe_volume(&cfg, &scene).unwrap();
    let level = light_level_at(&volume, Vec3::ZERO).unwrap();
    assert!(level.is_finite() && level > 0.0);
}

#[test]
fn query_out_of_bounds_fails_loud() {
    let volume = bake_probe_volume(&test_config(), &room_scene(Vec3::splat(5.0))).unwrap();
    let err = light_level_at(&volume, Vec3::new(100.0, 100.0, 100.0)).unwrap_err();
    assert_eq!(err.code(), "LITD-PROBE-GI-QUERY-OUT-OF-BOUNDS");
}

#[test]
fn state_set_rejects_mismatched_grids() {
    let day = bake_probe_volume(&test_config(), &room_scene(Vec3::splat(5.0))).unwrap();
    let other = ProbeGridConfig::new([2, 2, 2], Vec3::ZERO, Vec3::splat(2.0), 64);
    let night = bake_probe_volume(&other, &BakeScene::sealed_room(vec![], vec![], 30.0)).unwrap();
    let err = BakedGiStateSet::new(day, night).unwrap_err();
    assert_eq!(err.code(), "LITD-PROBE-GI-INVALID-CONFIG");
}

#[test]
fn volume_readback_detects_corruption() {
    let mut volume: ProbeGiVolume =
        bake_probe_volume(&test_config(), &room_scene(Vec3::splat(5.0))).unwrap();
    volume.probes[0].irradiance.pop();
    let err = volume.validate().unwrap_err();
    assert!(matches!(err, ProbeGiError::ReadbackMismatch { .. }));
}

#[test]
fn oct_encode_returns_square_coordinates() {
    let e = oct_encode(Vec3::Y);
    assert!(e.x.abs() <= 1.0 && e.y.abs() <= 1.0);
    let _ = Vec2::new(e.x, e.y);
}
