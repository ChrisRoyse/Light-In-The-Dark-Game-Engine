use serde::{Deserialize, Serialize};

use super::abilities_types::AbilityKind;
use super::attributes_types::AttributeScores;
use super::race_specs_types::RaceAccessRule;

pub const RPG_CLASS_SPEC_SCHEMA: &str = "litd.rpg.class_spec.v1";
pub const WARRIOR_CLASS_ID: &str = "class.ashen_warrior";

/// A full class build spec: prime stat, alignment/ethos/race gates, leveled
/// abilities, specializations, legacies, gear access, and a Rust/wgpu visual
/// contract. Mirrors [`super::race_specs_types::RaceSpec`] so classes are
/// authorable through the same editor -> Calyx persist -> lower pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassSpec {
    pub schema: String,
    pub class_id: String,
    pub display_name: String,
    pub player_facing_canon_name: String,
    pub source_issue: u32,
    pub canon_issues: Vec<u32>,
    pub mechanics_source_url: String,
    pub source_history_label: String,
    pub concept_summary: String,
    pub prime_stat: PrimeStat,
    pub stat_minimums: AttributeScores,
    pub alignment: RaceAccessRule,
    pub ethos: RaceAccessRule,
    pub empowerment: bool,
    pub race_access: ClassRaceAccess,
    pub allowed_weapons: Vec<String>,
    pub allowed_armor: Vec<String>,
    pub leveled_abilities: Vec<ClassLeveledAbility>,
    pub specializations: Vec<ClassSpecialization>,
    pub specialization_choice_levels: Vec<u16>,
    pub legacies: Vec<ClassLegacy>,
    pub legacy_choice_levels: Vec<u16>,
    pub visual: ClassVisualContract,
    pub implementation_notes: Vec<String>,
}

/// The primary attribute a class trains toward. Reuses the same six-attribute
/// axis as [`AttributeScores`] so authoring stays consistent with the stats
/// pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimeStat {
    Strength,
    Intelligence,
    Wisdom,
    Dexterity,
    Constitution,
    Charisma,
}

impl PrimeStat {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Strength => "strength",
            Self::Intelligence => "intelligence",
            Self::Wisdom => "wisdom",
            Self::Dexterity => "dexterity",
            Self::Constitution => "constitution",
            Self::Charisma => "charisma",
        }
    }
}

/// The inverse of [`super::race_specs_types::RaceClassAccess`]: which races may
/// take this class. `All` means no race gate; `Restricted` lists the race ids
/// that may pick the class.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassRaceAccess {
    All,
    Restricted { race_ids: Vec<String> },
}

/// One ability the class learns at a given level. References an ability by id
/// (the ability mechanics live in the #961 ability framework / `AbilityCatalog`);
/// this row only says *when* the class gains access and, if the ability is
/// gated behind a specialization, *which* specialization unlocks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassLeveledAbility {
    pub level: u16,
    pub ability_id: String,
    pub display_name: String,
    pub kind: AbilityKind,
    pub specialization_id: Option<String>,
}

/// A specialization / path the class can choose (for Warriors: a weapon type).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassSpecialization {
    pub specialization_id: String,
    pub display_name: String,
    pub unlock_level: u16,
    pub description: String,
}

/// A legacy / capstone technique the class may adopt at a legacy choice level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassLegacy {
    pub legacy_id: String,
    pub display_name: String,
    pub description: String,
}

/// The Rust/wgpu visual contract for a class: the VFX theme and signature
/// ability effects the renderer must supply. Analogous to
/// [`super::race_specs_types::RaceVisualContract`] but VFX-oriented since a
/// class shares a race's body model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassVisualContract {
    pub renderer: String,
    pub vfx_theme_id: String,
    pub signature_vfx: Vec<String>,
    pub palette_notes: String,
    pub animation_notes: String,
}

/// Flattened, count-oriented view returned after validation. Mirrors
/// [`super::race_specs_types::RaceSpecReadback`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassSpecReadback {
    pub schema: String,
    pub class_id: String,
    pub display_name: String,
    pub player_facing_canon_name: String,
    pub source_issue: u32,
    pub prime_stat: PrimeStat,
    pub stat_minimums: AttributeScores,
    pub alignment: RaceAccessRule,
    pub ethos: RaceAccessRule,
    pub empowerment: bool,
    pub race_access: ClassRaceAccess,
    pub allowed_weapon_count: usize,
    pub allowed_armor_count: usize,
    pub leveled_ability_count: usize,
    pub specialist_ability_count: usize,
    pub specialization_count: usize,
    pub specialization_choice_count: usize,
    pub legacy_count: usize,
    pub legacy_choice_count: usize,
    pub visual_renderer: String,
    pub signature_vfx_count: usize,
    pub class_spec_sha256: String,
}
