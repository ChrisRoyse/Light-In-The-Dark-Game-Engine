//! #845 -- cinematics: WC3 cinematic mode (letterbox bars), unit transmissions
//! (portrait + name + message + voice + duration), cine-filter fades, timed
//! subtitles, voice hooks, and keyframed camera sequences.
//!
//! Presentation state (#804 split): a [`CinematicScript`] is an immutable, validated
//! timeline; [`CinematicRuntime`] plays it against a presentation clock, emitting
//! voice cues as their transmission/subtitle starts pass and interpolating the
//! camera pose between keyframes. Never feeds the sim `state_hash`; exposes a
//! deterministic `presentation_digest` for FSV readback.

use litd_hash::Fnv1a64;

use super::{PlayerId, Wc3Error, hash_str, hash_u64, hash_vec3};
use crate::{
    math::{Fixed, FixedVec3},
    sim::SimBodyId,
};

/// A cine-filter fade: interpolate a full-screen RGBA quad from `from` to `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterFade {
    pub start_ms: u64,
    pub duration_ms: u64,
    pub from_rgba: [u8; 4],
    pub to_rgba: [u8; 4],
}

/// A timed on-screen subtitle line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subtitle {
    pub start_ms: u64,
    pub duration_ms: u64,
    pub text: String,
    /// Optional voice cue fired when the line begins (voice hook).
    pub voice_cue: Option<String>,
}

/// A unit transmission: a speaker (name + optional unit for the portrait) delivers
/// a message for `duration_ms`, with an optional voice cue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transmission {
    pub start_ms: u64,
    pub duration_ms: u64,
    pub player: PlayerId,
    pub unit: Option<SimBodyId>,
    pub speaker_name: String,
    pub message: String,
    pub voice_cue: Option<String>,
}

/// A camera pose keyframe. Interpolated linearly (position/target/fov) between
/// consecutive keyframes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraKeyframe {
    pub time_ms: u64,
    pub position: FixedVec3,
    pub target: FixedVec3,
    /// Field of view in thousandths of a degree (integer -> exact).
    pub fov_milli: u32,
}

/// A resolved camera pose at a given time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraPose {
    pub position: FixedVec3,
    pub target: FixedVec3,
    pub fov_milli: u32,
}

/// An immutable, validated cinematic timeline.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CinematicScript {
    pub letterbox: bool,
    pub letterbox_fade_ms: u64,
    pub fades: Vec<FilterFade>,
    pub subtitles: Vec<Subtitle>,
    pub transmissions: Vec<Transmission>,
    pub camera: Vec<CameraKeyframe>,
}

impl CinematicScript {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_letterbox(mut self, fade_ms: u64) -> Self {
        self.letterbox = true;
        self.letterbox_fade_ms = fade_ms;
        self
    }

    pub fn add_fade(&mut self, fade: FilterFade) {
        self.fades.push(fade);
    }

    pub fn add_subtitle(&mut self, subtitle: Subtitle) {
        self.subtitles.push(subtitle);
    }

    pub fn add_transmission(&mut self, transmission: Transmission) {
        self.transmissions.push(transmission);
    }

    pub fn add_camera_keyframe(&mut self, keyframe: CameraKeyframe) {
        self.camera.push(keyframe);
    }

    /// Total timeline length: the latest end time across every track.
    pub fn duration_ms(&self) -> u64 {
        let mut end = self.letterbox_fade_ms;
        for f in &self.fades {
            end = end.max(f.start_ms + f.duration_ms);
        }
        for s in &self.subtitles {
            end = end.max(s.start_ms + s.duration_ms);
        }
        for t in &self.transmissions {
            end = end.max(t.start_ms + t.duration_ms);
        }
        if let Some(k) = self.camera.last() {
            end = end.max(k.time_ms);
        }
        end
    }

    /// Fail loud on any malformed track (zero durations, non-monotonic camera
    /// keyframes, empty speaker/message).
    pub fn validate(&self) -> Result<(), Wc3Error> {
        for f in &self.fades {
            if f.duration_ms == 0 {
                return Err(Wc3Error::CinematicInvalid {
                    reason: "filter fade needs a positive duration".to_string(),
                });
            }
        }
        for s in &self.subtitles {
            if s.duration_ms == 0 || s.text.trim().is_empty() {
                return Err(Wc3Error::CinematicInvalid {
                    reason: "subtitle needs positive duration and non-empty text".to_string(),
                });
            }
        }
        for t in &self.transmissions {
            if t.duration_ms == 0 || t.speaker_name.trim().is_empty() || t.message.trim().is_empty()
            {
                return Err(Wc3Error::CinematicInvalid {
                    reason: "transmission needs positive duration, speaker, and message"
                        .to_string(),
                });
            }
        }
        let mut prev: Option<u64> = None;
        for k in &self.camera {
            if let Some(p) = prev
                && k.time_ms < p
            {
                return Err(Wc3Error::CinematicInvalid {
                    reason: "camera keyframe times must be non-decreasing".to_string(),
                });
            }
            if k.fov_milli == 0 {
                return Err(Wc3Error::CinematicInvalid {
                    reason: "camera fov must be positive".to_string(),
                });
            }
            prev = Some(k.time_ms);
        }
        Ok(())
    }
}

/// Linear interpolation of raw `Fixed` bits: `a + (b-a) * num / den`, computed in
/// i128 so it is exact and overflow-free.
fn lerp_fixed(a: Fixed, b: Fixed, num: u64, den: u64) -> Fixed {
    if den == 0 {
        return a;
    }
    let a = a.raw() as i128;
    let b = b.raw() as i128;
    let delta = (b - a) * num as i128 / den as i128;
    Fixed::from_raw((a + delta) as i64)
}

fn lerp_vec3(a: FixedVec3, b: FixedVec3, num: u64, den: u64) -> FixedVec3 {
    FixedVec3::new(
        lerp_fixed(a.x, b.x, num, den),
        lerp_fixed(a.y, b.y, num, den),
        lerp_fixed(a.z, b.z, num, den),
    )
}

/// Plays a [`CinematicScript`] against a presentation clock.
#[derive(Debug, Clone)]
pub struct CinematicRuntime {
    script: CinematicScript,
    clock_ms: u64,
    /// How many transmissions/subtitles have already fired their voice cue, so a
    /// cue fires exactly once (indexed by track).
    fired_transmissions: u64,
    fired_subtitles: u64,
}

impl CinematicRuntime {
    /// Begin playing a validated script.
    pub fn play(script: CinematicScript) -> Result<Self, Wc3Error> {
        script.validate()?;
        Ok(Self {
            script,
            clock_ms: 0,
            fired_transmissions: 0,
            fired_subtitles: 0,
        })
    }

    pub fn clock_ms(&self) -> u64 {
        self.clock_ms
    }

    /// Total length of the script being played.
    pub fn duration_ms_playing(&self) -> u64 {
        self.script.duration_ms()
    }

    pub fn is_finished(&self) -> bool {
        self.clock_ms >= self.script.duration_ms()
    }

    /// Cinematic mode (letterbox bars) is on for the whole script if requested.
    pub fn letterbox_active(&self) -> bool {
        self.script.letterbox
    }

    /// Advance the clock, returning voice cues that begin during this step (voice
    /// hooks fire once, in transmission-then-subtitle track order).
    pub fn advance_ms(&mut self, dt_ms: u64) -> Vec<String> {
        let start = self.clock_ms;
        self.clock_ms += dt_ms;
        let now = self.clock_ms;
        let mut cues = Vec::new();
        for t in &self.script.transmissions {
            if t.start_ms >= start
                && t.start_ms < now
                && let Some(cue) = &t.voice_cue
            {
                cues.push(cue.clone());
                self.fired_transmissions += 1;
            }
        }
        for s in &self.script.subtitles {
            if s.start_ms >= start
                && s.start_ms < now
                && let Some(cue) = &s.voice_cue
            {
                cues.push(cue.clone());
                self.fired_subtitles += 1;
            }
        }
        cues
    }

    /// Currently visible subtitles at the clock time.
    pub fn active_subtitles(&self) -> Vec<&Subtitle> {
        let now = self.clock_ms;
        self.script
            .subtitles
            .iter()
            .filter(|s| now >= s.start_ms && now < s.start_ms + s.duration_ms)
            .collect()
    }

    /// Currently active transmissions at the clock time.
    pub fn active_transmissions(&self) -> Vec<&Transmission> {
        let now = self.clock_ms;
        self.script
            .transmissions
            .iter()
            .filter(|t| now >= t.start_ms && now < t.start_ms + t.duration_ms)
            .collect()
    }

    /// The cine-filter RGBA color at the clock time (interpolated within an active
    /// fade; `None` if no fade is active).
    pub fn current_filter_rgba(&self) -> Option<[u8; 4]> {
        let now = self.clock_ms;
        let fade = self
            .script
            .fades
            .iter()
            .find(|f| now >= f.start_ms && now < f.start_ms + f.duration_ms)?;
        let elapsed = now - fade.start_ms;
        let mut out = [0u8; 4];
        for (slot, (&from, &to)) in out
            .iter_mut()
            .zip(fade.from_rgba.iter().zip(fade.to_rgba.iter()))
        {
            let a = i32::from(from);
            let b = i32::from(to);
            let v = a + (b - a) * elapsed as i32 / fade.duration_ms.max(1) as i32;
            *slot = v.clamp(0, 255) as u8;
        }
        Some(out)
    }

    /// The interpolated camera pose at the clock time (holds the first/last frame
    /// outside the keyframe span). `None` if the script has no camera track.
    pub fn camera_pose(&self) -> Option<CameraPose> {
        let frames = &self.script.camera;
        let now = self.clock_ms;
        let first = frames.first()?;
        if now <= first.time_ms {
            return Some(CameraPose {
                position: first.position,
                target: first.target,
                fov_milli: first.fov_milli,
            });
        }
        let last = frames.last()?;
        if now >= last.time_ms {
            return Some(CameraPose {
                position: last.position,
                target: last.target,
                fov_milli: last.fov_milli,
            });
        }
        for pair in frames.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if now >= a.time_ms && now <= b.time_ms {
                let span = b.time_ms - a.time_ms;
                let t = now - a.time_ms;
                let fov = i64::from(a.fov_milli)
                    + (i64::from(b.fov_milli) - i64::from(a.fov_milli)) * t as i64
                        / span.max(1) as i64;
                return Some(CameraPose {
                    position: lerp_vec3(a.position, b.position, t, span),
                    target: lerp_vec3(a.target, b.target, t, span),
                    fov_milli: fov as u32,
                });
            }
        }
        None
    }

    pub fn fired_voice_cue_count(&self) -> u64 {
        self.fired_transmissions + self.fired_subtitles
    }

    /// Deterministic digest of the current cinematic playback state (presentation
    /// readback only -- NOT part of the sim state hash).
    pub fn presentation_digest(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        hash_u64(&mut hasher, self.clock_ms);
        hash_bool_u64(&mut hasher, self.script.letterbox);
        hash_u64(&mut hasher, self.fired_transmissions);
        hash_u64(&mut hasher, self.fired_subtitles);
        for s in self.active_subtitles() {
            hash_str(&mut hasher, &s.text);
        }
        for t in self.active_transmissions() {
            hash_str(&mut hasher, &t.speaker_name);
            hash_str(&mut hasher, &t.message);
        }
        if let Some(rgba) = self.current_filter_rgba() {
            hash_u64(&mut hasher, u64::from(u32::from_le_bytes(rgba)));
        }
        if let Some(pose) = self.camera_pose() {
            hash_vec3(&mut hasher, pose.position);
            hash_vec3(&mut hasher, pose.target);
            hash_u64(&mut hasher, u64::from(pose.fov_milli));
        }
        hasher.finish()
    }
}

fn hash_bool_u64(hasher: &mut Fnv1a64, value: bool) {
    hash_u64(hasher, u64::from(value));
}

#[cfg(test)]
#[path = "cinematics_tests.rs"]
mod cinematics_tests;
