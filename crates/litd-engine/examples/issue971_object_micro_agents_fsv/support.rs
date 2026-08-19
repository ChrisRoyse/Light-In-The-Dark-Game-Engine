use std::{
    fs,
    path::{Path, PathBuf},
};

use calyx_core::{Anchor, AnchorKind, AnchorValue};
use litd_engine::{
    EngineError,
    ai::{
        CalyxObjectVisualSignal, ObjectMicroAgentActivationGrade, ObjectMicroAgentBudget,
        ObjectMicroAgentDefinition, ObjectMicroAgentInput, ObjectMicroAgentState,
        ObjectMicroAgentVisualIntent, evaluate_object_micro_agents,
        validate_object_micro_agent_readback,
    },
    calyx_content::{EngineContentKind, EngineContentRecord, EngineContentSource},
    math::{Aabb, Vec3},
    render::vfx::{
        VFX_EFFECT_SCHEMA_VERSION, VfxBlendMode, VfxColor, VfxCurve, VfxCurvePoint, VfxEffectAsset,
        VfxEmitter, VfxGradient, VfxGradientStop, VfxInitializeModule, VfxOutputModule, VfxRange,
        VfxShape, VfxSpawnModule, VfxUpdateModule, VfxVelocity,
    },
    sim::SimBodyId,
};
use litd_hash::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const OBJECT_COUNT: usize = 256;
pub const MODEL_BYTES: u64 = 5 * 1024 * 1024;
pub const MODEL_ID: &str = "model.embedded.lantern_glow_5mb";
pub const VFX_EFFECT_ID: &str = "vfx.micro.lantern_glow";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddedModelBlob {
    pub path: PathBuf,
    pub model_id: String,
    pub bytes: u64,
    pub sha256: String,
    pub media_type: String,
}

pub fn write_embedded_model_blob(run_dir: &Path) -> std::io::Result<EmbeddedModelBlob> {
    let path = run_dir.join("embedded-model-lantern-glow-5mib.gguf.bin");
    let mut bytes = Vec::with_capacity(MODEL_BYTES as usize);
    for index in 0..MODEL_BYTES as usize {
        bytes.push(((index.wrapping_mul(31).wrapping_add(7)) & 0xFF) as u8);
    }
    fs::write(&path, &bytes)?;
    let metadata = fs::metadata(&path)?;
    Ok(EmbeddedModelBlob {
        path,
        model_id: MODEL_ID.to_string(),
        bytes: metadata.len(),
        sha256: sha256_hex(&bytes),
        media_type: "application/vnd.litd.embedded-object-micro-agent".to_string(),
    })
}

pub fn content(
    kind: EngineContentKind,
    id: &str,
    display: &str,
    payload: Value,
) -> EngineContentRecord {
    EngineContentRecord {
        kind,
        id: id.to_string(),
        display_name: display.to_string(),
        payload,
        source: EngineContentSource {
            path: format!("synthetic://issue971/{id}"),
            author: "issue971-fsv".to_string(),
            source_hash: sha256_hex(format!("issue971:{id}").as_bytes()),
        },
        anchors: vec![Anchor {
            kind: AnchorKind::TestPass,
            value: AnchorValue::Bool(true),
            source: "issue971_object_micro_agent_anchor".to_string(),
            observed_at: 1_786_000_000,
            confidence: 1.0,
        }],
    }
}

pub fn lantern_glow_effect() -> Result<VfxEffectAsset, EngineError> {
    Ok(VfxEffectAsset {
        schema_version: VFX_EFFECT_SCHEMA_VERSION,
        effect_id: VFX_EFFECT_ID.to_string(),
        display_name: "Embedded Lantern Glow".to_string(),
        presentation_only: true,
        emitters: vec![VfxEmitter {
            emitter_id: "emitter.lantern.glow".to_string(),
            display_name: "Lantern Glow Pulse".to_string(),
            max_particles: 8,
            local_bounds: Aabb::from_center_half_extents(Vec3::ZERO, Vec3::splat(0.8))?,
            spawn: vec![VfxSpawnModule::Burst {
                count: 8,
                time_seconds: 0.0,
            }],
            initialize: vec![
                VfxInitializeModule::Shape(VfxShape::Sphere {
                    radius_meters: 0.18,
                }),
                VfxInitializeModule::Velocity(VfxVelocity::Radial {
                    speed_meters_per_second: VfxRange::new(0.05, 0.35),
                }),
                VfxInitializeModule::Color {
                    color: VfxColor::rgba(1.0, 0.74, 0.26, 1.0),
                },
                VfxInitializeModule::Size {
                    pixels: VfxRange::new(5.0, 13.0),
                },
                VfxInitializeModule::Lifetime {
                    seconds: VfxRange::new(0.25, 0.9),
                },
            ],
            update: vec![
                VfxUpdateModule::Drag { coefficient: 0.15 },
                VfxUpdateModule::ColorOverLife {
                    gradient: VfxGradient {
                        stops: vec![
                            VfxGradientStop {
                                t: 0.0,
                                color: VfxColor::rgba(1.0, 0.84, 0.42, 1.0),
                            },
                            VfxGradientStop {
                                t: 1.0,
                                color: VfxColor::rgba(0.9, 0.32, 0.04, 0.0),
                            },
                        ],
                    },
                },
                VfxUpdateModule::SizeOverLife {
                    curve: VfxCurve {
                        points: vec![
                            VfxCurvePoint {
                                t: 0.0,
                                value: 0.35,
                            },
                            VfxCurvePoint { t: 0.5, value: 1.0 },
                            VfxCurvePoint { t: 1.0, value: 0.0 },
                        ],
                    },
                },
            ],
            output: vec![
                VfxOutputModule::Sprite {
                    material_id: "mat.object.lantern.awake".to_string(),
                    texture_atlas_slot: "atlas.objects.lantern.glow_01".to_string(),
                    blend_mode: VfxBlendMode::SoftAdditive,
                },
                VfxOutputModule::Light {
                    color: VfxColor::rgba(1.0, 0.72, 0.24, 1.0),
                    intensity_lumens: 120.0,
                    radius_meters: 1.25,
                },
            ],
        }],
    })
}

pub fn object_micro_agent_input(
    model: &EmbeddedModelBlob,
    provenance_refs: &[String],
) -> ObjectMicroAgentInput {
    ObjectMicroAgentInput {
        run_id: "issue971-object-visual-swarm".to_string(),
        world_id: "world.ashen_reach".to_string(),
        budget: ObjectMicroAgentBudget::hundreds_spawnable_defaults(),
        definitions: (0..OBJECT_COUNT)
            .map(|index| definition(index, model))
            .collect(),
        states: (0..OBJECT_COUNT)
            .map(|index| ObjectMicroAgentState {
                agent_id: format!("object.agent.{index:03}"),
                spawned_instances: 0,
                last_activation_tick: None,
            })
            .collect(),
        signals: (0..OBJECT_COUNT)
            .map(|index| signal(index, provenance_refs))
            .collect(),
    }
}

fn definition(index: usize, model: &EmbeddedModelBlob) -> ObjectMicroAgentDefinition {
    ObjectMicroAgentDefinition {
        agent_id: format!("object.agent.{index:03}"),
        object_id: format!("object.lantern.{index:03}"),
        display_name: format!("Lantern {index:03}"),
        embedded_model_id: model.model_id.clone(),
        embedded_model_bytes: model.bytes,
        embedded_model_sha256: model.sha256.clone(),
        target_body: SimBodyId::from_raw(10_000 + index as u32),
        trigger_tags: vec![
            "lantern".to_string(),
            "proximity".to_string(),
            "awake_visual".to_string(),
        ],
        ward_tags: vec![
            "lantern".to_string(),
            "proximity".to_string(),
            "awake_visual".to_string(),
        ],
        visual_intent: match index % 4 {
            0 => ObjectMicroAgentVisualIntent::Glow,
            1 => ObjectMicroAgentVisualIntent::Flicker,
            2 => ObjectMicroAgentVisualIntent::ParticlePulse,
            _ => ObjectMicroAgentVisualIntent::AwakenObject,
        },
        vfx_effect_id: VFX_EFFECT_ID.to_string(),
        material_variant: "mat.object.lantern.awake".to_string(),
        particle_budget: 8,
    }
}

fn signal(index: usize, provenance_refs: &[String]) -> CalyxObjectVisualSignal {
    let mut refs = provenance_refs.to_vec();
    refs.push(format!("calyx://signal/object/{index:03}"));
    CalyxObjectVisualSignal {
        signal_id: format!("signal.object.{index:03}"),
        world_id: "world.ashen_reach".to_string(),
        tick: 100 + index as u64,
        strength_milli: 900,
        tags: vec![
            "lantern".to_string(),
            "proximity".to_string(),
            "awake_visual".to_string(),
        ],
        summary: "Calyx proximity signal wakes embedded lantern micro-agent".to_string(),
        target_object_id: Some(format!("object.lantern.{index:03}")),
        provenance_refs: refs,
    }
}
