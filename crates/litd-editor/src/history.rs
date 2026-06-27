//! Undo/redo, autosave, selection, clipboard, and diff-stable editor documents.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use litd_engine::{EngineError, math::Transform};

use crate::asset_products::{AssetProduct, validate_model_assignment};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditorDocument {
    pub calyx_document_id: String,
    pub revision_id: String,
    #[serde(default)]
    pub asset_products: BTreeMap<String, AssetProduct>,
    pub objects: BTreeMap<String, EditorObject>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditorObject {
    pub id: String,
    pub kind: String,
    pub parent: Option<String>,
    pub transform: Transform,
    pub properties: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionSet {
    pub selected_ids: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipboardPayload {
    pub source_calyx_document_id: String,
    pub objects: Vec<EditorObject>,
    pub fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub label: String,
    pub calyx_revision_id: String,
    pub before: EditorDocument,
    pub after: EditorDocument,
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
            asset_products: BTreeMap::new(),
            objects: BTreeMap::new(),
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

    pub fn validate(&self) -> Result<(), EngineError> {
        if self.calyx_document_id.trim().is_empty() || self.revision_id.trim().is_empty() {
            return invalid_history(
                "document.calyx",
                "document and revision ids must be non-empty",
            );
        }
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
        Ok(())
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
}

pub fn copy_selection(
    document: &EditorDocument,
    selection: &SelectionSet,
) -> Result<ClipboardPayload, EngineError> {
    document.validate()?;
    let mut objects = Vec::with_capacity(selection.selected_ids.len());
    for id in &selection.selected_ids {
        objects.push(document.objects.get(id).cloned().ok_or_else(|| {
            invalid_history_error("clipboard.selection", format!("missing {id}"))
        })?);
    }
    let fingerprint = stable_fingerprint(&objects)?;
    Ok(ClipboardPayload {
        source_calyx_document_id: document.calyx_document_id.clone(),
        objects,
        fingerprint,
    })
}

pub fn paste_clipboard(
    document: &mut EditorDocument,
    clipboard: &ClipboardPayload,
    suffix: &str,
) -> Result<Vec<String>, EngineError> {
    if suffix.trim().is_empty() {
        return invalid_history("clipboard.suffix", "must be non-empty");
    }
    let mut id_map = BTreeMap::new();
    for object in &clipboard.objects {
        id_map.insert(object.id.clone(), format!("{}{}", object.id, suffix));
    }
    let mut pasted = Vec::new();
    for object in &clipboard.objects {
        let mut copy = object.clone();
        copy.id = id_map[&object.id].clone();
        if let Some(parent) = &copy.parent {
            copy.parent = id_map.get(parent).cloned().or_else(|| Some(parent.clone()));
        }
        document.upsert_object(copy.clone())?;
        pasted.push(copy.id);
    }
    Ok(pasted)
}

pub fn autosave_record(
    document: &EditorDocument,
    pending_changes: bool,
) -> Result<AutosaveRecord, EngineError> {
    let stable_ron = to_stable_ron(document)?;
    Ok(AutosaveRecord {
        calyx_document_id: document.calyx_document_id.clone(),
        calyx_revision_id: document.revision_id.clone(),
        stable_fingerprint: fingerprint_bytes(stable_ron.as_bytes()),
        stable_ron,
        pending_changes,
    })
}

pub fn to_stable_ron<T: Serialize>(value: &T) -> Result<String, EngineError> {
    ron::ser::to_string_pretty(
        value,
        ron::ser::PrettyConfig::default()
            .new_line("\n".to_string())
            .indentor("  ".to_string())
            .compact_arrays(true),
    )
    .map_err(|error| EngineError::SerializationFailed {
        format: "ron",
        reason: error.to_string(),
    })
}

pub fn stable_fingerprint<T: Serialize>(value: &T) -> Result<String, EngineError> {
    Ok(fingerprint_bytes(to_stable_ron(value)?.as_bytes()))
}

fn fingerprint_bytes(bytes: &[u8]) -> String {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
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
