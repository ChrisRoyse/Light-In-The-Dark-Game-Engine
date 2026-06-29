use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
};

use litd_engine::EngineError;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::asset_scene::EditorFoliageReport;
use crate::asset_scene_foliage_brush::FoliageBrushApplyStats;

const RECORD_KIND: &str = "litd.editor.foliage_tileset_config";
const SCHEMA_VERSION: u32 = 1;
const DEFAULT_CONFIG_RELATIVE_PATH: &str =
    "crates/litd-editor/assets/foliage/stylized_nature_ed11_v1.json";
const CONFIG_ENV: &str = "LITD_EDITOR_FOLIAGE_CONFIG";

#[derive(Debug, Clone)]
pub struct EditorFoliageConfig {
    pub schema_version: u32,
    pub config_id: String,
    pub tileset_id: String,
    pub source_issue: u32,
    pub density_scale: f32,
    pub source_relative_path: String,
    pub source_sha256: String,
    pub brush: FoliageBrushApplyStats,
    pub prototypes: Vec<FoliagePrototypeDefinition>,
    pub patches: Vec<FoliagePatchDefinition>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FoliagePrototypeDefinition {
    pub prototype_id: String,
    pub render_mode: String,
    pub mesh_asset: String,
    pub material_id: String,
    pub use_gpu_instancing: bool,
    pub density_per_1000_units: f32,
    pub minimum_spacing: f32,
    pub min_height: f32,
    pub max_height: f32,
    pub min_width: f32,
    pub max_width: f32,
    pub align_to_ground: bool,
    pub wind_strength: f32,
    pub cull_start: f32,
    pub cull_end: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FoliagePatchDefinition {
    pub prototype_id: String,
    pub center_xz: [f32; 2],
    pub radius: f32,
    pub target_clumps: u32,
    pub yaw_degrees: f32,
    pub height: f32,
    pub color: [f32; 4],
}

#[derive(Debug, Deserialize)]
struct RawFoliageConfig {
    schema_version: u32,
    record_kind: String,
    config_id: String,
    tileset_id: String,
    source_issue: u32,
    density_scale: f32,
    prototypes: Vec<FoliagePrototypeDefinition>,
    patches: Vec<RawFoliagePatchDefinition>,
}

#[derive(Debug, Deserialize)]
struct RawFoliagePatchDefinition {
    prototype_id: String,
    center_xz: [f32; 2],
    radius: f32,
    target_clumps: u32,
    yaw_degrees: f32,
    height: f32,
    color: [f32; 4],
}

impl EditorFoliageConfig {
    pub fn target_clump_count(&self) -> u32 {
        self.patches.iter().map(|patch| patch.target_clumps).sum()
    }

    pub fn gpu_instancing_required(&self) -> bool {
        self.prototypes
            .iter()
            .all(|prototype| prototype.use_gpu_instancing)
    }

    pub fn render_mode_summary(&self) -> String {
        self.prototypes
            .iter()
            .map(|prototype| format!("{}:{}", prototype.prototype_id, prototype.render_mode))
            .collect::<Vec<_>>()
            .join("|")
    }

    pub fn cull_range_summary(&self) -> String {
        let start = self
            .prototypes
            .iter()
            .map(|prototype| prototype.cull_start)
            .fold(f32::INFINITY, f32::min);
        let end = self
            .prototypes
            .iter()
            .map(|prototype| prototype.cull_end)
            .fold(f32::NEG_INFINITY, f32::max);
        format!("{start:.1}..{end:.1}")
    }

    pub fn to_report(
        &self,
        placed_clump_count: u32,
        foliage_index_count: u32,
    ) -> EditorFoliageReport {
        EditorFoliageReport {
            config_id: self.config_id.clone(),
            tileset_id: self.tileset_id.clone(),
            source_relative_path: self.source_relative_path.clone(),
            source_sha256: self.source_sha256.clone(),
            brush_state_present: self.brush.state_present,
            brush_state_source_path: self.brush.state_source_path.clone(),
            brush_state_sha256: self.brush.state_sha256.clone(),
            brush_stamp_count: self.brush.stamp_count,
            brush_add_stamp_count: self.brush.add_stamp_count,
            brush_erase_stamp_count: self.brush.erase_stamp_count,
            brush_added_patch_count: self.brush.added_patch_count,
            brush_erased_patch_count: self.brush.erased_patch_count,
            schema_version: self.schema_version,
            source_issue: self.source_issue,
            prototype_count: self.prototypes.len(),
            patch_count: self.patches.len(),
            target_clump_count: self.target_clump_count(),
            placed_clump_count,
            foliage_index_count,
            density_scale: self.density_scale,
            gpu_instancing_required: self.gpu_instancing_required(),
            render_mode_summary: self.render_mode_summary(),
            cull_range_summary: self.cull_range_summary(),
        }
    }
}

pub fn load_default_foliage_config() -> Result<EditorFoliageConfig, EngineError> {
    let path = match env::var(CONFIG_ENV) {
        Ok(value) if value.trim().is_empty() => {
            return foliage_error("path.env", "LITD_EDITOR_FOLIAGE_CONFIG is empty");
        }
        Ok(value) => absolute_or_workspace_relative(PathBuf::from(value)),
        Err(env::VarError::NotPresent) => default_foliage_config_path(),
        Err(error) => {
            return foliage_error("path.env", format!("LITD_EDITOR_FOLIAGE_CONFIG: {error}"));
        }
    };
    load_foliage_config(path)
}

pub fn default_foliage_config_path() -> PathBuf {
    workspace_root().join(DEFAULT_CONFIG_RELATIVE_PATH)
}

pub fn load_foliage_config(path: impl AsRef<Path>) -> Result<EditorFoliageConfig, EngineError> {
    let path = path.as_ref();
    let text = fs::read_to_string(path).map_err(|error| EngineError::UiRenderInvalidConfig {
        field: "editor.asset_scene.foliage_config.read".to_string(),
        reason: format!("read {}: {error}", path.display()),
    })?;
    if text.trim().is_empty() {
        return foliage_error(
            "records",
            format!("foliage config is empty: {}", path.display()),
        );
    }
    let raw = serde_json::from_str::<RawFoliageConfig>(&text).map_err(|error| {
        EngineError::SerializationFailed {
            format: "json",
            reason: format!("parse {}: {error}", path.display()),
        }
    })?;
    let source_sha256 = format!("{:x}", Sha256::digest(text.as_bytes()));
    let source_relative_path = path
        .strip_prefix(workspace_root())
        .map(|relative| relative.display().to_string())
        .unwrap_or_else(|_| path.display().to_string())
        .replace('\\', "/");
    build_config(raw, source_relative_path, source_sha256)
}

fn build_config(
    raw: RawFoliageConfig,
    source_relative_path: String,
    source_sha256: String,
) -> Result<EditorFoliageConfig, EngineError> {
    if raw.schema_version != SCHEMA_VERSION {
        return foliage_error(
            "schema_version",
            format!(
                "{} has schema_version {}, expected {SCHEMA_VERSION}",
                source_relative_path, raw.schema_version
            ),
        );
    }
    if raw.record_kind != RECORD_KIND {
        return foliage_error(
            "record_kind",
            format!(
                "{} has record_kind '{}', expected '{RECORD_KIND}'",
                source_relative_path, raw.record_kind
            ),
        );
    }
    validate_id("config_id", &raw.config_id)?;
    validate_id("tileset_id", &raw.tileset_id)?;
    if raw.source_issue != 1271 {
        return foliage_error("source_issue", "foliage config must bind to #1271");
    }
    validate_positive("density_scale", raw.density_scale)?;
    if raw.prototypes.is_empty() || raw.patches.is_empty() {
        return foliage_error("records", "foliage config requires prototypes and patches");
    }
    let prototype_ids = validate_prototypes(&raw.prototypes)?;
    let patches = validate_patches(raw.patches, &prototype_ids, &raw.prototypes)?;
    Ok(EditorFoliageConfig {
        schema_version: raw.schema_version,
        config_id: raw.config_id,
        tileset_id: raw.tileset_id,
        source_issue: raw.source_issue,
        density_scale: raw.density_scale,
        source_relative_path,
        source_sha256,
        brush: FoliageBrushApplyStats::default(),
        prototypes: raw.prototypes,
        patches,
    })
}

fn validate_prototypes(
    prototypes: &[FoliagePrototypeDefinition],
) -> Result<BTreeSet<String>, EngineError> {
    let mut ids = BTreeSet::new();
    for prototype in prototypes {
        validate_id("prototype.prototype_id", &prototype.prototype_id)?;
        if !ids.insert(prototype.prototype_id.clone()) {
            return foliage_error(
                "prototype.prototype_id",
                format!("duplicate foliage prototype '{}'", prototype.prototype_id),
            );
        }
        validate_id("prototype.render_mode", &prototype.render_mode)?;
        if prototype.render_mode != "instanced_billboard_cross"
            && prototype.render_mode != "instanced_mesh"
        {
            return foliage_error(
                "prototype.render_mode",
                format!(
                    "{} uses unsupported render_mode '{}'",
                    prototype.prototype_id, prototype.render_mode
                ),
            );
        }
        validate_id("prototype.mesh_asset", &prototype.mesh_asset)?;
        validate_id("prototype.material_id", &prototype.material_id)?;
        validate_positive(
            "prototype.density_per_1000_units",
            prototype.density_per_1000_units,
        )?;
        validate_positive("prototype.minimum_spacing", prototype.minimum_spacing)?;
        validate_ordered_pair(
            "prototype.height",
            prototype.min_height,
            prototype.max_height,
        )?;
        validate_ordered_pair("prototype.width", prototype.min_width, prototype.max_width)?;
        validate_finite("prototype.wind_strength", prototype.wind_strength)?;
        validate_ordered_pair("prototype.cull", prototype.cull_start, prototype.cull_end)?;
        if !prototype.use_gpu_instancing {
            return foliage_error(
                "prototype.use_gpu_instancing",
                format!("{} must require GPU instancing", prototype.prototype_id),
            );
        }
        if !prototype.align_to_ground {
            return foliage_error(
                "prototype.align_to_ground",
                format!("{} must align to terrain normals", prototype.prototype_id),
            );
        }
    }
    Ok(ids)
}

fn validate_patches(
    patches: Vec<RawFoliagePatchDefinition>,
    prototype_ids: &BTreeSet<String>,
    prototypes: &[FoliagePrototypeDefinition],
) -> Result<Vec<FoliagePatchDefinition>, EngineError> {
    let mut validated = Vec::with_capacity(patches.len());
    for patch in patches {
        if !prototype_ids.contains(&patch.prototype_id) {
            return foliage_error(
                "patch.prototype_id",
                format!(
                    "patch references unknown prototype '{}'",
                    patch.prototype_id
                ),
            );
        }
        validate_xz("patch.center_xz", patch.center_xz)?;
        validate_positive("patch.radius", patch.radius)?;
        if patch.target_clumps == 0 || patch.target_clumps > 32 {
            return foliage_error(
                "patch.target_clumps",
                "patch target_clumps must be in 1..=32",
            );
        }
        validate_finite("patch.yaw_degrees", patch.yaw_degrees)?;
        let prototype = prototypes
            .iter()
            .find(|prototype| prototype.prototype_id == patch.prototype_id)
            .expect("prototype existence was checked above");
        if patch.height < prototype.min_height || patch.height > prototype.max_height {
            return foliage_error(
                "patch.height",
                format!(
                    "{} height {:.2} is outside prototype range {:.2}..{:.2}",
                    patch.prototype_id, patch.height, prototype.min_height, prototype.max_height
                ),
            );
        }
        if patch
            .color
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0 || *value > 1.0)
        {
            return foliage_error("patch.color", "patch color must be finite 0..1 RGBA");
        }
        validated.push(FoliagePatchDefinition {
            prototype_id: patch.prototype_id,
            center_xz: patch.center_xz,
            radius: patch.radius,
            target_clumps: patch.target_clumps,
            yaw_degrees: patch.yaw_degrees,
            height: patch.height,
            color: patch.color,
        });
    }
    Ok(validated)
}

fn validate_id(field: &'static str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() {
        return foliage_error(field, "value must be non-empty");
    }
    Ok(())
}

fn validate_xz(field: &'static str, value: [f32; 2]) -> Result<(), EngineError> {
    if value.iter().any(|coord| !coord.is_finite()) {
        return foliage_error(field, "coordinates must be finite");
    }
    Ok(())
}

fn validate_positive(field: &'static str, value: f32) -> Result<(), EngineError> {
    if !value.is_finite() || value <= 0.0 {
        return foliage_error(field, "value must be finite and positive");
    }
    Ok(())
}

fn validate_finite(field: &'static str, value: f32) -> Result<(), EngineError> {
    if !value.is_finite() {
        return foliage_error(field, "value must be finite");
    }
    Ok(())
}

fn validate_ordered_pair(field: &'static str, min: f32, max: f32) -> Result<(), EngineError> {
    if !min.is_finite() || !max.is_finite() || min <= 0.0 || max <= min {
        return foliage_error(field, "range must be finite, positive, and ordered");
    }
    Ok(())
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("litd-editor must live under the workspace crates directory")
        .to_path_buf()
}

fn absolute_or_workspace_relative(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        workspace_root().join(path)
    }
}

fn foliage_error<T>(field: impl Into<String>, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.asset_scene.foliage_config.{}", field.into()),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "asset_scene_foliage_config_tests.rs"]
mod tests;
