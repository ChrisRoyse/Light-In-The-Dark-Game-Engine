//! Pure client-side presentation state for the replay viewer (#83).
//!
//! Everything here is CLIENT state layered on top of the re-simulating
//! [`ReplayPlayer`](crate::sim_replay_player::ReplayPlayer): the per-player fog
//! perspective, the free camera, and the viewer keymap context. None of it is a
//! sim input, so switching perspective or moving the camera changes only what is
//! rendered -- the deterministic sim state hash is invariant under all of it.
//! That invariance is the load-bearing property proven by the FSV harness.

use crate::{EngineError, math::FixedVec3, sim::SimBodyState, sim_types::SimBodyId};
use litd_hash::Fnv1a64;

/// Which player's fog-of-war the viewer is presenting, or the full-map observer
/// view. Switching this is live and never touches the sim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerPerspective {
    /// Full-map "director" view -- every body visible, no fog.
    Observer,
    /// Fog-of-war as the given player sees it.
    Player(u32),
}

impl ViewerPerspective {
    /// Human-facing label for the viewer HUD.
    pub fn label(self) -> String {
        match self {
            ViewerPerspective::Observer => "observer".to_string(),
            ViewerPerspective::Player(id) => format!("player {id}"),
        }
    }
}

/// Client metadata mapping each sim body to its owning player, plus the shared
/// vision radius (squared, in fixed-point units). This is presentation-side
/// bookkeeping recorded alongside the replay -- it is NOT part of the sim and
/// never feeds back into it.
#[derive(Debug, Clone)]
pub struct FogModel {
    owners: Vec<(SimBodyId, u32)>,
    vision_radius_sq: i64,
}

impl FogModel {
    /// Build a fog model. `vision_radius` is in the same fixed-point raw units as
    /// body positions; it is squared once here for cheap distance comparisons.
    pub fn new(owners: Vec<(SimBodyId, u32)>, vision_radius: i64) -> Result<Self, EngineError> {
        if vision_radius < 0 {
            return Err(EngineError::SimInvalidConfig {
                field: "vision_radius".to_string(),
                reason: format!("must be non-negative, got {vision_radius}"),
            });
        }
        let vision_radius_sq =
            vision_radius
                .checked_mul(vision_radius)
                .ok_or(EngineError::FixedPointOverflow {
                    operation: "fog vision radius squared",
                })?;
        Ok(Self {
            owners,
            vision_radius_sq,
        })
    }

    fn owner_of(&self, body: SimBodyId) -> Option<u32> {
        self.owners
            .iter()
            .find(|(id, _)| *id == body)
            .map(|(_, owner)| *owner)
    }

    /// Compute the fog presentation for a perspective over the current bodies.
    ///
    /// Observer sees all. A player sees a body if it owns it, or if any body it
    /// owns is within the vision radius. Pure function of `(perspective, bodies,
    /// self)`; no sim mutation, so it is safe to call every frame and to switch
    /// perspective between calls.
    pub fn presentation(
        &self,
        perspective: ViewerPerspective,
        bodies: &[SimBodyState],
    ) -> Result<FogPresentation, EngineError> {
        let mut visible = Vec::new();
        let mut hidden = Vec::new();
        for body in bodies {
            let seen = match perspective {
                ViewerPerspective::Observer => true,
                ViewerPerspective::Player(player) => self.body_seen_by(player, body, bodies)?,
            };
            if seen {
                visible.push(body.id);
            } else {
                hidden.push(body.id);
            }
        }
        visible.sort_by_key(SimBodyId::index);
        hidden.sort_by_key(SimBodyId::index);
        let digest = fog_digest(perspective, &visible);
        Ok(FogPresentation {
            perspective,
            visible,
            hidden,
            digest,
        })
    }

    fn body_seen_by(
        &self,
        player: u32,
        body: &SimBodyState,
        bodies: &[SimBodyState],
    ) -> Result<bool, EngineError> {
        if self.owner_of(body.id) == Some(player) {
            return Ok(true);
        }
        for other in bodies {
            if self.owner_of(other.id) != Some(player) {
                continue;
            }
            if distance_sq(other.position, body.position)? <= self.vision_radius_sq {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// The fog overlay a viewer renders for one perspective at one instant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FogPresentation {
    pub perspective: ViewerPerspective,
    pub visible: Vec<SimBodyId>,
    pub hidden: Vec<SimBodyId>,
    /// Order-independent digest of the visible set -- lets FSV prove the overlay
    /// actually differs between perspectives while the sim hash stays fixed.
    pub digest: u64,
}

fn fog_digest(perspective: ViewerPerspective, visible: &[SimBodyId]) -> u64 {
    let mut hasher = Fnv1a64::new();
    match perspective {
        ViewerPerspective::Observer => {
            hasher.update_u64_le(0);
        }
        ViewerPerspective::Player(id) => {
            hasher.update_u64_le(1);
            hasher.update_u64_le(u64::from(id));
        }
    }
    for body in visible {
        hasher.update_u64_le(u64::from(body.index()));
    }
    hasher.finish()
}

fn distance_sq(a: FixedVec3, b: FixedVec3) -> Result<i64, EngineError> {
    let dx = a.x.raw().checked_sub(b.x.raw());
    let dy = a.y.raw().checked_sub(b.y.raw());
    let dz = a.z.raw().checked_sub(b.z.raw());
    let (dx, dy, dz) = (
        dx.ok_or(sub_overflow())?,
        dy.ok_or(sub_overflow())?,
        dz.ok_or(sub_overflow())?,
    );
    // Work in i128 to keep the squared distance exact, then require it to fit
    // i64 -- fail loud rather than silently wrap on absurd coordinates.
    let sum = i128::from(dx) * i128::from(dx)
        + i128::from(dy) * i128::from(dy)
        + i128::from(dz) * i128::from(dz);
    i64::try_from(sum).map_err(|_| EngineError::FixedPointOverflow {
        operation: "fog distance squared",
    })
}

fn sub_overflow() -> EngineError {
    EngineError::FixedPointOverflow {
        operation: "fog distance delta",
    }
}

/// Free viewer camera: pure client state. Panning/zooming never issues a command
/// or touches the sim, so a free-camera move leaves the state hash unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FreeCamera {
    pub position: FixedVec3,
    pub yaw_raw: i64,
    pub pitch_raw: i64,
}

impl Default for FreeCamera {
    fn default() -> Self {
        Self {
            position: FixedVec3::ZERO,
            yaw_raw: 0,
            pitch_raw: 0,
        }
    }
}

impl FreeCamera {
    /// Translate the camera by a delta (client-only).
    pub fn pan(&mut self, delta: FixedVec3) -> Result<(), EngineError> {
        self.position = self.position.checked_add(delta)?;
        Ok(())
    }

    /// Rotate the camera (client-only).
    pub fn rotate(&mut self, yaw_delta: i64, pitch_delta: i64) {
        self.yaw_raw = self.yaw_raw.wrapping_add(yaw_delta);
        self.pitch_raw = self.pitch_raw.wrapping_add(pitch_delta);
    }

    /// Restore the default framing.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// A viewer control action, resolved from a key in the viewer's OWN keymap
/// context (kept separate from the in-game keymap per the spec).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewerAction {
    TogglePause,
    SpeedUp,
    SpeedDown,
    CyclePerspective,
    CameraPanLeft,
    CameraPanRight,
    CameraPanForward,
    CameraPanBack,
    ResetCamera,
}

/// The replay viewer keymap context. Distinct from gameplay bindings: while the
/// viewer is focused, only these keys resolve, so playback controls never leak
/// into or collide with sim input.
#[derive(Debug, Clone)]
pub struct ViewerKeymap {
    bindings: Vec<(&'static str, ViewerAction)>,
}

impl Default for ViewerKeymap {
    fn default() -> Self {
        Self {
            bindings: vec![
                ("Space", ViewerAction::TogglePause),
                ("]", ViewerAction::SpeedUp),
                ("[", ViewerAction::SpeedDown),
                ("Tab", ViewerAction::CyclePerspective),
                ("A", ViewerAction::CameraPanLeft),
                ("D", ViewerAction::CameraPanRight),
                ("W", ViewerAction::CameraPanForward),
                ("S", ViewerAction::CameraPanBack),
                ("Home", ViewerAction::ResetCamera),
            ],
        }
    }
}

impl ViewerKeymap {
    /// Resolve a key token to a viewer action, or `None` if the key is unbound
    /// in this context.
    pub fn resolve(&self, key: &str) -> Option<ViewerAction> {
        self.bindings
            .iter()
            .find(|(bound, _)| *bound == key)
            .map(|(_, action)| *action)
    }

    /// Number of bound keys.
    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    /// Whether the context has no bindings.
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }
}
