use crate::rpg::{
    ASHEN_HUMAN_RACE_ID, AttributeScores, RPG_RACE_SPEC_SCHEMA, RaceAccessRule, RaceAttributeCaps,
    RaceClassAccess, RaceHometown, RaceSize, RaceSpec, RaceVision, RaceVisualContract,
    race_attribute_caps,
};

pub(crate) fn human_race_spec() -> RaceSpec {
    RaceSpec {
        schema: RPG_RACE_SPEC_SCHEMA.to_string(),
        race_id: ASHEN_HUMAN_RACE_ID.to_string(),
        display_name: "Human".to_string(),
        player_facing_canon_name: "Human".to_string(),
        source_issue: 999,
        canon_issues: vec![985, 999, 1055, 1059],
        mechanics_source_url: "https://wiki.carrionfields.net/race/human".to_string(),
        source_history_label: "CF Human factual mechanics source only".to_string(),
        culture_summary:
            "City-born houses of Galdmere, road families, old noble remnants, and frontier settlers."
                .to_string(),
        stat_caps: AttributeScores::new(20, 20, 20, 20, 20, 20),
        alignment: RaceAccessRule::Any,
        ethos: RaceAccessRule::Any,
        size: RaceSize::Medium,
        resistances: Vec::new(),
        vulnerabilities: Vec::new(),
        innate_abilities: Vec::new(),
        vision: RaceVision {
            infravision: false,
            infravision_tiles: 0,
        },
        class_access: RaceClassAccess::All,
        experience_penalty_percent: 0,
        hometowns: vec![
            home("origin.galdmere.human_house", "Galdmere House", "Galdmere"),
            home("origin.vhael.road_family", "Road Family", "Galdmere roads"),
            home(
                "origin.ashen_reach.frontier",
                "Reach Frontier",
                "The Ashen Reach",
            ),
        ],
        visual: RaceVisualContract {
            renderer: "Rust/wgpu".to_string(),
            model_id: "model.kindred.human.vhael_adventurer".to_string(),
            skeleton_id: "skeleton.biped.medium".to_string(),
            required_animations: vec![
                "idle".to_string(),
                "walk".to_string(),
                "run".to_string(),
                "attack_1h".to_string(),
                "attack_2h".to_string(),
                "cast".to_string(),
                "interact".to_string(),
                "death".to_string(),
            ],
            silhouette: "medium biped, versatile adventurer proportions".to_string(),
            material_notes: "Vhael-original clothing, armor, skin, hair, and road-worn variants; no copied race iconography.".to_string(),
        },
        implementation_notes: vec![
            "Humans may be any class.".to_string(),
            "Humans have no source-listed resistance, vulnerability, innate, or infravision block."
                .to_string(),
            "Player-facing local culture is Vhael-original per #1059.".to_string(),
        ],
    }
}

pub(crate) fn human_race_attribute_caps() -> RaceAttributeCaps {
    race_attribute_caps(&human_race_spec())
}

fn home(origin_id: &str, display_name: &str, canon_place: &str) -> RaceHometown {
    RaceHometown {
        origin_id: origin_id.to_string(),
        display_name: display_name.to_string(),
        canon_place: canon_place.to_string(),
    }
}
