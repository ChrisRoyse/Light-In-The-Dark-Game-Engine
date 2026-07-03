use std::{fs, path::Path};

use kira::{
    Decibels, Mix, PlaybackRate,
    effect::{filter::FilterBuilder, reverb::ReverbBuilder},
    listener::ListenerHandle,
    sound::static_sound::StaticSoundData,
    track::{SpatialTrackBuilder, SpatialTrackDistances, SpatialTrackHandle},
};
use serde::{Deserialize, Serialize};

use super::{AudioBus, AudioTween, EngineAudio, audio_invalid, unix_ms, validate_symbol};
use crate::EngineError;

const SPEED_OF_SOUND_METERS_PER_SECOND: f32 = 343.0;
const MAX_OCCLUSION_LOSS_DB: f32 = 24.0;
const MIN_OCCLUSION_CUTOFF_HZ: f64 = 1200.0;
const MAX_OCCLUSION_CUTOFF_HZ: f64 = 20_000.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioListenerPose {
    pub position: [f32; 3],
    pub orientation_xyzw: [f32; 4],
    pub velocity: [f32; 3],
}

impl Default for AudioListenerPose {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
            orientation_xyzw: [0.0, 0.0, 0.0, 1.0],
            velocity: [0.0, 0.0, 0.0],
        }
    }
}

impl AudioListenerPose {
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_vec3("listener.position", self.position)?;
        validate_vec3("listener.velocity", self.velocity)?;
        if !self.orientation_xyzw.iter().all(|value| value.is_finite()) {
            return audio_invalid("listener.orientation", "orientation must be finite");
        }
        let len = self
            .orientation_xyzw
            .iter()
            .map(|value| value * value)
            .sum::<f32>()
            .sqrt();
        if !(0.999..=1.001).contains(&len) {
            return audio_invalid("listener.orientation", "orientation must be normalized");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioReverbZone {
    pub zone_id: String,
    pub center: [f32; 3],
    pub radius_meters: f32,
    pub wet_mix: f32,
    pub feedback: f64,
    pub damping: f64,
}

impl AudioReverbZone {
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_symbol("reverb.zone_id", &self.zone_id)?;
        validate_vec3("reverb.center", self.center)?;
        if !self.radius_meters.is_finite() || self.radius_meters <= 0.0 {
            return audio_invalid("reverb.radius_meters", "radius must be finite and > 0");
        }
        validate_unit("reverb.wet_mix", self.wet_mix)?;
        validate_unit_f64("reverb.feedback", self.feedback)?;
        validate_unit_f64("reverb.damping", self.damping)?;
        Ok(())
    }

    fn wet_mix_at(&self, position: [f32; 3]) -> f32 {
        let distance = distance(self.center, position);
        if distance >= self.radius_meters {
            0.0
        } else {
            self.wet_mix * (1.0 - distance / self.radius_meters)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioOcclusion {
    pub factor: f32,
}

impl AudioOcclusion {
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_unit("occlusion.factor", self.factor)
    }

    fn volume_loss_db(&self) -> f32 {
        -MAX_OCCLUSION_LOSS_DB * self.factor
    }

    fn cutoff_hz(&self) -> f64 {
        MAX_OCCLUSION_CUTOFF_HZ
            - (MAX_OCCLUSION_CUTOFF_HZ - MIN_OCCLUSION_CUTOFF_HZ) * f64::from(self.factor)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpatialAudioPlaybackRequest {
    pub sound_id: String,
    pub path: String,
    pub bus: AudioBus,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub min_distance_meters: f32,
    pub max_distance_meters: f32,
    pub spatialization_strength: f32,
    pub volume_db: f32,
    pub playback_rate: f64,
    pub fade_in: Option<AudioTween>,
    pub reverb_zone: Option<AudioReverbZone>,
    pub occlusion: Option<AudioOcclusion>,
}

impl SpatialAudioPlaybackRequest {
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_symbol("sound_id", &self.sound_id)?;
        if self.path.trim().is_empty() {
            return audio_invalid("path", "path must be non-empty");
        }
        validate_vec3("position", self.position)?;
        validate_vec3("velocity", self.velocity)?;
        if !self.min_distance_meters.is_finite() || self.min_distance_meters < 0.0 {
            return audio_invalid(
                "min_distance_meters",
                "min distance must be finite and >= 0",
            );
        }
        if !self.max_distance_meters.is_finite()
            || self.max_distance_meters <= self.min_distance_meters
        {
            return audio_invalid(
                "max_distance_meters",
                "max distance must be finite and greater than min distance",
            );
        }
        validate_unit("spatialization_strength", self.spatialization_strength)?;
        if !self.volume_db.is_finite() || !(-60.0..=12.0).contains(&self.volume_db) {
            return audio_invalid("volume_db", "volume must be finite in -60.0..=12.0 dB");
        }
        if !self.playback_rate.is_finite() || !(0.125..=4.0).contains(&self.playback_rate) {
            return audio_invalid(
                "playback_rate",
                "playback rate must be finite in 0.125..=4.0",
            );
        }
        if let Some(tween) = &self.fade_in {
            tween.validate()?;
        }
        if let Some(zone) = &self.reverb_zone {
            zone.validate()?;
        }
        if let Some(occlusion) = &self.occlusion {
            occlusion.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpatialAudioSnapshot {
    pub schema_version: u32,
    pub backend: String,
    pub listener: AudioListenerPose,
    pub emitters: Vec<SpatialEmitterSnapshot>,
    pub captured_at_unix_ms: u128,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpatialEmitterSnapshot {
    pub sound_id: String,
    pub bus: AudioBus,
    pub path: String,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub distance_meters: f32,
    pub attenuation_db: f32,
    pub doppler_factor: f64,
    pub effective_playback_rate: f64,
    pub reverb_zone_id: Option<String>,
    pub reverb_wet_mix: f32,
    pub occlusion_factor: f32,
    pub occlusion_cutoff_hz: f64,
    pub spatialization_strength: f32,
    pub active_sounds: usize,
    pub sound_capacity: usize,
}

#[derive(Default)]
pub(crate) struct SpatialAudioRuntime {
    listener: Option<ListenerHandle>,
    listener_pose: Option<AudioListenerPose>,
    emitters: Vec<SpatialEmitterRuntime>,
    snapshots: Vec<SpatialEmitterSnapshot>,
}

struct SpatialEmitterRuntime {
    _track: SpatialTrackHandle,
}

impl EngineAudio {
    pub fn set_listener_pose(&mut self, pose: AudioListenerPose) -> Result<(), EngineError> {
        pose.validate()?;
        let position = mint_vec3(pose.position);
        let orientation = mint_quat(pose.orientation_xyzw);
        if let Some(listener) = &mut self.spatial.listener {
            listener.set_position(position, AudioTween::immediate().to_kira());
            listener.set_orientation(orientation, AudioTween::immediate().to_kira());
        } else {
            let listener = self
                ._manager
                .add_listener(position, orientation)
                .map_err(|error| EngineError::AudioOperationFailed {
                    op: "add_spatial_listener".to_string(),
                    reason: error.to_string(),
                })?;
            self.spatial.listener = Some(listener);
        }
        self.spatial.listener_pose = Some(pose);
        Ok(())
    }

    pub fn play_spatial_static(
        &mut self,
        request: SpatialAudioPlaybackRequest,
    ) -> Result<(), EngineError> {
        request.validate()?;
        let listener_pose =
            self.spatial
                .listener_pose
                .clone()
                .ok_or_else(|| EngineError::AudioInvalidConfig {
                    field: "listener".to_string(),
                    reason: "listener pose must be set before spatial playback".to_string(),
                })?;
        let listener =
            self.spatial
                .listener
                .as_ref()
                .ok_or_else(|| EngineError::AudioInvalidConfig {
                    field: "listener".to_string(),
                    reason: "Kira listener handle is not initialized".to_string(),
                })?;
        let path = Path::new(&request.path);
        if !path.is_file() {
            return Err(EngineError::AudioOperationFailed {
                op: "load_spatial_static_sound".to_string(),
                reason: format!("audio file does not exist: {}", path.display()),
            });
        }

        let computed = compute_emitter_snapshot(&request, &listener_pose)?;
        let mut builder = SpatialTrackBuilder::new()
            .sound_capacity(128)
            .sub_track_capacity(0)
            .distances(SpatialTrackDistances {
                min_distance: request.min_distance_meters,
                max_distance: request.max_distance_meters,
            })
            .spatialization_strength(request.spatialization_strength)
            .volume(Decibels(computed.attenuation_db));
        if request.occlusion.is_some() {
            builder = builder.with_effect(
                FilterBuilder::new()
                    .cutoff(computed.occlusion_cutoff_hz)
                    .mix(Mix::WET),
            );
        }
        if let Some(zone) = &request.reverb_zone {
            builder = builder.with_effect(
                ReverbBuilder::new()
                    .feedback(zone.feedback)
                    .damping(zone.damping)
                    .mix(Mix(computed.reverb_wet_mix)),
            );
        }
        let mut track = self
            ._manager
            .add_spatial_sub_track(listener, mint_vec3(request.position), builder)
            .map_err(|error| EngineError::AudioOperationFailed {
                op: format!("add_spatial_sub_track.{}", request.bus.as_str()),
                reason: error.to_string(),
            })?;
        let mut sound = StaticSoundData::from_file(path).map_err(|error| {
            EngineError::AudioOperationFailed {
                op: "load_spatial_static_sound".to_string(),
                reason: error.to_string(),
            }
        })?;
        sound = sound
            .volume(Decibels(request.volume_db))
            .playback_rate(PlaybackRate(computed.effective_playback_rate));
        if let Some(tween) = &request.fade_in {
            sound = sound.fade_in_tween(tween.to_kira());
        }
        track
            .play(sound)
            .map_err(|error| EngineError::AudioOperationFailed {
                op: format!("play_spatial_static.{}", request.bus.as_str()),
                reason: error.to_string(),
            })?;
        let mut snapshot = computed;
        snapshot.active_sounds = track.num_sounds();
        snapshot.sound_capacity = track.sound_capacity();
        self.spatial.snapshots.push(snapshot);
        self.spatial
            .emitters
            .push(SpatialEmitterRuntime { _track: track });
        Ok(())
    }

    pub fn spatial_snapshot(&self) -> Result<SpatialAudioSnapshot, EngineError> {
        let listener =
            self.spatial
                .listener_pose
                .clone()
                .ok_or_else(|| EngineError::AudioInvalidConfig {
                    field: "listener".to_string(),
                    reason: "listener pose must be set before spatial snapshot".to_string(),
                })?;
        Ok(SpatialAudioSnapshot {
            schema_version: 1,
            backend: "kira.default.cpal".to_string(),
            listener,
            emitters: self.spatial.snapshots.clone(),
            captured_at_unix_ms: unix_ms(),
        })
    }
}

pub fn write_spatial_audio_snapshot(
    path: &Path,
    snapshot: &SpatialAudioSnapshot,
) -> Result<SpatialAudioSnapshot, EngineError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| EngineError::AudioOperationFailed {
            op: "spatial_snapshot.create_parent".to_string(),
            reason: format!("{}: {error}", parent.display()),
        })?;
    }
    let bytes =
        serde_json::to_vec_pretty(snapshot).map_err(|error| EngineError::SerializationFailed {
            format: "spatial_audio_snapshot_json",
            reason: error.to_string(),
        })?;
    fs::write(path, bytes).map_err(|error| EngineError::AudioOperationFailed {
        op: "spatial_snapshot.write".to_string(),
        reason: format!("{}: {error}", path.display()),
    })?;
    let readback = fs::read(path).map_err(|error| EngineError::AudioOperationFailed {
        op: "spatial_snapshot.readback".to_string(),
        reason: format!("{}: {error}", path.display()),
    })?;
    let decoded: SpatialAudioSnapshot =
        serde_json::from_slice(&readback).map_err(|error| EngineError::AudioOperationFailed {
            op: "spatial_snapshot.decode".to_string(),
            reason: error.to_string(),
        })?;
    if decoded != *snapshot {
        return Err(EngineError::AudioReadbackMismatch {
            field: "spatial_snapshot".to_string(),
            expected: format!("{snapshot:?}"),
            actual: format!("{decoded:?}"),
        });
    }
    Ok(decoded)
}

pub fn compute_spatial_emitter_snapshot_for_test(
    request: &SpatialAudioPlaybackRequest,
    listener: &AudioListenerPose,
) -> Result<SpatialEmitterSnapshot, EngineError> {
    request.validate()?;
    listener.validate()?;
    compute_emitter_snapshot(request, listener)
}

fn compute_emitter_snapshot(
    request: &SpatialAudioPlaybackRequest,
    listener: &AudioListenerPose,
) -> Result<SpatialEmitterSnapshot, EngineError> {
    let distance_meters = distance(listener.position, request.position);
    let attenuation_db = distance_attenuation_db(
        distance_meters,
        request.min_distance_meters,
        request.max_distance_meters,
    ) + request
        .occlusion
        .as_ref()
        .map(AudioOcclusion::volume_loss_db)
        .unwrap_or(0.0);
    let doppler_factor = doppler_factor(
        listener.position,
        listener.velocity,
        request.position,
        request.velocity,
    );
    let effective_playback_rate = (request.playback_rate * doppler_factor).clamp(0.125, 4.0);
    let reverb_wet_mix = request
        .reverb_zone
        .as_ref()
        .map(|zone| zone.wet_mix_at(request.position))
        .unwrap_or(0.0);
    let occlusion_factor = request
        .occlusion
        .as_ref()
        .map(|occlusion| occlusion.factor)
        .unwrap_or(0.0);
    let occlusion_cutoff_hz = request
        .occlusion
        .as_ref()
        .map(AudioOcclusion::cutoff_hz)
        .unwrap_or(MAX_OCCLUSION_CUTOFF_HZ);

    Ok(SpatialEmitterSnapshot {
        sound_id: request.sound_id.clone(),
        bus: request.bus,
        path: request.path.clone(),
        position: request.position,
        velocity: request.velocity,
        distance_meters,
        attenuation_db,
        doppler_factor,
        effective_playback_rate,
        reverb_zone_id: request
            .reverb_zone
            .as_ref()
            .map(|zone| zone.zone_id.clone()),
        reverb_wet_mix,
        occlusion_factor,
        occlusion_cutoff_hz,
        spatialization_strength: request.spatialization_strength,
        active_sounds: 0,
        sound_capacity: 128,
    })
}

fn doppler_factor(
    listener_position: [f32; 3],
    listener_velocity: [f32; 3],
    source_position: [f32; 3],
    source_velocity: [f32; 3],
) -> f64 {
    let delta = sub(source_position, listener_position);
    let distance = vec_len(delta);
    if distance <= f32::EPSILON {
        return 1.0;
    }
    let direction = scale(delta, 1.0 / distance);
    let radial_away = dot(sub(source_velocity, listener_velocity), direction);
    let denominator = (SPEED_OF_SOUND_METERS_PER_SECOND + radial_away).max(1.0);
    (f64::from(SPEED_OF_SOUND_METERS_PER_SECOND) / f64::from(denominator)).clamp(0.5, 2.0)
}

fn distance_attenuation_db(distance: f32, min_distance: f32, max_distance: f32) -> f32 {
    if distance <= min_distance {
        0.0
    } else if distance >= max_distance {
        -60.0
    } else {
        -60.0 * ((distance - min_distance) / (max_distance - min_distance))
    }
}

fn validate_vec3(field: &str, value: [f32; 3]) -> Result<(), EngineError> {
    if value.into_iter().all(f32::is_finite) {
        Ok(())
    } else {
        audio_invalid(field, "vector components must be finite")
    }
}

fn validate_unit(field: &str, value: f32) -> Result<(), EngineError> {
    if value.is_finite() && (0.0..=1.0).contains(&value) {
        Ok(())
    } else {
        audio_invalid(field, "value must be finite in 0.0..=1.0")
    }
}

fn validate_unit_f64(field: &str, value: f64) -> Result<(), EngineError> {
    if value.is_finite() && (0.0..=1.0).contains(&value) {
        Ok(())
    } else {
        audio_invalid(field, "value must be finite in 0.0..=1.0")
    }
}

fn mint_vec3(value: [f32; 3]) -> mint::Vector3<f32> {
    mint::Vector3 {
        x: value[0],
        y: value[1],
        z: value[2],
    }
}

fn mint_quat(value: [f32; 4]) -> mint::Quaternion<f32> {
    mint::Quaternion {
        v: mint::Vector3 {
            x: value[0],
            y: value[1],
            z: value[2],
        },
        s: value[3],
    }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    vec_len(sub(a, b))
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(value: [f32; 3], factor: f32) -> [f32; 3] {
    [value[0] * factor, value[1] * factor, value[2] * factor]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn vec_len(value: [f32; 3]) -> f32 {
    dot(value, value).sqrt()
}
