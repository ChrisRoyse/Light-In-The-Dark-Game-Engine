//! Home-terrain catalog schema and authored rows (#1612).
//!
//! Discrete race legality + ability swap lists + a `terrain_tag` for
//! buff-on-tag. Helpfile 477 (`https://carrionfields.net/helpsearch.php?id=477`,
//! `'WILDERNESS FAMILIARITY'`) was fetched and has no numeric creep /
//! camouflage / dodge / herb / move-cost tenths, so this catalog does not
//! invent magnitude fields. Display names are originalized (#984).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::race_specs_types::{
    ASHEN_HUMAN_RACE_ID, ASHKIN_DEEP_RACE_ID, ASHKIN_MIXED_RACE_ID, CENTAUR_RACE_ID,
    CLOUD_GIANT_RACE_ID, DEEP_KIN_RACE_ID, DWARF_RACE_ID, ELF_RACE_ID, FELISAR_RACE_ID,
    FIRE_GIANT_RACE_ID, FROST_GIANT_RACE_ID, GNOME_RACE_ID, GOBLIN_RACE_ID, HALF_ELF_RACE_ID,
    MINOTAUR_RACE_ID, ONYX_KIN_RACE_ID, ORC_RACE_ID, SAUR_RACE_ID, STORM_GIANT_RACE_ID,
    SYLPHKIN_RACE_ID, WOOD_ELF_RACE_ID,
};

pub const RPG_RANGER_HOME_TERRAIN_SCHEMA: &str = "litd.rpg.ranger_home_terrain.v1";
pub const RANGER_HOME_TERRAIN_CATALOG_ID: &str = "catalog.ashen_reach.ranger_home_terrain";
pub const RANGER_HOME_TERRAIN_SOURCE_ISSUE: u32 = 1612;
pub const RANGER_HOME_TERRAIN_MECHANICS_URL: &str = "https://wiki.carrionfields.net/class/ranger";

pub const TERRAIN_FORESTER_ID: &str = "terrain.forester";
pub const TERRAIN_PLAINSRUNNER_ID: &str = "terrain.plainsrunner";
pub const TERRAIN_BEDOUIN_ID: &str = "terrain.bedouin";
pub const TERRAIN_MOUNTAINEER_ID: &str = "terrain.mountaineer";
pub const TERRAIN_CAVERNDWELLER_ID: &str = "terrain.caverndweller";
pub const TERRAIN_MARSHDWELLER_ID: &str = "terrain.marshdweller";
pub const TERRAIN_MARINER_ID: &str = "terrain.mariner";

pub const TERRAIN_TAG_FOREST: &str = "terrain.forest";
pub const TERRAIN_TAG_PLAINS: &str = "terrain.plains";
pub const TERRAIN_TAG_DESERT: &str = "terrain.desert";
pub const TERRAIN_TAG_MOUNTAIN: &str = "terrain.mountain";
pub const TERRAIN_TAG_UNDERGROUND: &str = "terrain.underground";
pub const TERRAIN_TAG_SWAMP: &str = "terrain.swamp";
pub const TERRAIN_TAG_WATER: &str = "terrain.water";
pub const TERRAIN_TAG_CITY: &str = "terrain.city";

pub const ALL_HOME_TERRAIN_IDS: [&str; 7] = [
    TERRAIN_FORESTER_ID,
    TERRAIN_PLAINSRUNNER_ID,
    TERRAIN_BEDOUIN_ID,
    TERRAIN_MOUNTAINEER_ID,
    TERRAIN_CAVERNDWELLER_ID,
    TERRAIN_MARSHDWELLER_ID,
    TERRAIN_MARINER_ID,
];

/// Races on `ClassRaceAccess::Restricted` in `class_specs_fixture_ranger.rs`.
/// Transcribed because that fixture is test-only.
pub const RANGER_RACE_ACCESS: [&str; 14] = [
    ASHEN_HUMAN_RACE_ID,
    ELF_RACE_ID,
    WOOD_ELF_RACE_ID,
    HALF_ELF_RACE_ID,
    ASHKIN_MIXED_RACE_ID,
    FROST_GIANT_RACE_ID,
    FELISAR_RACE_ID,
    SAUR_RACE_ID,
    STORM_GIANT_RACE_ID,
    FIRE_GIANT_RACE_ID,
    ASHKIN_DEEP_RACE_ID,
    SYLPHKIN_RACE_ID,
    GNOME_RACE_ID,
    DEEP_KIN_RACE_ID,
];

pub const AUTHORED_RACE_IDS: [&str; 21] = [
    ASHEN_HUMAN_RACE_ID,
    ELF_RACE_ID,
    HALF_ELF_RACE_ID,
    ASHKIN_MIXED_RACE_ID,
    ASHKIN_DEEP_RACE_ID,
    WOOD_ELF_RACE_ID,
    DWARF_RACE_ID,
    ONYX_KIN_RACE_ID,
    GNOME_RACE_ID,
    DEEP_KIN_RACE_ID,
    ORC_RACE_ID,
    GOBLIN_RACE_ID,
    MINOTAUR_RACE_ID,
    STORM_GIANT_RACE_ID,
    FIRE_GIANT_RACE_ID,
    FROST_GIANT_RACE_ID,
    CLOUD_GIANT_RACE_ID,
    SYLPHKIN_RACE_ID,
    FELISAR_RACE_ID,
    SAUR_RACE_ID,
    CENTAUR_RACE_ID,
];

/// #1612 named constraints mapped to authored RaceSpec ids.
pub const NAMED_CONSTRAINTS: &[(&str, &[&str], &str)] = &[
    (
        ASHKIN_DEEP_RACE_ID,
        &[TERRAIN_MARSHDWELLER_ID, TERRAIN_CAVERNDWELLER_ID],
        "issue1612.dark_elf_marsh_cavern",
    ),
    (
        STORM_GIANT_RACE_ID,
        &[TERRAIN_MARINER_ID],
        "issue1612.storm_giant_mariner",
    ),
    (
        FIRE_GIANT_RACE_ID,
        &[TERRAIN_BEDOUIN_ID, TERRAIN_CAVERNDWELLER_ID],
        "issue1612.fire_giant_bedouin_cavern",
    ),
    (
        DEEP_KIN_RACE_ID,
        &[TERRAIN_MOUNTAINEER_ID, TERRAIN_CAVERNDWELLER_ID],
        "issue1612.svirfnebli_mountain_cavern",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RangerHomeTerrainSpec {
    pub terrain_id: String,
    pub display_name: String,
    pub source_issue: u32,
    pub mechanics_source_url: String,
    pub terrain_tag: String,
    pub lost_ability_ids: Vec<String>,
    pub gained_ability_ids: Vec<String>,
    pub notes: Vec<String>,
}

/// Per-race legal home-terrain ids. Named #1612 constraints are exact; every
/// other authored RaceSpec is full-seven only when ranger `race_access`
/// already allows that race, otherwise `legal_terrain_ids` is empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RaceHomeTerrainLegality {
    pub race_id: String,
    pub legal_terrain_ids: Vec<String>,
    pub ranger_class_access: bool,
    pub constraint_source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RangerHomeTerrainCatalog {
    pub schema: String,
    pub catalog_id: String,
    pub source_issue: u32,
    pub mechanics_source_url: String,
    pub terrains: Vec<RangerHomeTerrainSpec>,
    pub race_legality: Vec<RaceHomeTerrainLegality>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RangerHomeTerrainReadback {
    pub schema: String,
    pub catalog_id: String,
    pub source_issue: u32,
    pub terrain_count: usize,
    pub terrain_ids: Vec<String>,
    pub race_row_count: usize,
    pub ranger_access_race_count: usize,
    pub named_constraint_race_count: usize,
    pub closed_race_count: usize,
    pub catalog_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeTerrainEvaluation {
    pub chosen_terrain_id: String,
    pub standing_tag: String,
    pub terrain_tag: String,
    pub familiarity_active: bool,
}

pub fn ranger_home_terrain_catalog() -> RangerHomeTerrainCatalog {
    RangerHomeTerrainCatalog {
        schema: RPG_RANGER_HOME_TERRAIN_SCHEMA.to_string(),
        catalog_id: RANGER_HOME_TERRAIN_CATALOG_ID.to_string(),
        source_issue: RANGER_HOME_TERRAIN_SOURCE_ISSUE,
        mechanics_source_url: RANGER_HOME_TERRAIN_MECHANICS_URL.to_string(),
        terrains: vec![
            terrain(
                TERRAIN_FORESTER_ID,
                "Canopyborn",
                TERRAIN_TAG_FOREST,
                &[],
                &[],
                &["Baseline home terrain; no listed ability swaps (true traditionalist)."],
            ),
            terrain(
                TERRAIN_PLAINSRUNNER_ID,
                "Horizonstrider",
                TERRAIN_TAG_PLAINS,
                &["snare"],
                &["bramble_pit", "pursuit", "plainsrunning"],
                &[],
            ),
            terrain(
                TERRAIN_BEDOUIN_ID,
                "Dunewalker",
                TERRAIN_TAG_DESERT,
                &["bearcharge", "snare", "charge", "entangle"],
                &[
                    "whirling_simoon",
                    "sandswirl",
                    "stash",
                    "endure_heat",
                    "dervish_dance",
                ],
                &[],
            ),
            terrain(
                TERRAIN_MOUNTAINEER_ID,
                "Ridgewalker",
                TERRAIN_TAG_MOUNTAIN,
                &["scrolls", "protection_heat_cold", "bark_skin", "backrake"],
                &["endure_cold", "boreal_wind", "sure_footing"],
                &[],
            ),
            terrain(
                TERRAIN_CAVERNDWELLER_ID,
                "Hollowborn",
                TERRAIN_TAG_UNDERGROUND,
                &["call_lightning", "control_weather", "entangle"],
                &[
                    "cavernfall",
                    "deafening_howl",
                    "rebounding_strike",
                    "shadowstride",
                    "smokescreen",
                    "sure_footing",
                ],
                &[],
            ),
            terrain(
                TERRAIN_MARSHDWELLER_ID,
                "Fenwalker",
                TERRAIN_TAG_SWAMP,
                &["scrolls", "charge", "bearcharge", "find_water"],
                &[
                    "swarm_of_leeches",
                    "bloodletting",
                    "draw_breath",
                    "pursuit",
                    "scourge_of_mosquitoes",
                    "swampmire",
                ],
                &[],
            ),
            terrain(
                TERRAIN_MARINER_ID,
                "Tideborn",
                TERRAIN_TAG_WATER,
                &["charge", "snare", "pathfinding"],
                &[
                    "netcasting",
                    "navigation",
                    "harpoon",
                    "stormcalling",
                    "draw_breath",
                ],
                &[],
            ),
        ],
        race_legality: race_legality_rows(),
    }
}

pub fn ranger_access_set() -> BTreeSet<&'static str> {
    RANGER_RACE_ACCESS.iter().copied().collect()
}

pub fn authored_race_set() -> BTreeSet<&'static str> {
    AUTHORED_RACE_IDS.iter().copied().collect()
}

pub fn named_constraint_map() -> BTreeMap<&'static str, (Vec<String>, String)> {
    NAMED_CONSTRAINTS
        .iter()
        .map(|(race_id, terrains, source)| {
            (
                *race_id,
                (
                    terrains.iter().map(|id| (*id).to_string()).collect(),
                    (*source).to_string(),
                ),
            )
        })
        .collect()
}

fn terrain(
    terrain_id: &str,
    display_name: &str,
    terrain_tag: &str,
    lost: &[&str],
    gained: &[&str],
    notes: &[&str],
) -> RangerHomeTerrainSpec {
    RangerHomeTerrainSpec {
        terrain_id: terrain_id.to_string(),
        display_name: display_name.to_string(),
        source_issue: RANGER_HOME_TERRAIN_SOURCE_ISSUE,
        mechanics_source_url: RANGER_HOME_TERRAIN_MECHANICS_URL.to_string(),
        terrain_tag: terrain_tag.to_string(),
        lost_ability_ids: lost.iter().map(|id| (*id).to_string()).collect(),
        gained_ability_ids: gained.iter().map(|id| (*id).to_string()).collect(),
        notes: notes.iter().map(|note| (*note).to_string()).collect(),
    }
}

fn race_legality_rows() -> Vec<RaceHomeTerrainLegality> {
    let ranger_access = ranger_access_set();
    let named = named_constraint_map();
    AUTHORED_RACE_IDS
        .iter()
        .map(|race_id| {
            if let Some((ids, source)) = named.get(*race_id) {
                RaceHomeTerrainLegality {
                    race_id: (*race_id).to_string(),
                    legal_terrain_ids: ids.clone(),
                    ranger_class_access: true,
                    constraint_source: source.clone(),
                }
            } else if ranger_access.contains(*race_id) {
                RaceHomeTerrainLegality {
                    race_id: (*race_id).to_string(),
                    legal_terrain_ids: ALL_HOME_TERRAIN_IDS
                        .iter()
                        .map(|id| (*id).to_string())
                        .collect(),
                    ranger_class_access: true,
                    constraint_source: "class_specs_fixture_ranger.race_access.full_seven"
                        .to_string(),
                }
            } else {
                RaceHomeTerrainLegality {
                    race_id: (*race_id).to_string(),
                    legal_terrain_ids: Vec::new(),
                    ranger_class_access: false,
                    constraint_source: "class_specs_fixture_ranger.race_access.closed".to_string(),
                }
            }
        })
        .collect()
}
