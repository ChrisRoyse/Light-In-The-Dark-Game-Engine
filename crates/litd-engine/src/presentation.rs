//! One-way extraction from deterministic sim snapshots into presentation/render data.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    EngineError,
    math::{Aabb, FixedVec3, Transform, Vec3},
    render::batching::{RenderInstance, ScreenRect},
    sim::SimBodyId,
    sim_replay::SimSnapshot,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresentationBodyStyle {
    pub body_id: SimBodyId,
    pub mesh_id: String,
    pub material_id: String,
    pub half_extents: Vec3,
    pub screen_rect: ScreenRect,
    pub nearest_depth: f32,
    pub index_count: u32,
}

impl PresentationBodyStyle {
    pub fn validate(&self, index: usize) -> Result<(), EngineError> {
        if self.mesh_id.trim().is_empty() {
            return invalid_presentation(format!("styles[{index}].mesh_id"), "must be non-empty");
        }
        if self.material_id.trim().is_empty() {
            return invalid_presentation(
                format!("styles[{index}].material_id"),
                "must be non-empty",
            );
        }
        if !self.half_extents.is_finite()
            || self.half_extents.x <= 0.0
            || self.half_extents.y <= 0.0
            || self.half_extents.z <= 0.0
        {
            return invalid_presentation(
                format!("styles[{index}].half_extents"),
                "must be finite and positive on every axis",
            );
        }
        if self.index_count == 0 {
            return invalid_presentation(
                format!("styles[{index}].index_count"),
                "must be non-zero",
            );
        }
        if !self.screen_rect.min.is_finite()
            || !self.screen_rect.max.is_finite()
            || self.screen_rect.min.x < 0.0
            || self.screen_rect.min.y < 0.0
            || self.screen_rect.max.x > 1.0
            || self.screen_rect.max.y > 1.0
            || self.screen_rect.min.x > self.screen_rect.max.x
            || self.screen_rect.min.y > self.screen_rect.max.y
        {
            return invalid_presentation(
                format!("styles[{index}].screen_rect"),
                "must be finite, normalized, and ordered inside 0..=1",
            );
        }
        if !self.nearest_depth.is_finite() || !(0.0..=1.0).contains(&self.nearest_depth) {
            return invalid_presentation(
                format!("styles[{index}].nearest_depth"),
                "must be finite and normalized inside 0..=1",
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresentationInstance {
    pub body_id: SimBodyId,
    pub transform: Transform,
    pub velocity: Vec3,
    pub render_instance: RenderInstance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresentationFrame {
    pub source_tick: u64,
    pub source_state_hash: u64,
    pub instances: Vec<PresentationInstance>,
}

impl PresentationFrame {
    pub fn render_instances(&self) -> Vec<RenderInstance> {
        self.instances
            .iter()
            .map(|instance| instance.render_instance.clone())
            .collect()
    }
}

pub fn extract_presentation_frame(
    snapshot: &SimSnapshot,
    styles: &[PresentationBodyStyle],
) -> Result<PresentationFrame, EngineError> {
    let mut style_by_body = BTreeMap::new();
    for (index, style) in styles.iter().enumerate() {
        style.validate(index)?;
        if style_by_body.insert(style.body_id.index(), style).is_some() {
            return invalid_presentation(
                format!("styles[{index}].body_id"),
                "must be unique per sim body",
            );
        }
    }

    let mut instances = Vec::with_capacity(snapshot.bodies.len());
    for body in &snapshot.bodies {
        let style = style_by_body
            .get(&body.id.index())
            .copied()
            .ok_or_else(|| {
                invalid_presentation_error(
                    "styles",
                    format!("missing presentation style for body {}", body.id.index()),
                )
            })?;
        let translation = fixed_vec3_to_vec3(body.position);
        let velocity = fixed_vec3_to_vec3(body.velocity);
        let world_bounds = Aabb::from_center_half_extents(translation, style.half_extents)?;
        let render_instance = RenderInstance {
            id: u64::from(body.id.index()) + 1,
            mesh_id: style.mesh_id.clone(),
            material_id: style.material_id.clone(),
            world_bounds,
            screen_rect: style.screen_rect,
            nearest_depth: style.nearest_depth,
            index_count: style.index_count,
        };
        render_instance.validate(instances.len())?;
        instances.push(PresentationInstance {
            body_id: body.id,
            transform: Transform::from_translation(translation),
            velocity,
            render_instance,
        });
    }

    Ok(PresentationFrame {
        source_tick: snapshot.tick,
        source_state_hash: snapshot.state_hash,
        instances,
    })
}

fn fixed_vec3_to_vec3(value: FixedVec3) -> Vec3 {
    Vec3::new(
        value.x.to_f64() as f32,
        value.y.to_f64() as f32,
        value.z.to_f64() as f32,
    )
}

fn invalid_presentation<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(invalid_presentation_error(field, reason))
}

fn invalid_presentation_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::BatchingInvalidConfig {
        field: format!("presentation.{}", field.into()),
        reason: reason.into(),
    }
}
