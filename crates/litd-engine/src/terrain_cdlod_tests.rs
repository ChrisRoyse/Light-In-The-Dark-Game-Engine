//! Unit tests for the CDLOD terrain runtime: LOD selection produces distance-ordered
//! rings, the vertex budget is scale-invariant, geomorphing yields exact edge-vertex
//! equality between adjacent LODs (crack-free), streaming loads/evicts and falls back
//! gracefully, adaptive density saves tiles on flat ground, and the WGSL contract
//! holds. See [`super`] for the algorithm.

use crate::math::Vec2;

use super::{
    HeightField, NodeAtlas, RegionErrorMap, SplatLayer, TerrainConfig, TerrainSplatSet, TileKey,
    edge_vertices_fully_morphed, edge_vertices_native, max_neighbor_lod_gap, select_tiles,
    tile_vertices, validate_shader_contract,
};

fn config(lod_count: u32, leaf: f32) -> TerrainConfig {
    TerrainConfig::new(lod_count, leaf, 8, 2.0 * leaf, 2.0, 0.66, Vec2::ZERO).unwrap()
}

#[test]
fn config_rejects_odd_grid_size() {
    let err = TerrainConfig::new(4, 16.0, 7, 32.0, 2.0, 0.66, Vec2::ZERO);
    assert!(
        err.is_err(),
        "odd grid_size must be rejected (breaks crack-free morph)"
    );
}

#[test]
fn config_rejects_zero_lod_count() {
    assert!(TerrainConfig::new(0, 16.0, 8, 32.0, 2.0, 0.66, Vec2::ZERO).is_err());
}

#[test]
fn selection_produces_multiple_distance_ordered_rings() {
    let cfg = config(6, 16.0);
    // Camera at a corner so distance grows monotonically across the terrain.
    let sel = select_tiles(&cfg, Vec2::new(0.0, 0.0), None).unwrap();
    assert!(
        sel.active_lod_count() >= 3,
        "need >= 3 LOD rings, got {}",
        sel.active_lod_count()
    );
    // Finest tiles must be nearest the camera; coarsest farthest.
    let finest = sel.tiles.iter().filter(|t| t.lod == 0).collect::<Vec<_>>();
    let coarsest_lod = sel.tiles.iter().map(|t| t.lod).max().unwrap();
    let coarse = sel
        .tiles
        .iter()
        .filter(|t| t.lod == coarsest_lod)
        .collect::<Vec<_>>();
    let near = |t: &&super::SelectedTile| {
        let c = Vec2::new(t.origin.x + t.size * 0.5, t.origin.y + t.size * 0.5);
        c.length()
    };
    let max_fine = finest.iter().map(near).fold(0.0f32, f32::max);
    let min_coarse = coarse.iter().map(near).fold(f32::INFINITY, f32::min);
    assert!(
        max_fine < min_coarse,
        "fine ring {max_fine} must be nearer than coarse ring {min_coarse}"
    );
}

#[test]
fn selection_is_two_to_one_balanced() {
    let cfg = config(6, 16.0);
    let sel = select_tiles(&cfg, Vec2::new(3.0, 3.0), None).unwrap();
    let gap = max_neighbor_lod_gap(&sel);
    assert!(
        gap <= 1,
        "adjacent tiles must differ by <= 1 LOD for the morph to close seams, got {gap}"
    );
}

#[test]
fn vertex_budget_is_scale_invariant() {
    // Doubling the world while scaling ranges leaves the quadtree topology -- and thus
    // the drawn vertex budget -- identical. Constant vertex budget regardless of size.
    let mut budgets = Vec::new();
    for k in 0..4u32 {
        let leaf = 16.0 * (1u32 << k) as f32;
        let cfg = config(6, leaf);
        // Camera scales with the world so the relative view is identical.
        let cam = Vec2::new(3.0 * (1u32 << k) as f32, 3.0 * (1u32 << k) as f32);
        let sel = select_tiles(&cfg, cam, None).unwrap();
        budgets.push(sel.vertex_budget(cfg.grid_size));
    }
    assert!(
        budgets.iter().all(|b| *b == budgets[0]),
        "vertex budget must be constant across 8x world growth, got {budgets:?}"
    );
    assert!(budgets[0] > 0);
}

#[test]
fn geomorph_edge_equality_between_adjacent_lods_no_cracks() {
    // A finer tile fully morphed at a LOD boundary must share EXACT edge vertices with
    // its coarser neighbour -- the crack-free / T-junction-free guarantee.
    let cfg = config(4, 16.0);
    let field = HeightField::seeded(129, cfg.world_size(), Vec2::ZERO, 1234, 40.0).unwrap();

    // Coarse tile at LOD 1 covering [0,32]x[0,32]; its +X neighbour region is covered
    // by two finer LOD-0 tiles [32,48] and [32,48] stacked in Y. We check the shared
    // vertical edge at x = 32.
    let coarse = super::SelectedTile {
        lod: 1,
        node_x: 0,
        node_y: 0,
        origin: Vec2::ZERO,
        size: 32.0,
    };
    let fine_lo = super::SelectedTile {
        lod: 0,
        node_x: 2,
        node_y: 0,
        origin: Vec2::new(32.0, 0.0),
        size: 16.0,
    };
    let fine_hi = super::SelectedTile {
        lod: 0,
        node_x: 2,
        node_y: 1,
        origin: Vec2::new(32.0, 16.0),
        size: 16.0,
    };
    // Coarse tile's +X edge (x = 32) at its NATIVE resolution (it is un-morphed at
    // its inner seam); the finer neighbours morph to meet it.
    let coarse_edge = edge_vertices_native(&cfg, &field, &coarse, 1);
    // Two finer tiles' -X edge (x = 32), concatenated and deduped at the join.
    let mut fine_edge = edge_vertices_fully_morphed(&cfg, &field, &fine_lo, 0);
    let hi = edge_vertices_fully_morphed(&cfg, &field, &fine_hi, 0);
    // Drop the duplicate shared vertex at the join (y = 16).
    for v in hi.into_iter().skip(1) {
        fine_edge.push(v);
    }
    assert_eq!(
        coarse_edge.len(),
        fine_edge.len(),
        "edge vertex counts must match: coarse {:?} vs fine {:?}",
        coarse_edge.len(),
        fine_edge.len()
    );
    for (a, b) in coarse_edge.iter().zip(fine_edge.iter()) {
        assert!(
            (a.x - b.x).abs() < 1e-4 && (a.y - b.y).abs() < 1e-4 && (a.z - b.z).abs() < 1e-4,
            "edge vertex mismatch (crack!): coarse {a:?} vs fine {b:?}"
        );
    }
}

#[test]
fn tile_vertices_have_full_grid_and_bounded_morph() {
    let cfg = config(4, 16.0);
    let field = HeightField::flat(65, cfg.world_size(), Vec2::ZERO, 3.0).unwrap();
    let sel = select_tiles(&cfg, Vec2::new(1.0, 1.0), None).unwrap();
    let tile = sel.tiles[0];
    let verts = tile_vertices(&cfg, &field, &tile, Vec2::new(1.0, 1.0));
    assert_eq!(verts.len() as u64, cfg.tile_vertex_count());
    for v in &verts {
        assert!((0.0..=1.0).contains(&v.morph_k));
        assert!(
            (v.world.y - 3.0).abs() < 1e-4,
            "flat field height must be 3.0"
        );
    }
}

#[test]
fn adaptive_density_saves_tiles_on_flat_ground() {
    let cfg = config(6, 16.0);
    let cam = Vec2::new(3.0, 3.0);
    let flat = HeightField::flat(129, cfg.world_size(), Vec2::ZERO, 0.0).unwrap();
    let rough = HeightField::seeded(129, cfg.world_size(), Vec2::ZERO, 99, 60.0).unwrap();
    let flat_err = RegionErrorMap::build(&cfg, &flat, 1.0).unwrap();
    let rough_err = RegionErrorMap::build(&cfg, &rough, 1.0).unwrap();
    let flat_sel = select_tiles(&cfg, cam, Some(&flat_err)).unwrap();
    let rough_sel = select_tiles(&cfg, cam, Some(&rough_err)).unwrap();
    assert!(
        flat_sel.tiles.len() < rough_sel.tiles.len(),
        "flat ground must select fewer tiles ({}) than rough ({})",
        flat_sel.tiles.len(),
        rough_sel.tiles.len()
    );
}

#[test]
fn streaming_loads_evicts_and_stays_within_capacity() {
    let cfg = config(5, 16.0);
    let field = HeightField::seeded(129, cfg.world_size(), Vec2::ZERO, 7, 30.0).unwrap();
    let mut atlas = NodeAtlas::new(64);

    let keys_at = |cam: Vec2| -> Vec<(TileKey, u32)> {
        let sel = select_tiles(&cfg, cam, None).unwrap();
        sel.tiles
            .iter()
            .map(|t| (TileKey::of(t, &field), t.lod))
            .collect()
    };

    let a = keys_at(Vec2::new(0.0, 0.0));
    let up1 = atlas.update(&a);
    assert!(!up1.loaded.is_empty(), "first update must load tiles");
    assert!(atlas.resident_len() <= atlas.capacity());

    // Move the camera far -> a different working set -> some load, some evict.
    let b = keys_at(Vec2::new(cfg.world_size() - 1.0, cfg.world_size() - 1.0));
    let up2 = atlas.update(&b);
    assert!(
        !up2.evicted.is_empty(),
        "moving the camera must evict stale tiles"
    );
    assert!(
        !up2.loaded.is_empty(),
        "moving the camera must load new tiles"
    );
    assert!(atlas.resident_len() <= atlas.capacity());
    assert!(
        !up2.fallback_coarse,
        "64 slots should hold this working set"
    );
}

#[test]
fn streaming_falls_back_to_coarse_under_capacity_pressure() {
    let cfg = config(6, 16.0);
    let field = HeightField::seeded(129, cfg.world_size(), Vec2::ZERO, 11, 30.0).unwrap();
    let sel = select_tiles(&cfg, Vec2::new(3.0, 3.0), None).unwrap();
    let requested: Vec<(TileKey, u32)> = sel
        .tiles
        .iter()
        .map(|t| (TileKey::of(t, &field), t.lod))
        .collect();
    // Capacity below the working set -> graceful coarse fallback, never an error.
    let cap = requested.len() / 2;
    let mut atlas = NodeAtlas::new(cap.max(1));
    let up = atlas.update(&requested);
    assert!(
        up.fallback_coarse,
        "under-capacity must set the coarse fallback flag"
    );
    assert!(atlas.resident_len() <= atlas.capacity());
    // The survivors must be the coarsest (highest-LOD) tiles.
    let coarsest = sel.tiles.iter().map(|t| t.lod).max().unwrap();
    let has_coarsest = sel
        .tiles
        .iter()
        .filter(|t| t.lod == coarsest)
        .all(|t| atlas.contains(&TileKey::of(t, &field)));
    assert!(
        has_coarsest,
        "coarse fallback must retain every coarsest tile"
    );
}

#[test]
fn tile_keys_are_content_addressed_and_dedupe() {
    let cfg = config(4, 16.0);
    let field = HeightField::seeded(65, cfg.world_size(), Vec2::ZERO, 5, 20.0).unwrap();
    let tile = super::SelectedTile {
        lod: 1,
        node_x: 0,
        node_y: 0,
        origin: Vec2::ZERO,
        size: 32.0,
    };
    let k1 = TileKey::of(&tile, &field);
    let k2 = TileKey::of(&tile, &field);
    assert_eq!(k1, k2, "identical content must produce identical keys");
    assert_eq!(k1.hex().len(), 64, "sha256 hex digest");
    let other = super::SelectedTile {
        lod: 1,
        node_x: 1,
        node_y: 0,
        origin: Vec2::new(32.0, 0.0),
        size: 32.0,
    };
    assert_ne!(
        k1,
        TileKey::of(&other, &field),
        "different footprint must differ"
    );
}

#[test]
fn splat_weights_are_normalized_and_deterministic() {
    let cfg = config(4, 16.0);
    let field = HeightField::seeded(65, cfg.world_size(), Vec2::ZERO, 3, 50.0).unwrap();
    let set = TerrainSplatSet::new(vec![
        SplatLayer::new(-20.0, 30.0, 0.5).unwrap(),
        SplatLayer::new(0.0, 30.0, 1.0).unwrap(),
        SplatLayer::new(30.0, 30.0, 4.0).unwrap(),
    ])
    .unwrap();
    let mut any_applied = false;
    for j in 0..8 {
        for i in 0..8 {
            let x = i as f32 / 7.0 * cfg.world_size();
            let z = j as f32 / 7.0 * cfg.world_size();
            let s = set.sample(&field, x, z, 0.5);
            let s2 = set.sample(&field, x, z, 0.5);
            assert_eq!(s, s2, "splat sampling must be deterministic");
            let sum = s.weight_sum();
            if s.dominant.is_some() {
                assert!(
                    (sum - 1.0).abs() < 1e-4,
                    "applied weights must sum to 1, got {sum}"
                );
                any_applied = true;
            }
        }
    }
    assert!(any_applied, "at least one probe must resolve to a layer");
}

#[test]
fn wgsl_shader_contract_holds() {
    validate_shader_contract().expect("terrain WGSL contract must hold");
    assert!(
        !super::terrain_shader_uses_mesh_shaders(),
        "doctrine #1746: no mesh shaders"
    );
}

#[test]
fn invalid_camera_position_errors_loud() {
    let cfg = config(4, 16.0);
    assert!(select_tiles(&cfg, Vec2::new(f32::NAN, 0.0), None).is_err());
}
