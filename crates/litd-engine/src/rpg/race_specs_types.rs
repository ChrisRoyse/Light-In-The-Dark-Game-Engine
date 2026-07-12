use serde::{Deserialize, Serialize};

use super::attributes_types::AttributeScores;

pub const RPG_RACE_SPEC_SCHEMA: &str = "litd.rpg.race_spec.v1";
pub const ASHEN_HUMAN_RACE_ID: &str = "race.ashen_human";
pub const ELF_RACE_ID: &str = "race.elf";
// #1001-#1018 race ids (Carrion Fields factual mechanics; names/lore originalized per #984).
pub const HALF_ELF_RACE_ID: &str = "race.half_elf";
pub const ASHKIN_MIXED_RACE_ID: &str = "race.ashkin_mixed";
pub const ASHKIN_DEEP_RACE_ID: &str = "race.ashkin_deep";
pub const WOOD_ELF_RACE_ID: &str = "race.wood_elf";
pub const DWARF_RACE_ID: &str = "race.dwarf";
pub const ONYX_KIN_RACE_ID: &str = "race.onyx_kin";
pub const GNOME_RACE_ID: &str = "race.gnome";
pub const DEEP_KIN_RACE_ID: &str = "race.deep_kin";
pub const ORC_RACE_ID: &str = "race.orc";
pub const GOBLIN_RACE_ID: &str = "race.goblin";
pub const MINOTAUR_RACE_ID: &str = "race.minotaur";
pub const STORM_GIANT_RACE_ID: &str = "race.storm_giant";
pub const FIRE_GIANT_RACE_ID: &str = "race.fire_giant";
pub const FROST_GIANT_RACE_ID: &str = "race.frost_giant";
pub const CLOUD_GIANT_RACE_ID: &str = "race.cloud_giant";
pub const SYLPHKIN_RACE_ID: &str = "race.sylphkin";
pub const FELISAR_RACE_ID: &str = "race.felisar";
pub const SAUR_RACE_ID: &str = "race.saur";
// #1019 Centaur (Carrion Fields factual mechanics; names/lore originalized per #984).
pub const CENTAUR_RACE_ID: &str = "race.centaur";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceSpec {
    pub schema: String,
    pub race_id: String,
    pub display_name: String,
    pub player_facing_canon_name: String,
    pub source_issue: u32,
    pub canon_issues: Vec<u32>,
    pub mechanics_source_url: String,
    pub source_history_label: String,
    pub culture_summary: String,
    pub stat_caps: AttributeScores,
    pub alignment: RaceAccessRule,
    pub ethos: RaceAccessRule,
    pub size: RaceSize,
    pub resistances: Vec<RaceResistanceProfile>,
    pub vulnerabilities: Vec<RaceResistanceProfile>,
    pub innate_abilities: Vec<RaceInnateAbility>,
    pub vision: RaceVision,
    pub class_access: RaceClassAccess,
    pub experience_penalty_percent: u16,
    pub hometowns: Vec<RaceHometown>,
    pub visual: RaceVisualContract,
    pub implementation_notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RaceAccessRule {
    Any,
    Restricted { values: Vec<String> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RaceSize {
    Small,
    Medium,
    Large,
    Giant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceResistanceProfile {
    pub resistance_id: String,
    pub amount: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceInnateAbility {
    pub ability_id: String,
    pub display_name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceVision {
    pub infravision: bool,
    pub infravision_tiles: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RaceClassAccess {
    All,
    Restricted { class_ids: Vec<String> },
    // #1000: CF races are frequently authored as "any profession EXCEPT <list>"
    // (e.g. the Elf is barred from Druid/Anti-Paladin/Necromancer/Assassin/Shaman).
    // `Restricted` is an allowlist and cannot express that without enumerating an
    // as-yet-unbuilt class roster, so a denylist variant records the factual mechanic
    // exactly as the source states it.
    AllExcept { class_ids: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceHometown {
    pub origin_id: String,
    pub display_name: String,
    pub canon_place: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceVisualContract {
    pub renderer: String,
    pub model_id: String,
    pub skeleton_id: String,
    pub required_animations: Vec<String>,
    pub silhouette: String,
    pub material_notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceSpecReadback {
    pub schema: String,
    pub race_id: String,
    pub display_name: String,
    pub player_facing_canon_name: String,
    pub source_issue: u32,
    pub stat_caps: AttributeScores,
    pub alignment: RaceAccessRule,
    pub ethos: RaceAccessRule,
    pub size: RaceSize,
    pub resistance_count: usize,
    pub vulnerability_count: usize,
    pub innate_ability_count: usize,
    pub infravision: bool,
    pub class_access: RaceClassAccess,
    pub experience_penalty_percent: u16,
    pub hometown_count: usize,
    pub visual_renderer: String,
    pub animation_count: usize,
    pub race_spec_sha256: String,
}
