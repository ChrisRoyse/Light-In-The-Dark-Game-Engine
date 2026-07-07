use serde::{Deserialize, Serialize};

use super::{InfernalCircleId, InfernalHazardKind};

pub const RPG_INFERNAL_ZONES_SCHEMA: &str = "litd.rpg.infernal_zones.v1";
pub const ASHEN_REACH_INFERNAL_ZONES_POLICY_ID: &str = "server.ashen_reach.infernal_zones.default";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InfernalZoneExitKind {
    Descend,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfernalZonePolicy {
    pub schema: String,
    pub server_policy_id: String,
    pub source_issue: u32,
    pub built_in_map_required: bool,
    pub entry_circle: InfernalCircleId,
    pub terminal_circle: InfernalCircleId,
    pub zones: Vec<InfernalZoneNode>,
}

impl InfernalZonePolicy {
    pub fn ashen_reach_defaults() -> Self {
        Self {
            schema: RPG_INFERNAL_ZONES_SCHEMA.to_string(),
            server_policy_id: ASHEN_REACH_INFERNAL_ZONES_POLICY_ID.to_string(),
            source_issue: 1067,
            built_in_map_required: false,
            entry_circle: InfernalCircleId::Threshold,
            terminal_circle: InfernalCircleId::ObsidianThrone,
            zones: vec![
                zone(
                    InfernalCircleId::Threshold,
                    "zone.infernal.threshold.ashgate",
                    "Threshold of Cinders",
                    1,
                    "hazard.infernal.threshold.ash_heat",
                    InfernalHazardKind::Heat,
                    &[
                        "mob.infernal.ash_imp",
                        "mob.infernal.cinder_cultist",
                        "mob.infernal.gatebound_wretch",
                    ],
                    "lord.infernal.threshold.ashgate_warden",
                    reset("reset.infernal.threshold.ashfall", 45),
                    repop("repop.infernal.threshold.gateguard", 18, 12, 1, true),
                    vec![exit(
                        "exit.infernal.threshold.to_ember_wastes",
                        InfernalCircleId::EmberWastes,
                        Some("gate.infernal.cindermark_clearance"),
                    )],
                    false,
                    false,
                ),
                zone(
                    InfernalCircleId::EmberWastes,
                    "zone.infernal.ember_wastes.lava_fields",
                    "Ember Wastes",
                    2,
                    "hazard.infernal.ember_wastes.lava_surge",
                    InfernalHazardKind::Heat,
                    &[
                        "mob.infernal.ember_imp",
                        "mob.infernal.lava_behemoth",
                        "mob.infernal.cinder_hound",
                    ],
                    "lord.infernal.ember_wastes.cinder_baron",
                    reset("reset.infernal.ember_wastes.lava_shift", 50),
                    repop("repop.infernal.ember_wastes.hunters", 24, 10, 2, true),
                    vec![exit(
                        "exit.infernal.ember_wastes.to_iron_bastion",
                        InfernalCircleId::IronBastion,
                        Some("gate.infernal.ember_chain"),
                    )],
                    false,
                    false,
                ),
                zone(
                    InfernalCircleId::IronBastion,
                    "zone.infernal.iron_bastion.warworks",
                    "Iron Bastion",
                    3,
                    "hazard.infernal.iron_bastion.furnace_works",
                    InfernalHazardKind::Heat,
                    &[
                        "mob.infernal.iron_legionary",
                        "mob.infernal.hell_knight",
                        "mob.infernal.chain_artillerist",
                    ],
                    "lord.infernal.iron_bastion.iron_praetor",
                    reset("reset.infernal.iron_bastion.siege_cycle", 55),
                    repop("repop.infernal.iron_bastion.legions", 30, 9, 3, true),
                    vec![exit(
                        "exit.infernal.iron_bastion.to_hungering_dark",
                        InfernalCircleId::HungeringDark,
                        Some("gate.infernal.bastion_understair"),
                    )],
                    false,
                    false,
                ),
                zone(
                    InfernalCircleId::HungeringDark,
                    "zone.infernal.hungering_dark.maw_caves",
                    "Hungering Dark",
                    4,
                    "hazard.infernal.hungering_dark.light_starvation",
                    InfernalHazardKind::DarkPressure,
                    &[
                        "mob.infernal.eyeless_stalker",
                        "mob.infernal.hollow_maw",
                        "mob.infernal.dark_pressure_acolyte",
                    ],
                    "lord.infernal.hungering_dark.the_maw",
                    reset("reset.infernal.hungering_dark.torch_death", 60),
                    repop("repop.infernal.hungering_dark.stalkers", 32, 8, 4, true),
                    vec![exit(
                        "exit.infernal.hungering_dark.to_wailing_tombs",
                        InfernalCircleId::WailingTombs,
                        Some("gate.infernal.bone_chorus"),
                    )],
                    false,
                    false,
                ),
                zone(
                    InfernalCircleId::WailingTombs,
                    "zone.infernal.wailing_tombs.bone_choir",
                    "Wailing Tombs",
                    5,
                    "hazard.infernal.wailing_tombs.soul_refrain",
                    InfernalHazardKind::SoulDrain,
                    &[
                        "mob.infernal.wailing_wraith",
                        "mob.infernal.bone_choir",
                        "mob.infernal.gravebound_alchemist",
                    ],
                    "lord.infernal.wailing_tombs.choirmaster",
                    reset("reset.infernal.wailing_tombs.dirge_cycle", 70),
                    repop("repop.infernal.wailing_tombs.dead", 36, 8, 5, true),
                    vec![exit(
                        "exit.infernal.wailing_tombs.to_molten_throne_road",
                        InfernalCircleId::MoltenThroneRoad,
                        Some("gate.infernal.dirge_sigil"),
                    )],
                    true,
                    false,
                ),
                zone(
                    InfernalCircleId::MoltenThroneRoad,
                    "zone.infernal.molten_throne_road.relic_vault",
                    "Molten Throne-road",
                    6,
                    "hazard.infernal.molten_throne_road.crown_lava",
                    InfernalHazardKind::Heat,
                    &[
                        "mob.infernal.throne_road_jailer",
                        "mob.infernal.chained_sentinel",
                        "mob.infernal.relic_vault_keeper",
                    ],
                    "lord.infernal.molten_throne_road.throne_warden",
                    reset("reset.infernal.molten_throne_road.vault_lock", 80),
                    repop("repop.infernal.molten_throne_road.vanguard", 40, 7, 6, true),
                    vec![exit(
                        "exit.infernal.molten_throne_road.to_obsidian_throne",
                        InfernalCircleId::ObsidianThrone,
                        Some("gate.infernal.obsidian_crown"),
                    )],
                    false,
                    true,
                ),
                zone(
                    InfernalCircleId::ObsidianThrone,
                    "zone.infernal.obsidian_throne.crown_chamber",
                    "Obsidian Throne",
                    7,
                    "hazard.infernal.obsidian_throne.name_burn",
                    InfernalHazardKind::SoulDrain,
                    &[
                        "mob.infernal.archdevil_guard",
                        "mob.infernal.obsidian_seraph",
                        "mob.infernal.name_eater",
                    ],
                    "lord.infernal.obsidian_throne.maldrithax",
                    reset("reset.infernal.obsidian_throne.audience", 120),
                    repop("repop.infernal.obsidian_throne.guard", 28, 15, 7, false),
                    Vec::new(),
                    false,
                    false,
                ),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfernalZoneNode {
    pub circle_id: InfernalCircleId,
    pub zone_id: String,
    pub display_name: String,
    pub depth: u8,
    pub hazard_profile_id: String,
    pub hazard_kind: InfernalHazardKind,
    pub mob_population_ids: Vec<String>,
    pub ruler_ref: String,
    pub reset_profile: InfernalResetProfile,
    pub repop_profile: InfernalRepopProfile,
    pub exits: Vec<InfernalZoneExit>,
    pub withering_reagent_source: bool,
    pub relic_vault_source: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfernalResetProfile {
    pub reset_id: String,
    pub interval_minutes: u16,
    pub clears_unlooted_corpses: bool,
    pub resets_hazard_emitters: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfernalRepopProfile {
    pub repop_id: String,
    pub baseline_mob_budget: u16,
    pub repop_interval_minutes: u16,
    pub max_pressure_tier: u8,
    pub ruler_respawns: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfernalZoneExit {
    pub exit_id: String,
    pub kind: InfernalZoneExitKind,
    pub to_circle_id: InfernalCircleId,
    pub locked_by_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfernalZoneTopologyReadback {
    pub schema: String,
    pub server_policy_id: String,
    pub source_issue: u32,
    pub zone_count: usize,
    pub built_in_map_required: bool,
    pub entry_circle: InfernalCircleId,
    pub terminal_circle: InfernalCircleId,
    pub chain: Vec<InfernalZoneChainStep>,
    pub wailing_tombs_reagent_source: bool,
    pub throne_road_relic_vault_source: bool,
    pub policy_sha256: String,
    pub attrition_policy_sha256: String,
    pub result_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfernalZoneChainStep {
    pub depth: u8,
    pub circle_id: InfernalCircleId,
    pub zone_id: String,
    pub display_name: String,
    pub hazard_profile_id: String,
    pub hazard_kind: InfernalHazardKind,
    pub attrition_health_damage_per_tick: i32,
    pub attrition_constitution_strain_per_tick: i32,
    pub mob_population_count: usize,
    pub ruler_ref: String,
    pub reset_id: String,
    pub repop_id: String,
    pub descends_to: Option<InfernalCircleId>,
}

fn zone(
    circle_id: InfernalCircleId,
    zone_id: &str,
    display_name: &str,
    depth: u8,
    hazard_profile_id: &str,
    hazard_kind: InfernalHazardKind,
    mob_population_ids: &[&str],
    ruler_ref: &str,
    reset_profile: InfernalResetProfile,
    repop_profile: InfernalRepopProfile,
    exits: Vec<InfernalZoneExit>,
    withering_reagent_source: bool,
    relic_vault_source: bool,
) -> InfernalZoneNode {
    InfernalZoneNode {
        circle_id,
        zone_id: zone_id.to_string(),
        display_name: display_name.to_string(),
        depth,
        hazard_profile_id: hazard_profile_id.to_string(),
        hazard_kind,
        mob_population_ids: mob_population_ids.iter().map(|id| id.to_string()).collect(),
        ruler_ref: ruler_ref.to_string(),
        reset_profile,
        repop_profile,
        exits,
        withering_reagent_source,
        relic_vault_source,
    }
}

fn reset(reset_id: &str, interval_minutes: u16) -> InfernalResetProfile {
    InfernalResetProfile {
        reset_id: reset_id.to_string(),
        interval_minutes,
        clears_unlooted_corpses: true,
        resets_hazard_emitters: true,
    }
}

fn repop(
    repop_id: &str,
    baseline_mob_budget: u16,
    repop_interval_minutes: u16,
    max_pressure_tier: u8,
    ruler_respawns: bool,
) -> InfernalRepopProfile {
    InfernalRepopProfile {
        repop_id: repop_id.to_string(),
        baseline_mob_budget,
        repop_interval_minutes,
        max_pressure_tier,
        ruler_respawns,
    }
}

fn exit(
    exit_id: &str,
    to_circle_id: InfernalCircleId,
    locked_by_ref: Option<&str>,
) -> InfernalZoneExit {
    InfernalZoneExit {
        exit_id: exit_id.to_string(),
        kind: InfernalZoneExitKind::Descend,
        to_circle_id,
        locked_by_ref: locked_by_ref.map(str::to_string),
    }
}
