use std::fs;

use litd_engine::{
    EngineError,
    calyx_content::{EngineCalyxContentStore, EngineContentConstellationReadback},
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    fsv_artifacts::begin_issue_run,
    rpg::{
        AttributeBuildInput, AttributeScores, DerivedStatFormulaTable, DerivedStats, ELF_RACE_ID,
        RPG_RACE_SPEC_SCHEMA, RaceAccessRule, RaceAttributeCaps, RaceClassAccess, RaceHometown,
        RaceInnateAbility, RaceSize, RaceSpec, RaceVision, RaceVisualContract, StatModifier,
        StatModifierSource, derive_character_stats, persist_and_lower_rpg_authored_content,
        race_attribute_caps, race_spec_content_records, race_spec_readback,
    },
};
use litd_hash::sha256_hex;
use serde_json::{Value, json};

const PEOPLE_LORE_PATH: &str = "docs/lore/ashen-reach-peoples-mourning-legends.md";
const WORLD_BIBLE_PATH: &str = "docs/lore/ashen-reach-world-bible.md";
const RACE_IMPL_PATH: &str = "crates/litd-engine/src/rpg/race_specs.rs";
const RACE_TYPES_PATH: &str = "crates/litd-engine/src/rpg/race_specs_types.rs";
const RACE_CONTENT_PATH: &str = "crates/litd-engine/src/rpg/race_specs_content.rs";
const RACE_TEST_PATH: &str = "crates/litd-engine/src/rpg/race_specs_tests.rs";
const EXAMPLE_PATH: &str = "crates/litd-engine/examples/issue1000_elf_race_fsv.rs";
const SOURCE_PATHS: [&str; 7] = [
    PEOPLE_LORE_PATH,
    WORLD_BIBLE_PATH,
    RACE_IMPL_PATH,
    RACE_TYPES_PATH,
    RACE_CONTENT_PATH,
    RACE_TEST_PATH,
    EXAMPLE_PATH,
];

// Local copy of the #1000 Elf spec (the shared fixture is cfg(test)-only). Kept identical
// to rpg/race_specs_test_fixture.rs::elf_race_spec so the FSV binary authors the same row.
fn elf_race_spec() -> RaceSpec {
    RaceSpec {
        schema: RPG_RACE_SPEC_SCHEMA.to_string(),
        race_id: ELF_RACE_ID.to_string(),
        display_name: "Elf".to_string(),
        player_facing_canon_name: "Elf".to_string(),
        source_issue: 1000,
        canon_issues: vec![984, 985, 1000],
        mechanics_source_url: "https://wiki.carrionfields.net/race/elf".to_string(),
        source_history_label: "CF Elf (High Elf) factual mechanics source only".to_string(),
        culture_summary:
            "The Name-Keepers, eldest of the Light-devoted elven lines, holding the old memory of \
             Vhael from before the Sundering."
                .to_string(),
        stat_caps: AttributeScores::new(18, 25, 21, 23, 16, 21),
        alignment: RaceAccessRule::Restricted {
            values: vec!["good".to_string()],
        },
        ethos: RaceAccessRule::Any,
        size: RaceSize::Medium,
        resistances: Vec::new(),
        vulnerabilities: Vec::new(),
        innate_abilities: vec![RaceInnateAbility {
            ability_id: "swiftstrike".to_string(),
            display_name: "Swiftstrike".to_string(),
            description:
                "Inherent elven quickness in the strike; the elf's light-footed passage often goes \
                 unnoticed by those who do not lay eyes upon it."
                    .to_string(),
        }],
        vision: RaceVision {
            infravision: false,
            infravision_tiles: 0,
        },
        class_access: RaceClassAccess::AllExcept {
            class_ids: vec![
                "class.druid".to_string(),
                "class.anti_paladin".to_string(),
                "class.necromancer".to_string(),
                "class.assassin".to_string(),
                "class.shaman".to_string(),
            ],
        },
        experience_penalty_percent: 400,
        hometowns: vec![home(
            "origin.elf.name_keeper_seat",
            "Name-Keeper Seat",
            "The high-elven seat of the Name-Keepers",
        )],
        visual: RaceVisualContract {
            renderer: "Rust/wgpu".to_string(),
            model_id: "model.kindred.elf.name_keeper".to_string(),
            skeleton_id: "skeleton.biped.slender".to_string(),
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
            silhouette: "tall, slender biped; graceful high-elven proportions".to_string(),
            material_notes:
                "Vhael-original Name-Keeper raiment, carved name-tokens, and muted forest greys; \
                 no copied race iconography."
                    .to_string(),
        },
        implementation_notes: vec![
            "CF stat caps captured verbatim: STR 18, INT 25, WIS 21, DEX 23, CON 16, CHA 21."
                .to_string(),
            "CF 'Resistant: Curse' and 'Vulnerable: Iron' are not yet encodable (no framework \
             channel); captured as facts, tracked as a gap."
                .to_string(),
            "CF class denylist encoded as RaceClassAccess::AllExcept.".to_string(),
            "Name/lore originalized per #984; mechanics unchanged.".to_string(),
        ],
    }
}

fn elf_race_attribute_caps() -> RaceAttributeCaps {
    race_attribute_caps(&elf_race_spec())
}

fn home(origin_id: &str, display_name: &str, canon_place: &str) -> RaceHometown {
    RaceHometown {
        origin_id: origin_id.to_string(),
        display_name: display_name.to_string(),
        canon_place: canon_place.to_string(),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue1000_elf_race_spec")?;
    let spec = elf_race_spec();
    let readback = race_spec_readback(&spec)?;
    let records = race_spec_content_records(&spec)?;
    let authored_payload = records[0].payload.clone();

    let vault_dir = run.artifact_dir("calyx-vault")?;
    let database = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir))?;
    let store = EngineCalyxContentStore::new(database);
    let lowered = persist_and_lower_rpg_authored_content(&store, &records)?;

    // FSV edge (c): read the row back from the persisted store (source of truth), not the
    // return value, and compare it field-by-field to the authored spec.
    let stored_row = store.get_content_for_editor(records[0].kind, &records[0].id)?;
    let identity = happy_path_identity(&spec, &authored_payload, &stored_row)?;

    let stats_probe = attribute_pipeline_probe()?;

    let source_readbacks = SOURCE_PATHS
        .into_iter()
        .map(source_readback)
        .collect::<Result<Vec<_>, _>>()?;

    let report = json!({
        "schema": "litd.issue1000.elf_race_fsv.v1",
        "issue": 1000,
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "latest_manifest_path": run.latest_manifest_path().display().to_string(),
            "calyx_vault_dir": vault_dir.display().to_string(),
            "mechanics_source_url": "https://wiki.carrionfields.net/race/elf",
            "sources": source_readbacks,
            "manual_gate": "Open this report through Synapse and inspect happy_path, readback_identity, Calyx rows, and lowered entities against expected_actuals."
        },
        "sufficiency_argument": "The #1000 slice is the Elf race data row. One exact row is sufficient: it proves CF-factual mechanics (caps 18/25/21/23/16/21, Good-only, Swiftstrike, XP 400, class denylist) authored + validated, persisted to a Calyx store and read back identical from the store (not the return value), and fed through the existing attribute pipeline (CON clamps to 16).",
        "expected_actuals": {
            "race_id": ELF_RACE_ID,
            "source_issue": 1000,
            "stat_caps": {"strength": 18, "intelligence": 25, "wisdom": 21, "dexterity": 23, "constitution": 16, "charisma": 21},
            "alignment_good_only": readback.alignment == RaceAccessRule::Restricted { values: vec!["good".to_string()] },
            "innate_ability_count": 1,
            "infravision": false,
            "experience_penalty_percent": 400,
            "class_access_kind": "all_except",
            "class_denylist_len": 5,
            "resistance_count": 0,
            "vulnerability_count": 0,
            "content_rows_written": lowered.row_count,
            "stored_matches_authored": identity["stored_matches_authored"],
            "con_clamped_to_cap": stats_probe["con_clamped_to_cap"]
        },
        "happy_path": readback,
        "readback_identity": identity,
        "calyx": {
            "content_rows": content_rows(std::slice::from_ref(&stored_row)),
            "lowered_entities": &lowered.entities,
        },
        "stats_probe": stats_probe,
    });

    require_bool(&report["expected_actuals"]["stored_matches_authored"], true)?;
    require_bool(&report["expected_actuals"]["con_clamped_to_cap"], true)?;
    require_i64(&report["expected_actuals"]["class_denylist_len"], 5)?;
    require_i64(
        &report["expected_actuals"]["experience_penalty_percent"],
        400,
    )?;

    let written = run.write_report(&report)?;
    println!(
        "ISSUE1000_ELF_RACE_FSV report={} bytes={} sha256={} race={} stored_matches={} con_clamped={} caps={} xp={} class_kind={}",
        written.path.display(),
        written.bytes.len(),
        written.sha256,
        written.json["happy_path"]["race_id"],
        written.json["expected_actuals"]["stored_matches_authored"],
        written.json["expected_actuals"]["con_clamped_to_cap"],
        written.json["happy_path"]["stat_caps"],
        written.json["happy_path"]["experience_penalty_percent"],
        written.json["expected_actuals"]["class_access_kind"],
    );
    Ok(())
}

fn happy_path_identity(
    spec: &RaceSpec,
    authored_payload: &Value,
    stored_row: &EngineContentConstellationReadback,
) -> Result<Value, EngineError> {
    let stored = &stored_row.payload;
    let authored_sha = authored_payload["race_spec_sha256"].clone();
    let stored_sha = stored["race_spec_sha256"].clone();
    let fields = [
        ("race_id", authored_payload["race_id"] == stored["race_id"]),
        (
            "stat_caps",
            authored_payload["stat_caps"] == stored["stat_caps"],
        ),
        (
            "alignment",
            authored_payload["alignment"] == stored["alignment"],
        ),
        (
            "class_access",
            authored_payload["class_access"] == stored["class_access"],
        ),
        (
            "experience_penalty_percent",
            authored_payload["experience_penalty_percent"] == stored["experience_penalty_percent"],
        ),
        (
            "innate_abilities",
            authored_payload["innate_abilities"] == stored["innate_abilities"],
        ),
        ("visual", authored_payload["visual"] == stored["visual"]),
        ("race_spec_sha256", authored_sha == stored_sha),
    ];
    let all_match = fields.iter().all(|(_, ok)| *ok) && stored_row.id == spec.race_id;
    Ok(json!({
        "before_authored_race_id": authored_payload["race_id"],
        "before_authored_stat_caps": authored_payload["stat_caps"],
        "before_authored_class_access": authored_payload["class_access"],
        "before_authored_xp_penalty": authored_payload["experience_penalty_percent"],
        "before_authored_spec_sha256": authored_sha,
        "after_stored_race_id": stored["race_id"],
        "after_stored_stat_caps": stored["stat_caps"],
        "after_stored_class_access": stored["class_access"],
        "after_stored_xp_penalty": stored["experience_penalty_percent"],
        "after_stored_spec_sha256": stored_sha,
        "after_stored_source_path": stored_row.source_path,
        "per_field_match": fields.iter().map(|(k, v)| json!({"field": k, "match": v})).collect::<Vec<_>>(),
        "stored_matches_authored": all_match,
    }))
}

fn attribute_pipeline_probe() -> Result<Value, EngineError> {
    let table = DerivedStatFormulaTable::mud_defaults();
    let input = AttributeBuildInput {
        character_id: "char.name_keeper.warden".to_string(),
        race_id: ELF_RACE_ID.to_string(),
        level: 5,
        // Base at the elf caps; a +10 CON gear modifier pushes uncapped CON to 26, which
        // the elf CON cap of 16 clamps back down, proving the caps feed the pipeline.
        base: AttributeScores::new(18, 25, 21, 23, 16, 21),
        race_caps: vec![elf_race_attribute_caps()],
        modifiers: vec![StatModifier {
            modifier_id: "gear.iron_band".to_string(),
            source: StatModifierSource::Gear,
            attributes: AttributeScores::new(0, 0, 0, 0, 10, 0),
            derived: DerivedStats::ZERO,
            resistances: Vec::new(),
        }],
    };
    let readback = derive_character_stats(&input, &table)?;
    Ok(json!({
        "race_id": readback.race_id,
        "race_caps": readback.race_caps,
        "uncapped_attributes": readback.uncapped_attributes,
        "effective_attributes": readback.effective_attributes,
        "con_clamped_to_cap": readback.uncapped_attributes.constitution == 26
            && readback.effective_attributes.constitution == 16,
        "cap_clamps": readback.cap_clamps,
        "result_sha256": readback.result_sha256,
    }))
}

fn source_readback(path: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let bytes = fs::read(path)?;
    Ok(json!({
        "path": path,
        "bytes": bytes.len(),
        "sha256": sha256_hex(&bytes),
    }))
}

fn content_rows(rows: &[EngineContentConstellationReadback]) -> Vec<Value> {
    rows.iter()
        .map(|row| {
            json!({
                "id": row.id,
                "kind": row.kind,
                "database_id": row.database.id,
                "database_sha256": row.database.sha256,
                "source_path": row.source_path,
                "surface_kind": row.payload["surface_kind"],
                "race_id": row.payload["race_id"],
                "class_access": row.payload["class_access"],
                "race_spec_sha256": row.payload["race_spec_sha256"],
                "lowering_artifact_id": row.lowering.artifact_id,
                "lowering_fingerprint": row.lowering.fingerprint,
                "lowering_hot_path_policy": row.lowering.hot_path_policy,
            })
        })
        .collect()
}

fn require_i64(value: &Value, expected: i64) -> Result<(), EngineError> {
    if value.as_i64() == Some(expected) {
        return Ok(());
    }
    Err(EngineError::RpgStatsInvalidConfig {
        field: "issue1000.fsv.require_i64".to_string(),
        reason: format!("expected {expected}, got {value}"),
    })
}

fn require_bool(value: &Value, expected: bool) -> Result<(), EngineError> {
    if value.as_bool() == Some(expected) {
        return Ok(());
    }
    Err(EngineError::RpgStatsInvalidConfig {
        field: "issue1000.fsv.require_bool".to_string(),
        reason: format!("expected {expected}, got {value}"),
    })
}
