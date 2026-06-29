use std::ops::Range;

use crate::EngineError;

use super::world_error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorWorldSceneLayerKind {
    Foliage,
}

impl EditorWorldSceneLayerKind {
    fn label(self) -> &'static str {
        match self {
            Self::Foliage => "foliage",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorWorldSceneLayer {
    pub kind: EditorWorldSceneLayerKind,
    pub start_index: u32,
    pub index_count: u32,
}

impl EditorWorldSceneLayer {
    pub fn new(kind: EditorWorldSceneLayerKind, start_index: u32, index_count: u32) -> Self {
        Self {
            kind,
            start_index,
            index_count,
        }
    }

    pub fn end_index(self) -> u32 {
        self.start_index.saturating_add(self.index_count)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorWorldLayerVisibility {
    pub foliage: bool,
}

impl Default for EditorWorldLayerVisibility {
    fn default() -> Self {
        Self { foliage: true }
    }
}

impl EditorWorldLayerVisibility {
    pub fn summary(self) -> String {
        format!("foliage={}", self.foliage)
    }

    pub fn is_visible(self, kind: EditorWorldSceneLayerKind) -> bool {
        match kind {
            EditorWorldSceneLayerKind::Foliage => self.foliage,
        }
    }
}

pub(super) fn validate_scene_layers(
    layers: &[EditorWorldSceneLayer],
    total_index_count: u32,
) -> Result<(), EngineError> {
    let mut previous_end = 0_u32;
    for layer in layers {
        if layer.index_count == 0 {
            return world_error(
                "reference_scene.layers",
                "layer index_count must be non-zero",
            );
        }
        if layer.start_index % 3 != 0 || layer.index_count % 3 != 0 {
            return world_error(
                "reference_scene.layers",
                format!(
                    "{} layer range must align to triangle indices",
                    layer.kind.label()
                ),
            );
        }
        let end = layer
            .start_index
            .checked_add(layer.index_count)
            .ok_or_else(|| EngineError::EditorWorldRendererInvalidConfig {
                field: "reference_scene.layers".to_string(),
                reason: format!("{} layer range overflowed u32", layer.kind.label()),
            })?;
        if end > total_index_count {
            return world_error(
                "reference_scene.layers",
                format!(
                    "{} layer range {}..{} exceeds scene index_count {}",
                    layer.kind.label(),
                    layer.start_index,
                    end,
                    total_index_count
                ),
            );
        }
        if layer.start_index < previous_end {
            return world_error(
                "reference_scene.layers",
                format!(
                    "{} layer overlaps a previous scene layer",
                    layer.kind.label()
                ),
            );
        }
        previous_end = end;
    }
    Ok(())
}

pub(super) fn visible_index_ranges(
    total_index_count: u32,
    layers: &[EditorWorldSceneLayer],
    visibility: EditorWorldLayerVisibility,
) -> Vec<Range<u32>> {
    if total_index_count == 0 {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut cursor = 0_u32;
    for layer in layers {
        if visibility.is_visible(layer.kind) {
            continue;
        }
        if cursor < layer.start_index {
            ranges.push(cursor..layer.start_index);
        }
        cursor = cursor.max(layer.end_index());
    }
    if cursor < total_index_count {
        ranges.push(cursor..total_index_count);
    }
    ranges
}

pub(super) fn hidden_index_count(
    layers: &[EditorWorldSceneLayer],
    visibility: EditorWorldLayerVisibility,
) -> u32 {
    layers
        .iter()
        .filter(|layer| !visibility.is_visible(layer.kind))
        .map(|layer| layer.index_count)
        .sum()
}

pub(super) fn hidden_layer_count(
    layers: &[EditorWorldSceneLayer],
    visibility: EditorWorldLayerVisibility,
) -> u32 {
    layers
        .iter()
        .filter(|layer| !visibility.is_visible(layer.kind))
        .count() as u32
}

pub(super) fn layer_index_count(
    layers: &[EditorWorldSceneLayer],
    kind: EditorWorldSceneLayerKind,
) -> u32 {
    layers
        .iter()
        .filter(|layer| layer.kind == kind)
        .map(|layer| layer.index_count)
        .sum()
}
