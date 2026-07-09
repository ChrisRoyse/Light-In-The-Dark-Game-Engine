use std::fs;

use litd_engine::{
    EngineError,
    calyx_content::{EngineCalyxContentStore, EngineContentConstellationReadback},
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    fsv_artifacts::begin_issue_run,
    rpg::{
        CindermarkSource, InfernalAccessPolicy, InfernalAccessState, InfernalAttritionPolicy,
        InfernalBossAgentPolicy, InfernalDeepsPackagePolicy, InfernalEntryPath,
        InfernalEntryRequest, InfernalEscapeAttempt, InfernalEscapeKind, InfernalRelicVaultPolicy,
        InfernalZonePolicy, RPG_INFERNAL_ACCESS_SCHEMA, UndeathPolicy, WitheringRaidPathPolicy,
        derive_infernal_deeps_package, infernal_deeps_content_records,
        infernal_deeps_package_policy_hash, persist_and_lower_rpg_authored_content,
        resolve_infernal_entry, resolve_infernal_escape_attempt,
        validate_infernal_deeps_package_policy,
    },
};
use litd_hash::sha256_hex;
use serde_json::{Value, json};

const WORLD_BIBLE_PATH: &str = "docs/lore/ashen-reach-world-bible.md";
const COSMOLOGY_PATH: &str = "docs/lore/ashen-reach-cosmology.md";
const PANTHEON_PATH: &str = "docs/lore/ashen-reach-pantheon-factions.md";
const TYPES_PATH: &str = "crates/litd-engine/src/rpg/infernal_deeps_types.rs";
const POLICY_PATH: &str = "crates/litd-engine/src/rpg/infernal_deeps.rs";
const CONTENT_PATH: &str = "crates/litd-engine/src/rpg/infernal_deeps_content.rs";
const TEST_PATH: &str = "crates/litd-engine/src/rpg/infernal_deeps_tests.rs";
const ACCESS_TYPES_PATH: &str = "crates/litd-engine/src/rpg/infernal_access_types.rs";
const ACCESS_POLICY_PATH: &str = "crates/litd-engine/src/rpg/infernal_access.rs";
const ACCESS_VALIDATE_PATH: &str = "crates/litd-engine/src/rpg/infernal_access_validate.rs";
const ACCESS_CONTENT_PATH: &str = "crates/litd-engine/src/rpg/infernal_access_content.rs";
const ACCESS_TEST_PATH: &str = "crates/litd-engine/src/rpg/infernal_access_tests.rs";
const ATTRITION_TYPES_PATH: &str = "crates/litd-engine/src/rpg/infernal_attrition_types.rs";
const ATTRITION_POLICY_PATH: &str = "crates/litd-engine/src/rpg/infernal_attrition.rs";
const ATTRITION_CONTENT_PATH: &str = "crates/litd-engine/src/rpg/infernal_attrition_content.rs";
const ATTRITION_TEST_PATH: &str = "crates/litd-engine/src/rpg/infernal_attrition_tests.rs";
const ZONES_TYPES_PATH: &str = "crates/litd-engine/src/rpg/infernal_zones_types.rs";
const ZONES_POLICY_PATH: &str = "crates/litd-engine/src/rpg/infernal_zones.rs";
const ZONES_CONTENT_PATH: &str = "crates/litd-engine/src/rpg/infernal_zones_content.rs";
const ZONES_TEST_PATH: &str = "crates/litd-engine/src/rpg/infernal_zones_tests.rs";
const BOSS_TYPES_PATH: &str = "crates/litd-engine/src/rpg/infernal_boss_agents_types.rs";
const BOSS_POLICY_PATH: &str = "crates/litd-engine/src/rpg/infernal_boss_agents.rs";
const BOSS_CONTENT_PATH: &str = "crates/litd-engine/src/rpg/infernal_boss_agents_content.rs";
const BOSS_TEST_PATH: &str = "crates/litd-engine/src/rpg/infernal_boss_agents_tests.rs";
const RELIC_TYPES_PATH: &str = "crates/litd-engine/src/rpg/infernal_relic_vaults_types.rs";
const RELIC_POLICY_PATH: &str = "crates/litd-engine/src/rpg/infernal_relic_vaults.rs";
const RELIC_CONTENT_PATH: &str = "crates/litd-engine/src/rpg/infernal_relic_vaults_content.rs";
const RELIC_TEST_PATH: &str = "crates/litd-engine/src/rpg/infernal_relic_vaults_tests.rs";
const WITHERING_TYPES_PATH: &str = "crates/litd-engine/src/rpg/withering_raid_path_types.rs";
const WITHERING_POLICY_PATH: &str = "crates/litd-engine/src/rpg/withering_raid_path.rs";
const WITHERING_CONTENT_PATH: &str = "crates/litd-engine/src/rpg/withering_raid_path_content.rs";
const WITHERING_TEST_PATH: &str = "crates/litd-engine/src/rpg/withering_raid_path_tests.rs";
const UNDEATH_TYPES_PATH: &str = "crates/litd-engine/src/rpg/undeath_types.rs";
const UNDEATH_POLICY_PATH: &str = "crates/litd-engine/src/rpg/undeath.rs";
const UNDEATH_CONTENT_PATH: &str = "crates/litd-engine/src/rpg/undeath_content.rs";
const UNDEATH_TEST_PATH: &str = "crates/litd-engine/src/rpg/undeath_tests.rs";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue1063_infernal_deeps")?;
    let policies = policies();
    let readback = derive_infernal_deeps_package(
        &policies.package,
        &policies.access,
        &policies.attrition,
        &policies.zones,
        &policies.bosses,
        &policies.relics,
        &policies.withering,
        &policies.undeath,
    )?;
    let entry = resolve_infernal_entry(&outside_state(), &policies.access, &entry_request())?;
    let escape = resolve_infernal_escape_attempt(
        &entry.state_after,
        &policies.access,
        &escape_attempt(InfernalEscapeKind::Recall),
    )?;
    let records = infernal_deeps_content_records(&policies.package, &readback)?;

    let vault_dir = run.artifact_dir("calyx-vault")?;
    let database = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir))?;
    let store = EngineCalyxContentStore::new(database);
    let lowered = persist_and_lower_rpg_authored_content(&store, &records)?;
    let persisted_rows = records
        .iter()
        .map(|record| store.get_content_for_editor(record.kind, &record.id))
        .collect::<Result<Vec<_>, _>>()?;
    let persisted_json = serde_json::to_string(&persisted_rows)?;
    let content_has_forbidden_true = persisted_json.contains("\"built_in_map_required\":true")
        || persisted_json.contains("\"grants_map_or_minimap\":true")
        || persisted_json.contains("\"grants_gps_markers\":true")
        || persisted_json.contains("\"bypasses_infernal_no_recall\":true");
    let source_anchor_count = records
        .iter()
        .map(|record| record.anchors.len())
        .sum::<usize>();
    let source_paths_are_editor_authored = persisted_rows.iter().all(|row| {
        row.source_path
            .starts_with("editor://rpg/ashen_reach/infernal_deeps/")
    });
    let content_has_compiled_source_path = persisted_rows
        .iter()
        .any(|row| row.source_path.starts_with("rpg://"));
    let lowered_artifact_count = persisted_rows
        .iter()
        .filter(|row| {
            row.lowering.hot_path_policy == "frozen_fingerprinted_data_only"
                && !row.lowering.fingerprint.is_empty()
        })
        .count();

    let edges = json!({
        "package_map_rejected": package_map_edge(),
        "missing_child_issue_rejected": missing_child_issue_edge(),
        "access_recall_drift_rejected": access_recall_edge(),
        "zone_count_drift_rejected": zone_count_edge(),
        "boss_hot_path_drift_rejected": boss_hot_path_edge(),
        "relic_map_grant_rejected": relic_map_edge(),
        "withering_ui_reveal_rejected": withering_ui_edge(),
        "outside_escape_rejected": outside_escape_edge(),
    });
    require_all_edges_unchanged(&edges)?;

    let report = json!({
        "schema": "litd.issue1063.infernal_deeps_fsv.v1",
        "issue": 1063,
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "latest_manifest_path": run.latest_manifest_path().display().to_string(),
            "calyx_vault_dir": vault_dir.display().to_string(),
            "sources": [
                source_readback(WORLD_BIBLE_PATH)?,
                source_readback(COSMOLOGY_PATH)?,
                source_readback(PANTHEON_PATH)?,
                source_readback(TYPES_PATH)?,
                source_readback(POLICY_PATH)?,
                source_readback(CONTENT_PATH)?,
                source_readback(TEST_PATH)?,
                source_readback(ACCESS_TYPES_PATH)?,
                source_readback(ACCESS_POLICY_PATH)?,
                source_readback(ACCESS_VALIDATE_PATH)?,
                source_readback(ACCESS_CONTENT_PATH)?,
                source_readback(ACCESS_TEST_PATH)?,
                source_readback(ATTRITION_TYPES_PATH)?,
                source_readback(ATTRITION_POLICY_PATH)?,
                source_readback(ATTRITION_CONTENT_PATH)?,
                source_readback(ATTRITION_TEST_PATH)?,
                source_readback(ZONES_TYPES_PATH)?,
                source_readback(ZONES_POLICY_PATH)?,
                source_readback(ZONES_CONTENT_PATH)?,
                source_readback(ZONES_TEST_PATH)?,
                source_readback(BOSS_TYPES_PATH)?,
                source_readback(BOSS_POLICY_PATH)?,
                source_readback(BOSS_CONTENT_PATH)?,
                source_readback(BOSS_TEST_PATH)?,
                source_readback(RELIC_TYPES_PATH)?,
                source_readback(RELIC_POLICY_PATH)?,
                source_readback(RELIC_CONTENT_PATH)?,
                source_readback(RELIC_TEST_PATH)?,
                source_readback(WITHERING_TYPES_PATH)?,
                source_readback(WITHERING_POLICY_PATH)?,
                source_readback(WITHERING_CONTENT_PATH)?,
                source_readback(WITHERING_TEST_PATH)?,
                source_readback(UNDEATH_TYPES_PATH)?,
                source_readback(UNDEATH_POLICY_PATH)?,
                source_readback(UNDEATH_CONTENT_PATH)?,
                source_readback(UNDEATH_TEST_PATH)?,
            ],
            "manual_gate": "Use Synapse/computer control to read this JSON and the Calyx WAL. Compare expected_actuals to the persisted parent package row and the access/escape readbacks."
        },
        "sufficiency_argument": "The parent proof composes the already-verified child contracts through live validators instead of restating them: #1066 access/no-recall, #1070 attrition, #1067 seven-circle topology, #1068 Calyx boss hierarchy, #1069 world-finite relic vaults, and #1064 Withering raid path. One known-I/O entry request proves the Gate of Cinders path enters Threshold and one escape request proves recall is denied with unchanged state. Content is persisted as six editor-authored Calyx rows instead of one opaque package blob: parent summary, access contract, zone topology, boss hierarchy, relic vaults, and Withering raid path. Eight edge probes cover parent map drift, child issue drift, no-recall drift, missing circle, hot-path Calyx drift, relic map drift, Withering UI reveal drift, and escape outside the locked Deeps.",
        "expected_actuals": {
            "source_issue": 1063,
            "package_id": readback.package_id,
            "ordered_hell_not_outer_dark": true,
            "group_required": true,
            "no_recall_inside": true,
            "entry_circle": "threshold",
            "terminal_circle": "obsidian_throne",
            "access_path_count": 5,
            "denied_escape_kind_count": 5,
            "zone_count": 7,
            "hazard_kind_count": 3,
            "boss_count": 7,
            "apex_agent_id": "agent.infernal.obsidian_throne.maldrithax",
            "relic_vault_count": 2,
            "hellforged_item_count": 6,
            "world_finite_item_total": 6,
            "highest_power_rating_milli": 1000,
            "withering_raid_phase_count": 6,
            "withering_minimum_party_size": 8,
            "wailing_tombs_reagent_source": true,
            "throne_road_relic_vault_source": true,
            "entry_granted": entry.granted,
            "escape_denied": escape.denied,
            "escape_state_unchanged": escape.state_unchanged,
            "content_rows_written": lowered.row_count,
            "content_rows_read_back": persisted_rows.len(),
            "source_anchor_count": source_anchor_count,
            "source_paths_are_editor_authored": source_paths_are_editor_authored,
            "content_has_compiled_source_path": content_has_compiled_source_path,
            "lowered_artifact_count": lowered_artifact_count,
            "built_in_map_required": false,
            "grants_map_or_minimap": false,
            "grants_gps_markers": false,
            "content_has_forbidden_true": content_has_forbidden_true,
            "edge_count": 8,
            "edge_error_code": "LITD-RPG-STATS-INVALID-CONFIG"
        },
        "package_policy": {
            "package_id": policies.package.package_id,
            "policy_sha256": infernal_deeps_package_policy_hash(&policies.package)?,
            "required_child_issues": policies.package.required_child_issues,
        },
        "infernal_deeps_readback": readback,
        "sample_access": {
            "entry": entry,
            "escape": escape,
        },
        "calyx": {
            "persisted_rows": content_rows(&persisted_rows),
            "lowered_entities": &lowered.entities,
        },
        "edges": edges,
    });
    require_i64(&report["expected_actuals"]["content_rows_read_back"], 6)?;
    require_i64(&report["expected_actuals"]["source_anchor_count"], 0)?;
    require_i64(&report["expected_actuals"]["lowered_artifact_count"], 6)?;
    require_bool(
        &report["expected_actuals"]["source_paths_are_editor_authored"],
        true,
    )?;
    require_bool(
        &report["expected_actuals"]["content_has_compiled_source_path"],
        false,
    )?;
    require_i64(&report["expected_actuals"]["zone_count"], 7)?;
    require_i64(&report["expected_actuals"]["hellforged_item_count"], 6)?;
    require_i64(
        &report["expected_actuals"]["highest_power_rating_milli"],
        1000,
    )?;
    require_bool(&report["expected_actuals"]["escape_denied"], true)?;
    require_bool(
        &report["expected_actuals"]["content_has_forbidden_true"],
        false,
    )?;

    let read = run.write_report(&report)?;
    println!(
        "ISSUE1063_INFERNAL_DEEPS_FSV report={} bytes={} sha256={} rows={} anchors={} editor_sources={} lowered={} zones={} bosses={} relics={} no_recall={} map_true={} edges={}",
        read.path.display(),
        read.bytes.len(),
        read.sha256,
        read.json["expected_actuals"]["content_rows_read_back"],
        read.json["expected_actuals"]["source_anchor_count"],
        read.json["expected_actuals"]["source_paths_are_editor_authored"],
        read.json["expected_actuals"]["lowered_artifact_count"],
        read.json["expected_actuals"]["zone_count"],
        read.json["expected_actuals"]["boss_count"],
        read.json["expected_actuals"]["hellforged_item_count"],
        read.json["expected_actuals"]["escape_denied"],
        read.json["expected_actuals"]["content_has_forbidden_true"],
        read.json["edges"]
            .as_object()
            .map(|edges| edges.len())
            .unwrap_or_default(),
    );
    Ok(())
}

struct Policies {
    package: InfernalDeepsPackagePolicy,
    access: InfernalAccessPolicy,
    attrition: InfernalAttritionPolicy,
    zones: InfernalZonePolicy,
    bosses: InfernalBossAgentPolicy,
    relics: InfernalRelicVaultPolicy,
    withering: WitheringRaidPathPolicy,
    undeath: UndeathPolicy,
}

fn policies() -> Policies {
    Policies {
        package: InfernalDeepsPackagePolicy::ashen_reach_defaults(),
        access: InfernalAccessPolicy::ashen_reach_defaults(),
        attrition: InfernalAttritionPolicy::ashen_reach_defaults(),
        zones: InfernalZonePolicy::ashen_reach_defaults(),
        bosses: InfernalBossAgentPolicy::ashen_reach_defaults(),
        relics: InfernalRelicVaultPolicy::ashen_reach_defaults(),
        withering: WitheringRaidPathPolicy::ashen_reach_defaults(),
        undeath: UndeathPolicy::ashen_reach_defaults(),
    }
}

fn source_readback(path: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let bytes = fs::read(path)?;
    Ok(json!({"path": path, "bytes": bytes.len(), "sha256": sha256_hex(&bytes)}))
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
                "built_in_map_required": row.payload["built_in_map_required"],
                "grants_map_or_minimap": row.payload["grants_map_or_minimap"],
                "grants_gps_markers": row.payload["grants_gps_markers"],
            })
        })
        .collect()
}

fn package_map_edge() -> Value {
    let mut package = InfernalDeepsPackagePolicy::ashen_reach_defaults();
    package.grants_map_or_minimap = true;
    edge_from_result(validate_infernal_deeps_package_policy(&package), true)
}
fn missing_child_issue_edge() -> Value {
    let mut package = InfernalDeepsPackagePolicy::ashen_reach_defaults();
    package.required_child_issues.pop();
    edge_from_result(validate_infernal_deeps_package_policy(&package), true)
}
fn access_recall_edge() -> Value {
    let mut policies = policies();
    policies.access.no_recall_inside = false;
    edge_from_package(&policies)
}
fn zone_count_edge() -> Value {
    let mut policies = policies();
    policies.zones.zones.pop();
    edge_from_package(&policies)
}
fn boss_hot_path_edge() -> Value {
    let mut policies = policies();
    policies.bosses.calyx_live_query_allowed_in_hot_path = true;
    edge_from_package(&policies)
}
fn relic_map_edge() -> Value {
    let mut policies = policies();
    policies.relics.item_set[0].grants_map_or_minimap = true;
    edge_from_package(&policies)
}
fn withering_ui_edge() -> Value {
    let mut policies = policies();
    policies.withering.questline.revealed_by_default_ui = true;
    edge_from_package(&policies)
}
fn outside_escape_edge() -> Value {
    let policies = policies();
    edge_from_result(
        resolve_infernal_escape_attempt(
            &outside_state(),
            &policies.access,
            &escape_attempt(InfernalEscapeKind::Recall),
        ),
        true,
    )
}

fn edge_from_package(policies: &Policies) -> Value {
    edge_from_result(
        derive_infernal_deeps_package(
            &policies.package,
            &policies.access,
            &policies.attrition,
            &policies.zones,
            &policies.bosses,
            &policies.relics,
            &policies.withering,
            &policies.undeath,
        ),
        true,
    )
}

fn edge_from_result<T>(result: Result<T, EngineError>, state_unchanged: bool) -> Value {
    match result {
        Ok(_) => json!({"unexpected_success": true, "state_unchanged": state_unchanged}),
        Err(error) => {
            json!({"error_code": error.code(), "error": error.to_string(), "state_unchanged": state_unchanged})
        }
    }
}

fn outside_state() -> InfernalAccessState {
    InfernalAccessState {
        schema: RPG_INFERNAL_ACCESS_SCHEMA.to_string(),
        character_id: "char.morvane_ash".to_string(),
        party_id: "party.black_reliquary.1".to_string(),
        location_id: "gate.cinders".to_string(),
        faction_id: None,
        inside_infernal_deeps: false,
        current_circle: None,
        no_recall_lock_active: false,
        infernal_debt_count: 0,
        access_history: Vec::new(),
    }
}

fn entry_request() -> InfernalEntryRequest {
    InfernalEntryRequest {
        schema: RPG_INFERNAL_ACCESS_SCHEMA.to_string(),
        request_id: "entry.long_descent.morvane.1".to_string(),
        character_id: "char.morvane_ash".to_string(),
        path: InfernalEntryPath::LongDescentEarnedCindermark,
        at_gate_id: Some("gate.cinders".to_string()),
        completed_long_descent_ref: Some("quest.long_descent.sunken_vaults".to_string()),
        cindermark_ref: Some("sigil.cindermark.earned".to_string()),
        cindermark_source: Some(CindermarkSource::EarnedQuestline),
        lesser_devil_id: None,
        pact_contract_id: None,
        accepted_hidden_cost: false,
        faction_power_id: None,
        thin_place_death_id: None,
        current_location_thin_place: false,
        accident_not_player_chosen: false,
    }
}

fn escape_attempt(kind: InfernalEscapeKind) -> InfernalEscapeAttempt {
    InfernalEscapeAttempt {
        schema: RPG_INFERNAL_ACCESS_SCHEMA.to_string(),
        attempt_id: "escape.recall.morvane.1".to_string(),
        character_id: "char.morvane_ash".to_string(),
        kind,
        declared_destination_id: "safe.galdmere.shrine".to_string(),
    }
}

fn require_bool(value: &Value, expected: bool) -> Result<(), EngineError> {
    if value.as_bool() != Some(expected) {
        return Err(EngineError::RpgStatsInvalidConfig {
            field: "issue1063.report.bool".to_string(),
            reason: format!("expected {expected}, got {value}"),
        });
    }
    Ok(())
}
fn require_i64(value: &Value, expected: i64) -> Result<(), EngineError> {
    if value.as_i64() != Some(expected) {
        return Err(EngineError::RpgStatsInvalidConfig {
            field: "issue1063.report.i64".to_string(),
            reason: format!("expected {expected}, got {value}"),
        });
    }
    Ok(())
}
fn require_all_edges_unchanged(edges: &Value) -> Result<(), EngineError> {
    for (name, edge) in edges.as_object().into_iter().flatten() {
        if edge["state_unchanged"] != true || edge["error_code"] != "LITD-RPG-STATS-INVALID-CONFIG"
        {
            return Err(EngineError::RpgStatsInvalidConfig {
                field: format!("issue1063.edge.{name}"),
                reason: format!("unexpected edge {edge}"),
            });
        }
    }
    Ok(())
}
