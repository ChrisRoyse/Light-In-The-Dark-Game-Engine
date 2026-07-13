//! Issue #1670 persistence-slice FSV against the committed 149-row ledger and real Aster.
//!
//! This proves only the durable generation/manifest slice, not corpus, MCP-tool, or editor-UI FSV.

use std::{collections::BTreeSet, fs, path::Path};

use litd_editor::{
    world_originalization_ledger::WorldOriginalizationLedger,
    world_originalization_store::{
        WorldOriginalizationActiveReadback, WorldOriginalizationGenerationReadback,
        WorldOriginalizationStore, WorldOriginalizationStoreError,
    },
};
use litd_engine::calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig};
use litd_hash::sha256_hex;
use serde_json::{Value, json};

const COMMITTED_LEDGER: &str =
    include_str!("../../../content/ashen-reach/world_originalization.v1.json");
const EXPECTED_ENTRIES: usize = 149;
const REPORT_PATH: &str = r"C:\code\GameEditor\target\fsv\issue-1670\manual-fsv.json";

type FsvResult<T> = Result<T, Box<dyn std::error::Error>>;

#[path = "issue1670_support/fsv_path.rs"]
mod fsv_path;
use fsv_path::prepare_real_vault;
#[path = "issue1670_support/fsv_wal.rs"]
mod fsv_wal;
use fsv_wal::physical_wal_proof;

fn main() -> FsvResult<()> {
    litd_engine::init_logging();
    let (ledger, inventory) = committed_ledger()?;
    let vault_dir = prepare_real_vault()?;
    let database = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir))
        .map_err(|error| format!("open issue1670 real Aster vault: {error}"))?;
    let forbidden_names = BTreeSet::new();
    let store =
        WorldOriginalizationStore::new(database, inventory.clone(), forbidden_names.clone());

    let happy = happy_path(&store, &ledger)?;
    let empty = empty_ledger_edge(&store, &ledger)?;
    let duplicate = duplicate_slug_edge(&store, &ledger)?;
    let stale = stale_generation_edge(&store, &ledger)?;
    let rename = valid_rename(&store, &ledger)?;
    let invalid_preserved = [&empty, &duplicate, &stale]
        .into_iter()
        .all(case_preserved_source_of_truth);
    let rename_preserved = rename_preserved_identity(&rename);
    if !invalid_preserved || !rename_preserved {
        return Err("derived issue1670 source-of-truth assertions failed".into());
    }
    let expected_final = rename
        .get("after")
        .ok_or("valid rename case lacks its after snapshot")?
        .clone();
    drop(store);
    let reopened = WorldOriginalizationStore::new(
        EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir))
            .map_err(|error| format!("reopen issue1670 real Aster vault: {error}"))?,
        inventory,
        forbidden_names,
    );
    let final_read = read_active_source_of_truth(&reopened)?;
    require_equal(&expected_final, &final_read, "reopened final durable read")?;
    let final_generation = final_read
        .get("generation")
        .and_then(Value::as_u64)
        .ok_or("reopened final read lacks generation")?;
    if final_generation != 2 {
        return Err(format!("reopened final generation is {final_generation}, not 2").into());
    }
    let physical_wal_readback =
        physical_wal_proof(&vault_dir, &rename, &final_read, EXPECTED_ENTRIES)?;

    let report = json!({
        "schema": "litd.editor.issue1670.persistence_slice_fsv.v1",
        "issue": 1670,
        "scope": {
            "kind": "persistence-slice FSV",
            "claims_production_corpus_fsv": false,
            "claims_mcp_tool_fsv": false,
            "claims_editor_ui_fsv": false
        },
        "source_of_truth": {
            "kind": "real Calyx Aster generation row plus active-manifest row",
            "vault_dir": vault_dir,
            "read_operation": "WorldOriginalizationStore::read_active after every action",
            "committed_fixture": "content/ashen-reach/world_originalization.v1.json",
            "committed_fixture_sha256": sha256_hex(COMMITTED_LEDGER.as_bytes()),
            "committed_entry_count": ledger.entries.len()
        },
        "cases": {
            "happy_path": happy,
            "empty_ledger": empty,
            "duplicate_slug": duplicate,
            "stale_expected_generation": stale,
            "valid_rename": rename
        },
        "final_independent_read_active": final_read,
        "physical_wal_readback": physical_wal_readback,
        "assertions": {
            "fixture_has_exactly_149_rows": ledger.entries.len() == EXPECTED_ENTRIES,
            "invalid_actions_preserved_active_manifest": invalid_preserved,
            "rename_preserved_stable_identity": rename_preserved,
            "final_active_generation": final_generation,
            "final_read_matches_rename_after": expected_final == final_read
        }
    });
    write_and_read_report(&report)?;
    Ok(())
}

fn committed_ledger() -> FsvResult<(WorldOriginalizationLedger, BTreeSet<String>)> {
    let ledger = serde_json::from_str::<WorldOriginalizationLedger>(COMMITTED_LEDGER)
        .map_err(|error| format!("decode committed 149-row ledger: {error}"))?;
    if ledger.entries.len() != EXPECTED_ENTRIES {
        return Err(format!(
            "committed ledger row count mismatch: expected {EXPECTED_ENTRIES}, actual {}",
            ledger.entries.len()
        )
        .into());
    }
    let inventory = ledger
        .entries
        .iter()
        .map(|entry| entry.source_node_id.clone())
        .collect::<BTreeSet<_>>();
    if inventory.len() != EXPECTED_ENTRIES {
        return Err("committed ledger source inventory is not one-to-one".into());
    }
    Ok((ledger, inventory))
}

fn happy_path(
    store: &WorldOriginalizationStore,
    ledger: &WorldOriginalizationLedger,
) -> FsvResult<Value> {
    let before = read_active_source_of_truth(store)?;
    require_missing(&before, "happy path before stage")?;
    let staged = store.stage(ledger)?;
    let staged_read = independently_read_staged(store, &staged, ledger)?;
    let after_stage = read_active_source_of_truth(store)?;
    require_missing(&after_stage, "happy path after stage")?;
    let published = store.publish(&staged, None, "issue1670-fsv-gen1", "codex-issue1670-fsv")?;
    let after = read_active_source_of_truth(store)?;
    let expected = active_summary(&published);
    require_equal(
        &expected,
        &after,
        "publish return versus independent read_active",
    )?;
    let case = json!({
        "before": before,
        "action": {"stage": staged, "independent_generation_read": staged_read,
            "publish_expected_active_generation": null},
        "after_stage": after_stage,
        "after": after
    });
    print_case("happy_path", &case)?;
    Ok(case)
}

fn empty_ledger_edge(
    store: &WorldOriginalizationStore,
    ledger: &WorldOriginalizationLedger,
) -> FsvResult<Value> {
    let before = read_active_source_of_truth(store)?;
    let mut invalid = ledger.clone();
    invalid.generation = 2;
    invalid.entries.clear();
    let error = expected_error(
        store.stage(&invalid),
        "at least one originalization entry is required",
    )?;
    let after = read_active_source_of_truth(store)?;
    require_equal(
        &before,
        &after,
        "empty ledger must preserve source of truth",
    )?;
    edge_case("empty_ledger", before, after, error)
}

fn duplicate_slug_edge(
    store: &WorldOriginalizationStore,
    ledger: &WorldOriginalizationLedger,
) -> FsvResult<Value> {
    let before = read_active_source_of_truth(store)?;
    let mut invalid = ledger.clone();
    invalid.generation = 2;
    invalid.entries[1].canonical_slug = invalid.entries[0].canonical_slug.clone();
    let error = expected_error(store.stage(&invalid), "duplicate/colliding value")?;
    let after = read_active_source_of_truth(store)?;
    require_equal(
        &before,
        &after,
        "duplicate slug must preserve source of truth",
    )?;
    edge_case("duplicate_slug", before, after, error)
}

fn stale_generation_edge(
    store: &WorldOriginalizationStore,
    ledger: &WorldOriginalizationLedger,
) -> FsvResult<Value> {
    let before = read_active_source_of_truth(store)?;
    let staged = store.stage(ledger)?;
    let staged_read = independently_read_staged(store, &staged, ledger)?;
    let after_stage = read_active_source_of_truth(store)?;
    require_equal(
        &before,
        &after_stage,
        "idempotent stage must preserve active manifest",
    )?;
    let error = expected_error(
        store.publish(&staged, None, "issue1670-fsv-stale", "codex-issue1670-fsv"),
        "publish conflict",
    )?;
    let after = read_active_source_of_truth(store)?;
    require_equal(
        &before,
        &after,
        "stale publish must preserve source of truth",
    )?;
    let case = json!({
        "before": before,
        "independent_generation_read": staged_read,
        "after_idempotent_stage": after_stage,
        "action_error": error,
        "after": after
    });
    print_case("stale_expected_generation", &case)?;
    Ok(case)
}

fn valid_rename(
    store: &WorldOriginalizationStore,
    ledger: &WorldOriginalizationLedger,
) -> FsvResult<Value> {
    let before = read_active_source_of_truth(store)?;
    let mut renamed = ledger.clone();
    renamed.generation = 2;
    let stable_entry_id = renamed.entries[0].entry_id.clone();
    let stable_source_node_id = renamed.entries[0].source_node_id.clone();
    renamed.entries[0].canonical_slug = "ironroot-refuge".to_string();
    renamed.entries[0].display_name = "Ironroot Refuge".to_string();
    renamed.entries[0].lore =
        "Forge families seal this hill refuge with witnessed oaths.".to_string();
    let staged = store.stage(&renamed)?;
    let staged_read = independently_read_staged(store, &staged, &renamed)?;
    let after_stage = read_active_source_of_truth(store)?;
    require_same_persisted_active(
        &before,
        &after_stage,
        "renamed stage must not activate early",
    )?;
    let published = store.publish(
        &staged,
        Some(1),
        "issue1670-fsv-gen2",
        "codex-issue1670-fsv",
    )?;
    let after = read_active_source_of_truth(store)?;
    require_equal(
        &active_summary(&published),
        &after,
        "renamed publish return versus independent read_active",
    )?;
    let first = published
        .ledger
        .entries
        .first()
        .ok_or("renamed active ledger is empty")?;
    if first.entry_id != stable_entry_id
        || first.source_node_id != stable_source_node_id
        || first.display_name != "Ironroot Refuge"
        || published.manifest.generation != 2
        || before.get("ledger_sha256").and_then(Value::as_str)
            == Some(published.manifest.ledger_sha256.as_str())
    {
        return Err("valid rename did not preserve identity and change generation content".into());
    }
    let case = json!({
        "before": before,
        "action": {"stage": staged, "independent_generation_read": staged_read,
            "publish_expected_active_generation": 1},
        "after_stage": after_stage,
        "after": after,
        "stable_entry_id": stable_entry_id,
        "stable_source_node_id": stable_source_node_id
    });
    print_case("valid_rename", &case)?;
    Ok(case)
}

fn independently_read_staged(
    store: &WorldOriginalizationStore,
    staged: &WorldOriginalizationGenerationReadback,
    expected_ledger: &WorldOriginalizationLedger,
) -> FsvResult<Value> {
    let (readback, ledger) = store
        .read_generation(&staged.generation_id)
        .map_err(|error| format!("independently read staged generation: {error}"))?;
    if &readback != staged || &ledger != expected_ledger {
        return Err("independent staged-generation readback mismatch".into());
    }
    Ok(json!({"readback": readback, "ledger_exact_match": true}))
}

fn edge_case(label: &str, before: Value, after: Value, error: String) -> FsvResult<Value> {
    let case = json!({"before": before, "action_error": error, "after": after});
    print_case(label, &case)?;
    Ok(case)
}

fn expected_error<T>(
    result: Result<T, WorldOriginalizationStoreError>,
    required: &str,
) -> FsvResult<String> {
    let error = result
        .err()
        .ok_or_else(|| format!("expected action to fail with `{required}`, but it succeeded"))?;
    let message = error.to_string();
    if !message.contains(required) {
        return Err(format!("wrong failure: expected `{required}` in `{message}`").into());
    }
    Ok(message)
}

fn read_active_source_of_truth(store: &WorldOriginalizationStore) -> FsvResult<Value> {
    match store.read_active() {
        Ok(active) => Ok(active_summary(&active)),
        Err(WorldOriginalizationStoreError::MissingActiveManifest) => {
            Ok(json!({"status": "missing_active_manifest"}))
        }
        Err(error) => Err(format!("independent read_active failed: {error}").into()),
    }
}

fn active_summary(active: &WorldOriginalizationActiveReadback) -> Value {
    let first = active.ledger.entries.first();
    let last = active.ledger.entries.last();
    json!({
        "status": "active",
        "generation": active.manifest.generation,
        "generation_id": active.manifest.generation_id,
        "entry_count": active.manifest.entry_count,
        "ledger_sha256": active.manifest.ledger_sha256,
        "content_row_sha256": active.manifest.content_row_sha256,
        "manifest_row_sha256": active.manifest.manifest_row_sha256,
        "manifest_seq": active.manifest.seq,
        "generation_seq": active.generation.seq,
        "request_id": active.manifest.request_id,
        "first_entry": first.map(|entry| json!({
            "entry_id": entry.entry_id,
            "source_node_id": entry.source_node_id,
            "canonical_slug": entry.canonical_slug,
            "display_name": entry.display_name
        })),
        "last_entry": last.map(|entry| json!({
            "entry_id": entry.entry_id,
            "source_node_id": entry.source_node_id,
            "canonical_slug": entry.canonical_slug,
            "display_name": entry.display_name
        }))
    })
}

fn case_preserved_source_of_truth(case: &Value) -> bool {
    case.get("before") == case.get("after")
}

fn rename_preserved_identity(case: &Value) -> bool {
    let first = case.get("after").and_then(|after| after.get("first_entry"));
    first.and_then(|entry| entry.get("entry_id")) == case.get("stable_entry_id")
        && first.and_then(|entry| entry.get("source_node_id")) == case.get("stable_source_node_id")
}

fn require_missing(snapshot: &Value, context: &str) -> FsvResult<()> {
    if snapshot.get("status").and_then(Value::as_str) != Some("missing_active_manifest") {
        return Err(format!("{context}: expected missing manifest, found {snapshot}").into());
    }
    Ok(())
}

fn require_equal(expected: &Value, actual: &Value, context: &str) -> FsvResult<()> {
    if expected != actual {
        return Err(format!("{context}: expected {expected}, actual {actual}").into());
    }
    Ok(())
}

fn require_same_persisted_active(expected: &Value, actual: &Value, context: &str) -> FsvResult<()> {
    let mut expected = expected.clone();
    let mut actual = actual.clone();
    for value in [&mut expected, &mut actual] {
        if let Some(object) = value.as_object_mut() {
            object.remove("manifest_seq");
            object.remove("generation_seq");
        }
    }
    require_equal(&expected, &actual, context)
}

fn print_case(label: &str, case: &Value) -> FsvResult<()> {
    let encoded = serde_json::to_string(case)?;
    println!("ISSUE1670_PERSISTENCE_SLICE_FSV case={label} source_of_truth={encoded}");
    Ok(())
}

fn write_and_read_report(report: &Value) -> FsvResult<()> {
    let path = Path::new(REPORT_PATH);
    let parent = path
        .parent()
        .ok_or("manual FSV report path has no parent")?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("create FSV report directory {}: {error}", parent.display()))?;
    let bytes = serde_json::to_vec_pretty(report)?;
    fs::write(path, &bytes)
        .map_err(|error| format!("write manual FSV report {}: {error}", path.display()))?;
    let readback =
        fs::read(path).map_err(|error| format!("read FSV report {}: {error}", path.display()))?;
    if readback != bytes {
        return Err("manual FSV report readback bytes differ from written bytes".into());
    }
    let decoded: Value = serde_json::from_slice(&readback)
        .map_err(|error| format!("decode manual FSV report readback: {error}"))?;
    require_equal(report, &decoded, "manual FSV report value readback")?;
    println!(
        "ISSUE1670_PERSISTENCE_SLICE_FSV report={} bytes={} sha256={}",
        path.display(),
        readback.len(),
        sha256_hex(&readback)
    );
    Ok(())
}
