//! FSV harness for issue #1739: CDLOD/quadtree GPU-driven terrain runtime.
//!
//! Proves, against a real seeded heightfield and with independent readback:
//!  1. LOD selection produces >= 3 distance-ordered rings (finer near the camera).
//!  2. The drawn vertex budget is CONSTANT as the world grows 8x (scale-invariant
//!     quadtree topology) -- the core "constant vertex budget regardless of world
//!     size" property.
//!  3. Geomorphing is crack-free: a finer tile fully morphed at a LOD boundary shares
//!     EXACT edge vertices with its coarser neighbour (asserted vertex-for-vertex),
//!     and the live selection is 2:1 balanced (adjacent LOD gap <= 1).
//!  4. Streaming loads/evicts as the camera walks across the rings, stays within atlas
//!     capacity, and degrades to a coarse fallback under pressure (never errors).
//!  5. Adaptive vertical-error density selects fewer tiles on flat ground.
//!  6. The first-party WGSL morph contract holds and uses no mesh shaders (#1746).
//!
//! Every verdict is `assert!`ed BEFORE the report is written, so a failed verdict is a
//! non-zero exit (no false-green, fsv skill sec. 2). Doctrine #800 / #725.

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    math::Vec2,
    terrain_cdlod::{
        HeightField, NodeAtlas, RegionErrorMap, SelectedTile, SplatLayer, TerrainConfig,
        TerrainSplatSet, TileKey, edge_vertices_fully_morphed, edge_vertices_native,
        max_neighbor_lod_gap, select_tiles, terrain_shader_uses_mesh_shaders, tile_vertices,
        validate_shader_contract,
    },
};
use serde_json::json;

fn cfg(lod_count: u32, leaf: f32) -> TerrainConfig {
    TerrainConfig::new(lod_count, leaf, 8, 2.0 * leaf, 2.0, 0.66, Vec2::ZERO)
        .expect("valid terrain config")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue1739_cdlod_terrain")?;

    // --- 1. LOD rings ------------------------------------------------------------
    let base = cfg(6, 16.0);
    let field = HeightField::seeded(129, base.world_size(), Vec2::ZERO, 1739, 48.0)?;
    let corner_cam = Vec2::new(0.0, 0.0);
    let sel = select_tiles(&base, corner_cam, None)?;
    let ring_count = sel.active_lod_count();
    assert!(ring_count >= 3, "need >= 3 LOD rings, got {ring_count}");

    let finest_max = ring_dist(&sel.tiles, 0, f32::max, 0.0);
    let coarsest_lod = sel.tiles.iter().map(|t| t.lod).max().unwrap();
    let coarse_min = ring_dist(&sel.tiles, coarsest_lod, f32::min, f32::INFINITY);
    assert!(
        finest_max < coarse_min,
        "fine ring ({finest_max}) must sit nearer than coarse ring ({coarse_min})"
    );

    // --- 2. Constant vertex budget across 8x world growth ------------------------
    let mut budgets = Vec::new();
    for k in 0..4u32 {
        let scale = (1u32 << k) as f32;
        let c = cfg(6, 16.0 * scale);
        let cam = Vec2::new(3.0 * scale, 3.0 * scale);
        let s = select_tiles(&c, cam, None)?;
        budgets.push(s.vertex_budget(c.grid_size));
    }
    let budget_constant = budgets.iter().all(|b| *b == budgets[0]) && budgets[0] > 0;
    assert!(
        budget_constant,
        "vertex budget must be constant across 8x growth: {budgets:?}"
    );

    // --- 3. Crack-free geomorph edge equality ------------------------------------
    let gap = max_neighbor_lod_gap(&sel);
    assert!(
        gap <= 1,
        "live selection must be 2:1 balanced, adjacent LOD gap {gap}"
    );
    let edge = cfg(4, 16.0);
    let edge_field = HeightField::seeded(129, edge.world_size(), Vec2::ZERO, 4242, 40.0)?;
    let coarse = SelectedTile {
        lod: 1,
        node_x: 0,
        node_y: 0,
        origin: Vec2::ZERO,
        size: 32.0,
    };
    let fine_lo = SelectedTile {
        lod: 0,
        node_x: 2,
        node_y: 0,
        origin: Vec2::new(32.0, 0.0),
        size: 16.0,
    };
    let fine_hi = SelectedTile {
        lod: 0,
        node_x: 2,
        node_y: 1,
        origin: Vec2::new(32.0, 16.0),
        size: 16.0,
    };
    let coarse_edge = edge_vertices_native(&edge, &edge_field, &coarse, 1);
    let mut fine_edge = edge_vertices_fully_morphed(&edge, &edge_field, &fine_lo, 0);
    for v in edge_vertices_fully_morphed(&edge, &edge_field, &fine_hi, 0)
        .into_iter()
        .skip(1)
    {
        fine_edge.push(v);
    }
    assert_eq!(
        coarse_edge.len(),
        fine_edge.len(),
        "edge vertex counts must match"
    );
    let mut max_edge_delta = 0.0f32;
    for (a, b) in coarse_edge.iter().zip(fine_edge.iter()) {
        let d = (a.x - b.x)
            .abs()
            .max((a.y - b.y).abs())
            .max((a.z - b.z).abs());
        max_edge_delta = max_edge_delta.max(d);
    }
    assert!(
        max_edge_delta < 1e-4,
        "crack detected: edge delta {max_edge_delta}"
    );

    // Geomorph continuity across a frame pair: no popping. Compare morphed heights at
    // two nearby camera positions -- the max per-vertex delta must be small (smooth),
    // not a discontinuous jump.
    let tile = sel
        .tiles
        .iter()
        .find(|t| t.lod == 1)
        .copied()
        .unwrap_or(sel.tiles[0]);
    let v_a = tile_vertices(&base, &field, &tile, corner_cam);
    let v_b = tile_vertices(&base, &field, &tile, Vec2::new(0.5, 0.5));
    let mut max_pop = 0.0f32;
    for (a, b) in v_a.iter().zip(v_b.iter()) {
        max_pop = max_pop.max((a.world.y - b.world.y).abs());
    }
    assert!(
        max_pop < 4.0,
        "geomorph should be continuous frame-to-frame, saw pop {max_pop}"
    );

    // --- 4. Streaming in/out + graceful coarse fallback --------------------------
    let stream_cfg = cfg(5, 16.0);
    let stream_field = HeightField::seeded(129, stream_cfg.world_size(), Vec2::ZERO, 7, 30.0)?;
    let keys_at = |cam: Vec2| -> Vec<(TileKey, u32)> {
        select_tiles(&stream_cfg, cam, None)
            .unwrap()
            .tiles
            .iter()
            .map(|t| (TileKey::of(t, &stream_field), t.lod))
            .collect()
    };
    let mut atlas = NodeAtlas::new(256);
    let walk = [
        Vec2::new(0.0, 0.0),
        Vec2::new(stream_cfg.world_size() * 0.5, stream_cfg.world_size() * 0.5),
        Vec2::new(stream_cfg.world_size() - 1.0, stream_cfg.world_size() - 1.0),
    ];
    let mut total_loaded = 0usize;
    let mut total_evicted = 0usize;
    for (i, cam) in walk.iter().enumerate() {
        let up = atlas.update(&keys_at(*cam));
        assert!(
            atlas.resident_len() <= atlas.capacity(),
            "atlas over capacity"
        );
        assert!(!up.fallback_coarse, "256 slots should hold the working set");
        total_loaded += up.loaded.len();
        if i > 0 {
            total_evicted += up.evicted.len();
            assert!(
                !up.loaded.is_empty() || !up.evicted.is_empty(),
                "camera move must stream"
            );
        }
    }
    assert!(
        total_evicted > 0,
        "walking the camera must evict stale tiles"
    );

    // Fallback under pressure.
    let pressure = keys_at(Vec2::new(3.0, 3.0));
    let cap = (pressure.len() / 2).max(1);
    let mut small = NodeAtlas::new(cap);
    let fb = small.update(&pressure);
    assert!(
        fb.fallback_coarse,
        "under-capacity must engage coarse fallback"
    );
    assert!(
        small.resident_len() <= cap,
        "fallback must respect capacity"
    );

    // --- 5. Adaptive density on flat ground --------------------------------------
    let flat = HeightField::flat(129, base.world_size(), Vec2::ZERO, 0.0)?;
    let rough = HeightField::seeded(129, base.world_size(), Vec2::ZERO, 99, 60.0)?;
    let flat_err = RegionErrorMap::build(&base, &flat, 1.0)?;
    let rough_err = RegionErrorMap::build(&base, &rough, 1.0)?;
    let flat_tiles = select_tiles(&base, Vec2::new(3.0, 3.0), Some(&flat_err))?
        .tiles
        .len();
    let rough_tiles = select_tiles(&base, Vec2::new(3.0, 3.0), Some(&rough_err))?
        .tiles
        .len();
    assert!(
        flat_tiles < rough_tiles,
        "flat {flat_tiles} must select fewer than rough {rough_tiles}"
    );

    // --- 6. Splat hooks + WGSL contract ------------------------------------------
    let splat = TerrainSplatSet::new(vec![
        SplatLayer::new(-20.0, 30.0, 0.5)?,
        SplatLayer::new(0.0, 30.0, 1.0)?,
        SplatLayer::new(30.0, 30.0, 4.0)?,
    ])?;
    let probe = splat.sample(
        &field,
        base.world_size() * 0.5,
        base.world_size() * 0.5,
        0.5,
    );
    if probe.dominant.is_some() {
        assert!(
            (probe.weight_sum() - 1.0).abs() < 1e-4,
            "splat weights must sum to 1"
        );
    }
    validate_shader_contract()?;
    assert!(
        !terrain_shader_uses_mesh_shaders(),
        "doctrine #1746: no mesh shaders"
    );

    // --- 7. Invalid input errors loud (edge case) --------------------------------
    let nan_cam = select_tiles(&base, Vec2::new(f32::NAN, 0.0), None);
    assert!(
        nan_cam.is_err(),
        "NaN camera must error, not silently continue"
    );
    let bad_grid = TerrainConfig::new(4, 16.0, 7, 32.0, 2.0, 0.66, Vec2::ZERO);
    assert!(bad_grid.is_err(), "odd grid_size must be rejected");

    let report = json!({
        "schema_version": 1,
        "issue": 1739,
        "algorithm": "CDLOD (Strugar 2010) quadtree + per-vertex geomorph",
        "doctrine": { "no_mesh_shaders": !terrain_shader_uses_mesh_shaders(), "ref": "#1746" },
        "lod_rings": {
            "active_ring_count": ring_count,
            "tile_count": sel.tiles.len(),
            "per_lod_counts": sel.per_lod_counts,
            "finest_ring_max_dist": finest_max,
            "coarsest_ring_min_dist": coarse_min,
        },
        "vertex_budget": {
            "constant_across_8x_growth": budget_constant,
            "budgets": budgets,
        },
        "geomorph_crack_free": {
            "max_neighbor_lod_gap": gap,
            "edge_vertices_compared": coarse_edge.len(),
            "max_edge_delta": max_edge_delta,
            "max_frame_pair_pop": max_pop,
        },
        "streaming": {
            "atlas_capacity": 256,
            "total_loaded": total_loaded,
            "total_evicted": total_evicted,
            "fallback_under_pressure": fb.fallback_coarse,
            "fallback_resident": small.resident_len(),
            "fallback_capacity": cap,
        },
        "adaptive_density": { "flat_tiles": flat_tiles, "rough_tiles": rough_tiles },
        "splat": { "layer_count": splat.layer_count(), "dominant": probe.dominant, "weight_sum": probe.weight_sum() },
        "heightfield": { "resolution": field.resolution(), "min": field.min_height(), "max": field.max_height() },
        "edge_cases": { "nan_camera_errors": nan_cam.is_err(), "odd_grid_errors": bad_grid.is_err() },
    });
    let readback = run.write_report(&report)?;
    println!(
        "ISSUE1739_CDLOD_TERRAIN_FSV report={} bytes={} sha256={} rings={} budget_constant={} \
         max_edge_delta={} evicted={} fallback={} flat_tiles={} rough_tiles={}",
        readback.path.display(),
        readback.bytes.len(),
        readback.sha256,
        ring_count,
        budget_constant,
        max_edge_delta,
        total_evicted,
        fb.fallback_coarse,
        flat_tiles,
        rough_tiles,
    );
    Ok(())
}

fn ring_dist(tiles: &[SelectedTile], lod: u32, fold: fn(f32, f32) -> f32, init: f32) -> f32 {
    tiles
        .iter()
        .filter(|t| t.lod == lod)
        .map(|t| Vec2::new(t.origin.x + t.size * 0.5, t.origin.y + t.size * 0.5).length())
        .fold(init, fold)
}
