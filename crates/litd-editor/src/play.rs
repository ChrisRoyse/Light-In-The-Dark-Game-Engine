//! Play-in-editor session building and hot-reload state.

use serde::{Deserialize, Serialize};

use litd_engine::{
    EngineError,
    math::{FixedVec3, Vec2, Vec3},
    presentation::{PresentationBodyStyle, PresentationFrame, extract_presentation_frame},
    render::batching::{BatchingSettings, Frustum, ScreenRect, build_batch_plan},
    sim::{FixedTickSim, SimBodyId, SimConfig},
    sim_replay::SimSnapshot,
};

use crate::{
    asset_products::MODEL_PRODUCT_ID_PROPERTY,
    history::{EditorDocument, EditorObject, stable_fingerprint},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaySessionState {
    Stopped,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayCameraRig {
    TopDown,
    Isometric,
    OverShoulder,
    FirstPerson,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayBuildArtifact {
    pub calyx_document_id: String,
    pub source_revision_id: String,
    pub source_fingerprint: String,
    pub camera_rig: PlayCameraRig,
    pub sim_seed: u64,
    pub spawned_bodies: Vec<PlayBodyBinding>,
    pub snapshot: SimSnapshot,
    pub presentation: PresentationFrame,
    pub visible_instance_ids: Vec<u64>,
    pub draw_batches: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayBodyBinding {
    pub object_id: String,
    pub body_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotReloadPlan {
    pub old_fingerprint: String,
    pub new_fingerprint: String,
    pub needs_reload: bool,
    pub changed_object_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaySession {
    pub state: PlaySessionState,
    pub generation: u64,
    pub source_document: EditorDocument,
    pub build: PlayBuildArtifact,
}

impl PlaySession {
    pub fn start(
        document: &EditorDocument,
        camera_rig: PlayCameraRig,
    ) -> Result<Self, EngineError> {
        document.validate()?;
        Ok(Self {
            state: PlaySessionState::Running,
            generation: 0,
            source_document: document.clone(),
            build: build_play_artifact(document, camera_rig)?,
        })
    }

    pub fn hot_reload(&mut self, document: &EditorDocument) -> Result<HotReloadPlan, EngineError> {
        document.validate()?;
        let plan = plan_hot_reload(
            &self.build.source_fingerprint,
            &self.source_document,
            document,
        );
        if plan.needs_reload {
            self.build = build_play_artifact(document, self.build.camera_rig)?;
            self.source_document = document.clone();
            self.generation = self.generation.saturating_add(1);
        }
        Ok(plan)
    }

    pub fn set_camera_rig(&mut self, camera_rig: PlayCameraRig) -> Result<(), EngineError> {
        self.build = build_play_artifact(&self.source_document, camera_rig)?;
        self.generation = self.generation.saturating_add(1);
        Ok(())
    }
}

pub fn build_play_artifact(
    document: &EditorDocument,
    camera_rig: PlayCameraRig,
) -> Result<PlayBuildArtifact, EngineError> {
    document.validate()?;
    let source_fingerprint = stable_fingerprint(document)?;
    let mut sim = FixedTickSim::<16>::new(SimConfig::new(64)?, 0x1141)?;
    let mut styles = Vec::new();
    let mut bindings = Vec::new();

    for object in document
        .objects
        .values()
        .filter(|object| object.kind == "Unit")
    {
        let body_id = sim.spawn_body(
            fixed_from_translation(object),
            FixedVec3::ZERO,
            FixedVec3::ZERO,
        )?;
        styles.push(style_for(body_id, object, document)?);
        bindings.push(PlayBodyBinding {
            object_id: object.id.clone(),
            body_id: body_id.index(),
        });
    }
    if bindings.is_empty() {
        return invalid_play(
            "document.units",
            "play build requires at least one Unit object",
        );
    }

    let snapshot = SimSnapshot::capture(&sim);
    let presentation = extract_presentation_frame(&snapshot, &styles)?;
    let frustum = Frustum::orthographic(litd_engine::math::Aabb::from_center_half_extents(
        Vec3::ZERO,
        Vec3::splat(256.0),
    )?)?;
    let plan = build_batch_plan(
        BatchingSettings::default(),
        &frustum,
        &[],
        &presentation.render_instances(),
    )?;

    Ok(PlayBuildArtifact {
        calyx_document_id: document.calyx_document_id.clone(),
        source_revision_id: document.revision_id.clone(),
        source_fingerprint,
        camera_rig,
        sim_seed: 0x1141,
        spawned_bodies: bindings,
        snapshot,
        presentation,
        visible_instance_ids: plan.visible_instance_ids,
        draw_batches: plan.draw_batches.len(),
    })
}

pub fn plan_hot_reload(
    old_fingerprint: &str,
    old_document: &EditorDocument,
    new_document: &EditorDocument,
) -> HotReloadPlan {
    let new_fingerprint = stable_fingerprint(new_document).unwrap_or_default();
    let changed_object_ids = if old_fingerprint == new_fingerprint {
        Vec::new()
    } else {
        diff_changed_object_ids(old_document, new_document)
    };
    HotReloadPlan {
        old_fingerprint: old_fingerprint.to_string(),
        needs_reload: old_fingerprint != new_fingerprint,
        changed_object_ids,
        new_fingerprint,
    }
}

pub fn diff_changed_object_ids(before: &EditorDocument, after: &EditorDocument) -> Vec<String> {
    let mut ids = before
        .objects
        .keys()
        .chain(after.objects.keys())
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    ids.retain(|id| before.objects.get(id) != after.objects.get(id));
    ids.into_iter().collect()
}

fn fixed_from_translation(object: &EditorObject) -> FixedVec3 {
    let t = object.transform.translation;
    FixedVec3::from_i32s(t.x.round() as i32, t.y.round() as i32, t.z.round() as i32)
}

fn style_for(
    body_id: SimBodyId,
    object: &EditorObject,
    document: &EditorDocument,
) -> Result<PresentationBodyStyle, EngineError> {
    let product_id = object
        .properties
        .get(MODEL_PRODUCT_ID_PROPERTY)
        .ok_or_else(|| EngineError::UiRenderInvalidConfig {
            field: "editor.play.unit.model_product_id".to_string(),
            reason: format!("unit {} has no assigned model product", object.id),
        })?;
    let product = document.asset_products.get(product_id).ok_or_else(|| {
        EngineError::UiRenderInvalidConfig {
            field: "editor.play.unit.model_product".to_string(),
            reason: format!(
                "unit {} references missing model product {product_id}",
                object.id
            ),
        }
    })?;
    Ok(PresentationBodyStyle {
        body_id,
        mesh_id: product.product_id.clone(),
        material_id: object
            .properties
            .get("faction")
            .cloned()
            .unwrap_or_else(|| "default".to_string()),
        half_extents: Vec3::splat(0.5),
        screen_rect: ScreenRect::new(Vec2::new(0.42, 0.36), Vec2::new(0.58, 0.58))?,
        nearest_depth: 0.35,
        index_count: 144,
    })
}

fn invalid_play<T>(field: impl Into<String>, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.play.{}", field.into()),
        reason: reason.into(),
    })
}

#[cfg(test)]
#[path = "play_tests.rs"]
mod tests;
