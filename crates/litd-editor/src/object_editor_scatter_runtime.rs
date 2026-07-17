//! #1837: scatter lowering runtime-consumption proof. Feeds a lowered #826 destructible / doodad
//! artifact END-TO-END into the #1817 runtime -- `litd_engine::world_destructibles`
//! (`DestructibleField` + the deterministic break sim) and `litd_engine::world_scatter`
//! (`DoodadScatterBrush::scatter`) -- and reads back that the runtime actually CONSUMES the
//! lowered fields (kind / max_hp / armor for destructibles; variant count + scale range for
//! doodads). Mirrors the #732 `load_lowered_unit_toml_into_sim` precedent so the
//! persist -> lower -> consume path is proven at runtime, not merely aligned by inspection.

use litd_engine::{
    EngineError,
    world_destructibles::{DestructibleField, DestructibleKind, DestructibleSpec},
    world_destructibles_sim::{DamageEvent, DestructibleState, run_destructible_sim},
    world_scatter::{DoodadScatterBrush, DoodadVariant, ScatterCell},
};

use super::lower::verify_lowered;
use super::scatter_fields::{
    DestructibleTypeRecord, DoodadTypeRecord, ObjectEditorLoweredScatterDocument,
};
use super::validation::object_editor_error;

/// What the #1817 destructible break-sim did with the lowered combat fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DestructibleRuntimeReadback {
    pub object_id: String,
    pub kind: DestructibleKind,
    pub max_hp: u32,
    pub armor: u32,
    pub raw_amount: u32,
    pub effective_damage: u32,
    pub hp_after: u32,
    pub destroyed: bool,
}

/// What the #1817 scatter runtime did with the lowered variant count + scale range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoodadRuntimeReadback {
    pub object_id: String,
    pub variations: u32,
    pub min_scale_milli: u32,
    pub max_scale_milli: u32,
    pub placement_count: usize,
    pub observed_min_scale: u32,
    pub observed_max_scale: u32,
    pub max_variant_index: u32,
}

fn destructible_kind(kind: &str) -> Result<DestructibleKind, EngineError> {
    Ok(match kind {
        "tree" => DestructibleKind::Tree,
        "gate" => DestructibleKind::Gate,
        "wall" => DestructibleKind::Wall,
        "breakable" => DestructibleKind::Breakable,
        other => {
            return Err(object_editor_error(
                "scatter.destructible.kind",
                format!("{other} is not a runtime DestructibleKind"),
            ));
        }
    })
}

/// Verify a lowered scatter artifact, then drive the lowered DESTRUCTIBLE record through the
/// #1817 break sim: one placed instance takes `raw_amount` damage and the sim's effective damage
/// / HP transition are read back, proving the runtime consumes the lowered kind / max_hp / armor.
pub fn load_lowered_destructible_toml_into_sim(
    canonical_toml: &str,
    expected_fingerprint: &str,
    raw_amount: u32,
) -> Result<DestructibleRuntimeReadback, EngineError> {
    let lowered: ObjectEditorLoweredScatterDocument =
        verify_lowered(canonical_toml, expected_fingerprint)?;
    let record = lowered.destructible.as_ref().ok_or_else(|| {
        object_editor_error(
            "scatter.record_kind",
            "lowered artifact is not a destructible record",
        )
    })?;
    drive_destructible_sim(&lowered.object_id, record, raw_amount)
}

fn drive_destructible_sim(
    object_id: &str,
    record: &DestructibleTypeRecord,
    raw_amount: u32,
) -> Result<DestructibleRuntimeReadback, EngineError> {
    let kind = destructible_kind(&record.kind)?;
    // Placement-time model ref: the authored death art when present, else a derived handle. The
    // sim consumes kind / max_hp / armor; model_ref is only the render handle a placement carries.
    let model_ref = if record.death_art.trim().is_empty() {
        format!("model/{object_id}")
    } else {
        record.death_art.clone()
    };
    let spec_id = "scatter.runtime.instance";
    let field = DestructibleField {
        field_id: "scatter.runtime.field".to_string(),
        display_name: "scatter runtime proof".to_string(),
        destructibles: vec![DestructibleSpec {
            id: spec_id.to_string(),
            kind,
            tile_x: 0,
            tile_z: 0,
            yaw_deg: 0,
            max_hp: record.max_hp,
            armor: record.armor,
            model_ref,
        }],
    };
    let report = run_destructible_sim(
        &field,
        &[DamageEvent {
            tick: 0,
            sequence: 0,
            target_id: spec_id.to_string(),
            amount: raw_amount,
        }],
        1,
    )
    .map_err(|error| object_editor_error("scatter.destructible.sim", error.to_string()))?;
    let transition = report.transitions.first().ok_or_else(|| {
        object_editor_error("scatter.destructible.sim", "sim produced no transition")
    })?;
    Ok(DestructibleRuntimeReadback {
        object_id: object_id.to_string(),
        kind,
        max_hp: record.max_hp,
        armor: record.armor,
        raw_amount,
        effective_damage: transition.effective_damage,
        hp_after: transition.hp_after,
        destroyed: transition.state_after == DestructibleState::Destroyed,
    })
}

/// Verify a lowered scatter artifact, then drive the lowered DOODAD record through the #1817
/// scatter brush: a full-density footprint is resolved into placements, proving the runtime
/// consumes the lowered variant count + scale range (every placement scale lands inside the
/// lowered `[min_scale_milli, max_scale_milli]` band; every variant index is in range).
pub fn load_lowered_doodad_toml_into_scatter(
    canonical_toml: &str,
    expected_fingerprint: &str,
) -> Result<DoodadRuntimeReadback, EngineError> {
    let lowered: ObjectEditorLoweredScatterDocument =
        verify_lowered(canonical_toml, expected_fingerprint)?;
    let record = lowered.doodad.as_ref().ok_or_else(|| {
        object_editor_error(
            "scatter.record_kind",
            "lowered artifact is not a doodad record",
        )
    })?;
    drive_doodad_scatter(&lowered.object_id, record)
}

fn drive_doodad_scatter(
    object_id: &str,
    record: &DoodadTypeRecord,
) -> Result<DoodadRuntimeReadback, EngineError> {
    // One palette entry per lowered variation; the runtime picks a weighted variant per cell.
    let variants: Vec<DoodadVariant> = (0..record.variations)
        .map(|index| DoodadVariant {
            variant_id: format!("{object_id}.v{index}"),
            weight: 1,
        })
        .collect();
    // A full-density 3x3 footprint so every cell places -> the scale range is exercised widely.
    let mut cells = Vec::new();
    for tile_x in 0..3 {
        for tile_z in 0..3 {
            cells.push(ScatterCell { tile_x, tile_z });
        }
    }
    let brush = DoodadScatterBrush {
        brush_id: "scatter.runtime.brush".to_string(),
        display_name: "scatter runtime proof".to_string(),
        variants,
        density_percent: 100,
        min_scale_milli: record.min_scale_milli,
        max_scale_milli: record.max_scale_milli,
        min_yaw_deg: 0,
        max_yaw_deg: 0,
        cells,
        seed: 0x1837,
    };
    let placements = brush
        .scatter()
        .map_err(|error| object_editor_error("scatter.doodad.scatter", error.to_string()))?;
    let observed_min_scale = placements
        .iter()
        .map(|placement| placement.scale_milli)
        .min()
        .unwrap_or(0);
    let observed_max_scale = placements
        .iter()
        .map(|placement| placement.scale_milli)
        .max()
        .unwrap_or(0);
    let max_variant_index = placements
        .iter()
        .map(|placement| placement.variant_index)
        .max()
        .unwrap_or(0);
    Ok(DoodadRuntimeReadback {
        object_id: object_id.to_string(),
        variations: record.variations,
        min_scale_milli: record.min_scale_milli,
        max_scale_milli: record.max_scale_milli,
        placement_count: placements.len(),
        observed_min_scale,
        observed_max_scale,
        max_variant_index,
    })
}

#[cfg(test)]
#[path = "object_editor_scatter_runtime_tests.rs"]
mod tests;
