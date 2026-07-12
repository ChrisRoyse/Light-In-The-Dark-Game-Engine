//! Percept schema — the Ward-gated input surface (#1548) defining what an AI
//! observer is ALLOWED to know (#1624).
//!
//! Every AI observer (scripted mob, Calyx-driven NPC, AI Immortal, agent-PC)
//! receives world state FILTERED through the same per-observer, per-sense-channel
//! resolution a human client would get — never the omniscient sim. The design is
//! the "fair information" end of the believable-cheating spectrum (Crytek Target
//! Tracks; Thief: The Dark Project sensory system): the AI determines the world
//! through sights and sounds, exactly as the player does.
//!
//! Field naming aligns with the stealth ability catalog (#1618,
//! `abilities_stealth_kits.rs`): `detect_hidden`, `acute_vision`,
//! `detect_invisibility`. Concealment layers mirror #1599.
//!
//! The load-bearing property is STRUCTURAL: [`SoundPercept`] and [`MagicPercept`]
//! have NO `entity_id`/`faction` field at all, so identity physically cannot leak
//! through hearing or magic sense — it is absent by construction, not by policy.

use serde::{Deserialize, Serialize};

use crate::{math::FixedVec3, nav::NavCellCoord, sim::SimBodyId};

pub const AI_PERCEPT_CONTEXT_SCHEMA: &str = "litd.ai.percept.context.v1";
pub const AI_PERCEPT_GAUNTLET_SCHEMA: &str = "litd.ai.percept.gauntlet.v1";
pub const AI_AGENT_PERCEPTION_CONTEXT_SCHEMA: &str = "litd.ai.agent.perception_context.v1";

/// The three sense channels a per-observer PerceptionVerdict (#1600) resolves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SenseChannel {
    Sight,
    Sound,
    Magic,
}

/// Coarse eight-point compass heading from an observer to a stimulus. Sound and
/// magic percepts carry direction but never identity (#1624): you hear a
/// footstep to the north, not "the thief Xaseth, to the north".
///
/// Convention: +z is North, +x is East (right-handed, matching the nav grid).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerceptDirection {
    Here,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}

/// Rough distance band. A precise distance leaks position; a band relative to the
/// sensing range is the most a non-visual sense may reveal (#1624).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoughDistance {
    Adjacent,
    Near,
    Medium,
    Far,
    Distant,
}

/// Coarse nature of a heard event — no identity beyond what hearing gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundKind {
    Movement,
    Combat,
    Vocal,
}

/// Coarse nature of a sensed magical aura — no identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MagicAura {
    Concealment,
    Glow,
    Generic,
}

/// Layered concealment state of a target (the subset of #1599 that affects
/// perception resolution). A SET of independent layers, not one enum — a mover
/// can be both `hidden` and `sneaking`, or `hidden` while still noisy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ConcealmentState {
    /// Silent, unnoticed movement. Does NOT hide physical presence — "if someone
    /// looks, they will still see you" (#1599). Masks sound at the source.
    pub sneaking: bool,
    /// Unseen to any observer lacking DETECT HIDDEN (or ACUTE VISION).
    pub hidden: bool,
    /// Wilderness concealment; beaten anywhere by ACUTE VISION (#1600).
    pub camouflaged: bool,
    /// Magical invisibility; unseen without DETECT INVISIBILITY.
    pub invisible: bool,
    /// Duo-dimension ("flat"): 2D and undetectable to sight (#1599).
    pub duo_dimension: bool,
    /// Faerie fire / faerie fog glow: reveals the target on sight regardless of
    /// every other concealment layer, and radiates a magical aura (#1619).
    pub faerie_fire: bool,
}

/// Terrain class at a target's location, governing DETECT HIDDEN efficacy. This
/// is the CF-factual "terrain-profiled efficacy" design note of #1600: DETECT
/// HIDDEN is "sharpest in cities and open roads, weaker in the wilds" (helpfile,
/// transcribed in `abilities_stealth_kits.rs` #1618), while ACUTE VISION is the
/// wilderness counter-sense that pierces `hidden`/`camouflaged` regardless of
/// terrain (helpfile "acute vision" #1618). Modeled as a deterministic efficacy
/// gate (no RNG) so the verdict stays replayable for desync forensics (#907).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerrainProfile {
    /// Cities, roads, dungeons, underground, indoors — structured terrain where
    /// plain DETECT HIDDEN is at full strength.
    #[default]
    Structured,
    /// Open wilderness (field, forest, hills, desert) — plain DETECT HIDDEN is
    /// too weak to reveal a hidden target here; ACUTE VISION is the counter.
    Wilderness,
}

impl TerrainProfile {
    /// Whether plain DETECT HIDDEN (without ACUTE VISION) can reveal a `hidden`
    /// target here. Effective only in structured terrain (#1600).
    pub fn detect_hidden_effective(self) -> bool {
        matches!(self, TerrainProfile::Structured)
    }
}

/// The sense channels an observer possesses. Names mirror the detection suite in
/// `abilities_stealth_kits.rs` (#1618).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ObserverSenses {
    pub detect_hidden: bool,
    pub detect_invisibility: bool,
    pub acute_vision: bool,
    pub detect_magic: bool,
}

/// A world entity as the resolver sees the TRUTH. This is engine-internal and is
/// NEVER handed to an agent; only the derived percepts cross the boundary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerceptTargetInput {
    pub id: String,
    pub body_id: SimBodyId,
    pub faction: String,
    pub position: FixedVec3,
    pub nav_cell: NavCellCoord,
    pub alive: bool,
    pub concealment: ConcealmentState,
    /// Terrain class the target occupies, gating DETECT HIDDEN efficacy (#1600).
    pub terrain: TerrainProfile,
    /// Whether the target is producing audible noise this tick. Sneaking / quiet
    /// movement set this false AT THE SOURCE (that is where silence is decided).
    pub emits_sound: bool,
    pub sound_kind: SoundKind,
    /// Whether the target carries a magically detectable aura this tick.
    pub magic_aura: bool,
    pub magic_aura_kind: MagicAura,
}

/// An observer as the resolver sees the truth.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerceptObserverInput {
    pub id: String,
    pub body_id: SimBodyId,
    pub faction: String,
    pub position: FixedVec3,
    pub nav_cell: NavCellCoord,
    pub sight_range_fp: i64,
    pub hearing_range_fp: i64,
    pub attack_range_fp: i64,
    pub threat_range_fp: i64,
    pub senses: ObserverSenses,
}

/// A SEEN entity. Sight grants full identity and location — you know who and
/// where. This is the only percept type that carries an id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SightPercept {
    pub entity_id: String,
    pub body_id: SimBodyId,
    pub faction: String,
    pub nav_cell: NavCellCoord,
    pub distance_fp: i64,
    pub distance_band: RoughDistance,
    pub direction: PerceptDirection,
    pub in_attack_range: bool,
    pub in_threat_range: bool,
}

/// A HEARD event: direction + rough distance + coarse kind. The struct has NO
/// id/faction field, so identity cannot leak through hearing (#1624).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoundPercept {
    pub direction: PerceptDirection,
    pub distance_band: RoughDistance,
    pub kind: SoundKind,
}

/// A SENSED magical aura: direction + rough distance + coarse aura. No identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MagicPercept {
    pub direction: PerceptDirection,
    pub distance_band: RoughDistance,
    pub aura: MagicAura,
}

/// Why a mob did or did not aggro. Aggro runs on the FILTERED pipeline — only
/// SEEN hostiles can be targeted, mirroring an "awareness-filtered target
/// selector" (the AI ignores targets it has not sensed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AggroReason {
    NoVisibleHostile,
    VisibleHostileInThreat,
    VisibleHostileOutOfThreat,
}

/// A mob aggro decision derived purely from an observer's sight percepts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AggroDecision {
    pub aggroed: bool,
    pub target_entity_id: Option<String>,
    pub target_distance_fp: Option<i64>,
    pub in_attack_range: bool,
    pub reason: AggroReason,
}

/// Everything a single observer perceives this tick, per channel, plus the mob
/// aggro decision. This is the per-observer PerceptionVerdict (#1600) made
/// concrete and hashable for FSV readback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObserverPerceptContext {
    pub schema: String,
    pub observer_id: String,
    pub observer_body_id: SimBodyId,
    pub faction: String,
    pub tick: u64,
    pub sim_state_hash: u64,
    pub senses: ObserverSenses,
    pub sight: Vec<SightPercept>,
    pub sound: Vec<SoundPercept>,
    pub magic: Vec<MagicPercept>,
    pub aggro: AggroDecision,
    pub fnv1a64: String,
}

impl ObserverPerceptContext {
    /// True when the observer perceives NOTHING on any channel — the provable
    /// state a non-detector must reach against a silent hidden entity (#1624).
    pub fn is_empty(&self) -> bool {
        self.sight.is_empty() && self.sound.is_empty() && self.magic.is_empty()
    }
}

/// The scripted gauntlet result: one subject entity walked past a roster of
/// detector and non-detector observers, each observer's percept context
/// resolved independently. Persisted + read back for FSV.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerceptionGauntletReport {
    pub schema: String,
    pub gauntlet_id: String,
    pub tick: u64,
    pub sim_state_hash: u64,
    /// The id of the concealed subject the gauntlet is probing for. Present here
    /// (the report is engine truth) but MUST be byte-absent from any
    /// non-detector observer's serialized context.
    pub subject_entity_id: String,
    pub observer_count: usize,
    pub observers: Vec<ObserverPerceptContext>,
    pub fnv1a64: String,
}

/// The percept-only view an agent's prompt/context is assembled from. It holds
/// ONLY bounded, Ward-safe strings derived from percepts — never omniscient
/// world state. The agent context builder consumes THIS, so a concealed entity
/// that produced no percept is byte-absent from the prompt surface (#1624).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPerceptionContext {
    pub schema: String,
    pub observer_id: String,
    pub tick: u64,
    /// Named, SEEN entities the agent may reason about by identity.
    pub visible_entities: Vec<String>,
    /// One bounded fact line per percept, the text a prompt is rendered from.
    pub perceived_facts: Vec<String>,
    /// The mob/agent's current aggro target, if any (always a seen entity).
    pub aggro_target: Option<String>,
}
