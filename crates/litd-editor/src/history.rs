//! Undo/redo, autosave, selection, clipboard, and diff-stable editor documents.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use litd_engine::{EngineError, math::Transform};

use crate::asset_products::{AssetProduct, validate_model_assignment};
pub use crate::clipboard::{
    ClipboardPasteOptions, ClipboardPasteReport, ClipboardPayload, ClipboardPlacement,
    ClipboardTransform, copy_selection, paste_clipboard, paste_clipboard_with_options,
};
use crate::editor_state_store::EditorStateStore;
use crate::play::PlayCameraConfig;
use crate::terrain_bulk_ops::{EditorTerrainCell, validate_terrain_cells};
use crate::terrain_pathing::{
    EditorTerrainPathingOverride, EditorTilePathingRule, validate_terrain_pathing,
};
use crate::terrain_variation::{
    TerrainRandomGroup, TerrainTileVariation, validate_random_groups, validate_tile_variations,
};
use crate::world_creation::EditorWorldProperties;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditorDocument {
    pub calyx_document_id: String,
    pub revision_id: String,
    #[serde(default)]
    pub world_properties: EditorWorldProperties,
    #[serde(default)]
    pub play_camera_config: PlayCameraConfig,
    #[serde(default)]
    pub asset_products: BTreeMap<String, AssetProduct>,
    pub objects: BTreeMap<String, EditorObject>,
    #[serde(default)]
    pub regions: BTreeMap<String, EditorRegion>,
    #[serde(default)]
    pub terrain_stamps: BTreeMap<String, EditorTerrainStamp>,
    #[serde(default)]
    pub terrain_cells: BTreeMap<String, EditorTerrainCell>,
    #[serde(default)]
    pub terrain_pathing_overrides: BTreeMap<String, EditorTerrainPathingOverride>,
    #[serde(default)]
    pub terrain_tile_pathing_rules: BTreeMap<String, EditorTilePathingRule>,
    #[serde(default)]
    pub terrain_tile_variations: BTreeMap<String, TerrainTileVariation>,
    #[serde(default)]
    pub random_groups: BTreeMap<String, TerrainRandomGroup>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditorObject {
    pub id: String,
    pub kind: String,
    pub parent: Option<String>,
    pub transform: Transform,
    pub properties: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditorRegion {
    pub id: String,
    pub name: String,
    pub center: litd_engine::math::Vec3,
    pub half_extents: litd_engine::math::Vec3,
    pub properties: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditorTerrainStamp {
    pub id: String,
    pub kind: String,
    pub transform: Transform,
    pub width_tiles: u32,
    pub height_tiles: u32,
    pub height_delta: f32,
    pub properties: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionSet {
    pub selected_ids: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub label: String,
    pub calyx_revision_id: String,
    pub before: EditorDocument,
    pub after: EditorDocument,
    #[serde(default)]
    pub before_snapshot_seq: Option<u64>,
    #[serde(default)]
    pub after_snapshot_seq: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UndoRedoStack {
    pub undo: Vec<HistoryEntry>,
    pub redo: Vec<HistoryEntry>,
    pub max_entries: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutosaveRecord {
    pub calyx_document_id: String,
    pub calyx_revision_id: String,
    pub stable_fingerprint: String,
    pub stable_ron: String,
    pub pending_changes: bool,
}

impl EditorDocument {
    pub fn new(
        calyx_document_id: impl Into<String>,
        revision_id: impl Into<String>,
    ) -> Result<Self, EngineError> {
        let document = Self {
            calyx_document_id: calyx_document_id.into(),
            revision_id: revision_id.into(),
            world_properties: EditorWorldProperties::default(),
            play_camera_config: PlayCameraConfig::default(),
            asset_products: BTreeMap::new(),
            objects: BTreeMap::new(),
            regions: BTreeMap::new(),
            terrain_stamps: BTreeMap::new(),
            terrain_cells: BTreeMap::new(),
            terrain_pathing_overrides: BTreeMap::new(),
            terrain_tile_pathing_rules: BTreeMap::new(),
            terrain_tile_variations: BTreeMap::new(),
            random_groups: BTreeMap::new(),
        };
        document.validate()?;
        Ok(document)
    }

    pub fn upsert_object(&mut self, object: EditorObject) -> Result<(), EngineError> {
        object.validate()?;
        self.objects.insert(object.id.clone(), object);
        Ok(())
    }

    pub fn remove_object(&mut self, id: &str) -> Result<EditorObject, EngineError> {
        self.objects.remove(id).ok_or_else(|| {
            invalid_history_error("document.objects", format!("missing object {id}"))
        })
    }

    pub fn upsert_region(&mut self, region: EditorRegion) -> Result<(), EngineError> {
        region.validate()?;
        self.regions.insert(region.id.clone(), region);
        Ok(())
    }

    pub fn upsert_terrain_stamp(&mut self, stamp: EditorTerrainStamp) -> Result<(), EngineError> {
        stamp.validate()?;
        self.terrain_stamps.insert(stamp.id.clone(), stamp);
        Ok(())
    }

    pub fn upsert_terrain_cell(&mut self, cell: EditorTerrainCell) -> Result<(), EngineError> {
        cell.validate()?;
        self.terrain_cells.insert(cell.id.clone(), cell);
        Ok(())
    }

    pub fn upsert_terrain_tile_variation(
        &mut self,
        tile: TerrainTileVariation,
    ) -> Result<(), EngineError> {
        tile.validate()?;
        self.terrain_tile_variations.insert(tile.id.clone(), tile);
        Ok(())
    }

    pub fn upsert_random_group(&mut self, group: TerrainRandomGroup) -> Result<(), EngineError> {
        group.validate()?;
        self.random_groups.insert(group.id.clone(), group);
        Ok(())
    }

    pub fn validate(&self) -> Result<(), EngineError> {
        if self.calyx_document_id.trim().is_empty() || self.revision_id.trim().is_empty() {
            return invalid_history(
                "document.calyx",
                "document and revision ids must be non-empty",
            );
        }
        self.world_properties.validate()?;
        self.play_camera_config.validate()?;
        for (product_id, product) in &self.asset_products {
            if product_id != &product.product_id {
                return invalid_history(
                    "document.asset_products",
                    format!("map key {product_id} does not match product_id"),
                );
            }
            product.validate()?;
        }
        for object in self.objects.values() {
            object.validate()?;
            validate_model_assignment(&object.id, &object.properties, &self.asset_products)?;
            if let Some(parent) = &object.parent {
                if !self.objects.contains_key(parent) {
                    return invalid_history(
                        "document.parent",
                        format!("object {} references missing parent {parent}", object.id),
                    );
                }
            }
        }
        for region in self.regions.values() {
            region.validate()?;
        }
        for stamp in self.terrain_stamps.values() {
            stamp.validate()?;
        }
        validate_terrain_cells(&self.terrain_cells, &self.terrain_tile_variations)?;
        validate_terrain_pathing(self)?;
        validate_tile_variations(&self.terrain_tile_variations)?;
        validate_random_groups(&self.random_groups)?;
        Ok(())
    }

    pub fn set_play_camera_config(&mut self, config: PlayCameraConfig) -> Result<(), EngineError> {
        config.validate()?;
        self.play_camera_config = config;
        self.validate()
    }
}

impl EditorObject {
    pub fn new(
        id: impl Into<String>,
        kind: impl Into<String>,
        parent: Option<String>,
        transform: Transform,
    ) -> Self {
        Self {
            id: id.into(),
            kind: kind.into(),
            parent,
            transform,
            properties: BTreeMap::new(),
        }
    }

    pub fn with_property(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.properties.insert(key.into(), value.into());
        self
    }

    fn validate(&self) -> Result<(), EngineError> {
        if self.id.trim().is_empty() || self.kind.trim().is_empty() {
            return invalid_history("object", "id and kind must be non-empty");
        }
        if !self.transform.translation.is_finite()
            || !self.transform.rotation.is_finite()
            || !self.transform.scale.is_finite()
        {
            return invalid_history("object.transform", "transform must be finite");
        }
        Ok(())
    }
}

impl EditorRegion {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        center: litd_engine::math::Vec3,
        half_extents: litd_engine::math::Vec3,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            center,
            half_extents,
            properties: BTreeMap::new(),
        }
    }

    pub fn with_property(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.properties.insert(key.into(), value.into());
        self
    }

    fn validate(&self) -> Result<(), EngineError> {
        if self.id.trim().is_empty() || self.name.trim().is_empty() {
            return invalid_history("region", "id and name must be non-empty");
        }
        if !self.center.is_finite() || !self.half_extents.is_finite() {
            return invalid_history("region.bounds", "center and half_extents must be finite");
        }
        if self.half_extents.x <= 0.0 || self.half_extents.y <= 0.0 || self.half_extents.z <= 0.0 {
            return invalid_history("region.bounds", "half_extents must be positive");
        }
        Ok(())
    }
}

impl EditorTerrainStamp {
    pub fn new(
        id: impl Into<String>,
        kind: impl Into<String>,
        transform: Transform,
        width_tiles: u32,
        height_tiles: u32,
        height_delta: f32,
    ) -> Self {
        Self {
            id: id.into(),
            kind: kind.into(),
            transform,
            width_tiles,
            height_tiles,
            height_delta,
            properties: BTreeMap::new(),
        }
    }

    pub fn with_property(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.properties.insert(key.into(), value.into());
        self
    }

    fn validate(&self) -> Result<(), EngineError> {
        if self.id.trim().is_empty() || self.kind.trim().is_empty() {
            return invalid_history("terrain_stamp", "id and kind must be non-empty");
        }
        if self.width_tiles == 0 || self.height_tiles == 0 {
            return invalid_history("terrain_stamp.size", "width and height must be positive");
        }
        if !self.height_delta.is_finite() {
            return invalid_history("terrain_stamp.height_delta", "must be finite");
        }
        if !self.transform.translation.is_finite()
            || !self.transform.rotation.is_finite()
            || !self.transform.scale.is_finite()
        {
            return invalid_history("terrain_stamp.transform", "transform must be finite");
        }
        Ok(())
    }
}

impl SelectionSet {
    pub fn select_many(&mut self, ids: impl IntoIterator<Item = impl Into<String>>) {
        for id in ids {
            self.selected_ids.insert(id.into());
        }
    }

    pub fn toggle(&mut self, id: impl Into<String>) {
        let id = id.into();
        if !self.selected_ids.remove(&id) {
            self.selected_ids.insert(id);
        }
    }

    pub fn clear(&mut self) {
        self.selected_ids.clear();
    }

    pub fn summary(&self) -> String {
        self.selected_ids
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join("|")
    }
}

impl UndoRedoStack {
    pub fn new(max_entries: usize) -> Result<Self, EngineError> {
        if max_entries == 0 {
            return invalid_history("history.max_entries", "must be greater than zero");
        }
        Ok(Self {
            undo: Vec::new(),
            redo: Vec::new(),
            max_entries,
        })
    }

    pub fn record(
        &mut self,
        label: impl Into<String>,
        before: EditorDocument,
        after: EditorDocument,
    ) -> Result<(), EngineError> {
        before.validate()?;
        after.validate()?;
        let entry = HistoryEntry {
            label: label.into(),
            calyx_revision_id: after.revision_id.clone(),
            before,
            after,
            before_snapshot_seq: None,
            after_snapshot_seq: None,
        };
        self.undo.push(entry);
        self.redo.clear();
        if self.undo.len() > self.max_entries {
            self.undo.remove(0);
        }
        Ok(())
    }

    pub fn record_with_mvcc(
        &mut self,
        store: &EditorStateStore,
        label: impl Into<String>,
        before: EditorDocument,
        after: EditorDocument,
    ) -> Result<(), EngineError> {
        before.validate()?;
        after.validate()?;
        if before.calyx_document_id != after.calyx_document_id {
            return invalid_history("mvcc.document", "before and after document ids must match");
        }
        let before_seq = write_history_snapshot(store, &before)?;
        let after_seq = write_history_snapshot(store, &after)?;
        let entry = HistoryEntry {
            label: label.into(),
            calyx_revision_id: after.revision_id.clone(),
            before,
            after,
            before_snapshot_seq: Some(before_seq),
            after_snapshot_seq: Some(after_seq),
        };
        self.undo.push(entry);
        self.redo.clear();
        if self.undo.len() > self.max_entries {
            self.undo.remove(0);
        }
        Ok(())
    }

    pub fn undo(&mut self, document: &mut EditorDocument) -> Result<Option<String>, EngineError> {
        let Some(entry) = self.undo.pop() else {
            return Ok(None);
        };
        *document = entry.before.clone();
        self.redo.push(entry.clone());
        Ok(Some(entry.label))
    }

    pub fn redo(&mut self, document: &mut EditorDocument) -> Result<Option<String>, EngineError> {
        let Some(entry) = self.redo.pop() else {
            return Ok(None);
        };
        *document = entry.after.clone();
        self.undo.push(entry.clone());
        Ok(Some(entry.label))
    }

    pub fn undo_from_mvcc(
        &mut self,
        store: &EditorStateStore,
        document: &mut EditorDocument,
    ) -> Result<Option<String>, EngineError> {
        let Some(entry) = self.undo.pop() else {
            return Ok(None);
        };
        let seq = entry
            .before_snapshot_seq
            .ok_or_else(|| invalid_history_error("mvcc", "undo entry missing before seq"))?;
        *document = read_history_snapshot(store, &entry.before.calyx_document_id, seq)?;
        self.redo.push(entry.clone());
        Ok(Some(entry.label))
    }

    pub fn redo_from_mvcc(
        &mut self,
        store: &EditorStateStore,
        document: &mut EditorDocument,
    ) -> Result<Option<String>, EngineError> {
        let Some(entry) = self.redo.pop() else {
            return Ok(None);
        };
        let seq = entry
            .after_snapshot_seq
            .ok_or_else(|| invalid_history_error("mvcc", "redo entry missing after seq"))?;
        *document = read_history_snapshot(store, &entry.after.calyx_document_id, seq)?;
        self.undo.push(entry.clone());
        Ok(Some(entry.label))
    }
}

fn write_history_snapshot(
    store: &EditorStateStore,
    document: &EditorDocument,
) -> Result<u64, EngineError> {
    let bytes =
        serde_json::to_vec_pretty(document).map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: format!("serialize history snapshot: {error}"),
        })?;
    Ok(store
        .put_history_bytes(&document.calyx_document_id, &bytes)?
        .seq)
}

fn read_history_snapshot(
    store: &EditorStateStore,
    document_id: &str,
    seq: u64,
) -> Result<EditorDocument, EngineError> {
    let bytes = store
        .read_history_bytes_at(document_id, seq)?
        .ok_or_else(|| invalid_history_error("mvcc", "history snapshot missing"))?;
    let document = serde_json::from_slice::<EditorDocument>(&bytes).map_err(|error| {
        EngineError::SerializationFailed {
            format: "json",
            reason: format!("parse history snapshot: {error}"),
        }
    })?;
    document.validate()?;
    Ok(document)
}

pub fn autosave_record(
    document: &EditorDocument,
    pending_changes: bool,
) -> Result<AutosaveRecord, EngineError> {
    let stable_ron = to_stable_ron(document)?;
    Ok(AutosaveRecord {
        calyx_document_id: document.calyx_document_id.clone(),
        calyx_revision_id: document.revision_id.clone(),
        stable_fingerprint: litd_hash::fnv1a64_hex(stable_ron.as_bytes()),
        stable_ron,
        pending_changes,
    })
}

pub fn to_stable_ron<T: Serialize>(value: &T) -> Result<String, EngineError> {
    litd_hash::to_stable_ron(value).map_err(|error| EngineError::SerializationFailed {
        format: "ron",
        reason: error.to_string(),
    })
}

pub fn stable_fingerprint<T: Serialize>(value: &T) -> Result<String, EngineError> {
    litd_hash::stable_fingerprint(value).map_err(|error| EngineError::SerializationFailed {
        format: "ron",
        reason: error.to_string(),
    })
}

fn invalid_history<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(invalid_history_error(field, reason))
}

fn invalid_history_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.history.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
