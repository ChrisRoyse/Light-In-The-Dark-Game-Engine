use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_anneal::{
    ANNEAL_LENS_PROPOSAL_KEY_PREFIX, AutonomousProposeLensRequest,
    CALYX_ANNEAL_LENS_PROPOSAL_NO_DEFICIT, CALYX_ASSAY_INVALID_METRIC, ChangeId, RegistryHotAdder,
    decode_autonomous_lens_proposal, materialize_autonomous_lens_proposal,
    read_autonomous_lens_proposal_at,
};
use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{FixedClock, Modality, VaultId};
use calyx_ledger::decode as decode_ledger;
use calyx_registry::Registry;
use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "support/propose_lens.rs"]
mod proposal_support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_410;
const TEST_TS: u64 = 1_410_000;

#[test]
fn issue1410_autonomous_propose_lens_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let gate_rejected = gate_rejected_path(&root.join("gate-rejected"));
    let no_deficit = no_deficit_preserves_state(&root.join("no-deficit"));
    let invalid_metric = invalid_metric_preserves_state(&root.join("invalid-metric"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Aster Base CF stores the known structured corpus; Aster AnnealOperators CF stores the tagged autonomous lens proposal; Aster Ledger CF stores Anneal provenance payloads",
        "synapse_manual_verification": "No Synapse/computer-control tools are exposed in this session; Calyx-only state was verified by direct durable Aster Base, AnnealOperators, and Ledger CF byte readback",
        "happy": happy,
        "edges": {
            "gate_rejected": gate_rejected,
            "no_deficit_preserves_state": no_deficit,
            "invalid_metric_preserves_state": invalid_metric,
        },
    });
    assert_eq!(readback["happy"]["before"]["proposal_rows"], json!([]));
    assert_eq!(
        readback["happy"]["after"]["proposal_rows"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        readback["happy"]["run"]["record"]["outcome"]["admitted"],
        true
    );
    assert_eq!(
        readback["happy"]["run"]["record"]["outcome"]["terminal_state"]["state"],
        "admitted"
    );
    assert_eq!(
        readback["happy"]["loaded_row"],
        readback["happy"]["run"]["record"]
    );
    assert_eq!(
        readback["happy"]["after"]["proposal_rows"][0]["decoded"],
        readback["happy"]["run"]["record"]
    );
    assert_eq!(
        readback["happy"]["run"]["record"]["deficit"]["total_bits_deficit"],
        0.8
    );
    assert_eq!(
        readback["happy"]["run"]["record"]["outcome"]["sufficiency_before"],
        0.2
    );
    assert_eq!(
        readback["happy"]["run"]["record"]["outcome"]["sufficiency_after"],
        0.8
    );
    assert!(has_autonomous_ledger(
        &readback["happy"]["after"]["ledger_rows"]
    ));
    assert_eq!(
        readback["edges"]["gate_rejected"]["run"]["record"]["outcome"]["terminal_state"]["state"],
        "gate_rejected"
    );
    assert_eq!(
        readback["edges"]["gate_rejected"]["run"]["record"]["outcome"]["admitted"],
        false
    );
    assert!(has_autonomous_ledger(
        &readback["edges"]["gate_rejected"]["after"]["ledger_rows"]
    ));
    assert_edge_preserved(
        &readback["edges"]["no_deficit_preserves_state"],
        CALYX_ANNEAL_LENS_PROPOSAL_NO_DEFICIT,
    );
    assert_edge_preserved(
        &readback["edges"]["invalid_metric_preserves_state"],
        CALYX_ASSAY_INVALID_METRIC,
    );

    let readback_path = root.join("issue1410-autonomous-propose-lens-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();
    write_blake3_manifest(&root, std::slice::from_ref(&readback_path));
    println!("ISSUE1410_FSV_ROOT={}", root.display());
    println!("ISSUE1410_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "terminal": readback["happy"]["run"]["record"]["outcome"]["terminal_state"].clone(),
                "deficit": readback["happy"]["run"]["record"]["deficit"]["total_bits_deficit"].clone(),
                "proposal_rows": readback["happy"]["after"]["proposal_rows"].as_array().unwrap().len(),
            },
            "edges": {
                "gate_rejected": readback["edges"]["gate_rejected"]["run"]["record"]["outcome"]["terminal_state"].clone(),
                "no_deficit": readback["edges"]["no_deficit_preserves_state"]["error_code"].clone(),
                "invalid_metric": readback["edges"]["invalid_metric_preserves_state"]["error_code"].clone(),
            }
        }))
        .unwrap()
    );
}

fn happy_path(root: &Path) -> Value {
    let (vault, corpus) = fixture(root);
    let before = snapshot(&vault);
    let clock = FixedClock::new(TEST_TS);
    let mut controller = proposal_support::controller();
    let mut substrate = proposal_support::TestSubstrate::promote(ChangeId(1_410_001));
    let assay = proposal_support::FixtureAssay::new([0.20, 0.20, 0.80], 1.0)
        .with_expected_modalities(vec![Modality::Structured]);
    let profiler = proposal_support::StaticProfiler::new(0.12);
    let nmi = proposal_support::StaticNmi::new(0.10);
    let mut registry = Registry::new();
    let mut hot_add = RegistryHotAdder::with_artifact_dir(&mut registry, root.join("lenses"));
    let run = materialize_autonomous_lens_proposal(
        &vault,
        AutonomousProposeLensRequest {
            anchor: &proposal_support::anchor(),
            controller: &mut controller,
            substrate: &mut substrate,
            assay: &assay,
            hot_add: &mut hot_add,
            profiler: &profiler,
            nmi: &nmi,
            corpus: &corpus,
            resource_budget: None,
        },
        &clock,
    )
    .expect("autonomous happy proposal");
    let loaded = read_autonomous_lens_proposal_at(&vault, run.write_seq, &run.key)
        .unwrap()
        .expect("autonomous proposal row");
    assert_eq!(loaded, run.record);
    json!({
        "before": before,
        "run": run,
        "loaded_row": loaded,
        "after": snapshot(&vault),
    })
}

fn gate_rejected_path(root: &Path) -> Value {
    let (vault, corpus) = fixture(root);
    let before = snapshot(&vault);
    let clock = FixedClock::new(TEST_TS + 10);
    let mut controller = proposal_support::controller();
    let mut substrate = proposal_support::TestSubstrate::promote(ChangeId(1_410_002));
    let assay = proposal_support::FixtureAssay::new([0.20, 0.20], 1.0);
    let profiler = proposal_support::StaticProfiler::new(0.02);
    let nmi = proposal_support::StaticNmi::new(0.10);
    let mut registry = Registry::new();
    let mut hot_add = RegistryHotAdder::with_artifact_dir(&mut registry, root.join("lenses"));
    let run = materialize_autonomous_lens_proposal(
        &vault,
        AutonomousProposeLensRequest {
            anchor: &proposal_support::anchor(),
            controller: &mut controller,
            substrate: &mut substrate,
            assay: &assay,
            hot_add: &mut hot_add,
            profiler: &profiler,
            nmi: &nmi,
            corpus: &corpus,
            resource_budget: None,
        },
        &clock,
    )
    .expect("gate rejected proposal persists");
    json!({
        "before": before,
        "run": run,
        "after": snapshot(&vault),
    })
}

fn no_deficit_preserves_state(root: &Path) -> Value {
    let (vault, corpus) = fixture(root);
    let before = snapshot(&vault);
    let clock = FixedClock::new(TEST_TS + 20);
    let mut controller = proposal_support::controller();
    let mut substrate = proposal_support::TestSubstrate::promote(ChangeId(1_410_003));
    let assay = proposal_support::FixtureAssay::new([0.80], 1.0);
    let profiler = proposal_support::StaticProfiler::new(0.12);
    let nmi = proposal_support::StaticNmi::new(0.10);
    let mut registry = Registry::new();
    let mut hot_add = RegistryHotAdder::with_artifact_dir(&mut registry, root.join("lenses"));
    let error = materialize_autonomous_lens_proposal(
        &vault,
        AutonomousProposeLensRequest {
            anchor: &proposal_support::anchor(),
            controller: &mut controller,
            substrate: &mut substrate,
            assay: &assay,
            hot_add: &mut hot_add,
            profiler: &profiler,
            nmi: &nmi,
            corpus: &corpus,
            resource_budget: None,
        },
        &clock,
    )
    .unwrap_err();
    edge_json(before, snapshot(&vault), error)
}

fn invalid_metric_preserves_state(root: &Path) -> Value {
    let (vault, corpus) = fixture(root);
    let before = snapshot(&vault);
    let clock = FixedClock::new(TEST_TS + 30);
    let mut controller = proposal_support::controller();
    let mut substrate = proposal_support::TestSubstrate::promote(ChangeId(1_410_004));
    let assay = proposal_support::FixtureAssay::new([-0.10], 1.0);
    let profiler = proposal_support::StaticProfiler::new(0.12);
    let nmi = proposal_support::StaticNmi::new(0.10);
    let mut registry = Registry::new();
    let mut hot_add = RegistryHotAdder::with_artifact_dir(&mut registry, root.join("lenses"));
    let error = materialize_autonomous_lens_proposal(
        &vault,
        AutonomousProposeLensRequest {
            anchor: &proposal_support::anchor(),
            controller: &mut controller,
            substrate: &mut substrate,
            assay: &assay,
            hot_add: &mut hot_add,
            profiler: &profiler,
            nmi: &nmi,
            corpus: &corpus,
            resource_budget: None,
        },
        &clock,
    )
    .unwrap_err();
    edge_json(before, snapshot(&vault), error)
}

fn fixture(root: &Path) -> (AsterVault, Vec<calyx_core::Constellation>) {
    reset_path(root);
    fs::create_dir_all(root).unwrap();
    let vault_dir = root.join("vault");
    let vault = AsterVault::new_durable(
        &vault_dir,
        vault_id(),
        b"issue1410-autonomous-propose-lens".to_vec(),
        VaultOptions::default(),
    )
    .unwrap();
    let corpus = proposal_support::corpus();
    for cx in &corpus {
        vault
            .write_cf(
                ColumnFamily::Base,
                base_key(cx.cx_id),
                encode::encode_constellation_base(cx).unwrap(),
            )
            .unwrap();
    }
    vault.flush().unwrap();
    (vault, corpus)
}

fn snapshot(vault: &AsterVault) -> Value {
    let snapshot = vault.latest_seq();
    json!({
        "latest_seq": snapshot,
        "base_rows": vault.scan_cf_at(snapshot, ColumnFamily::Base).unwrap().len(),
        "proposal_rows": proposal_rows(vault),
        "ledger_rows": ledger_rows(vault),
        "source_rows": raw_rows(vault, ColumnFamily::Base),
    })
}

fn proposal_rows(vault: &AsterVault) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::AnnealOperators)
        .unwrap()
        .into_iter()
        .filter(|(key, _)| key.starts_with(ANNEAL_LENS_PROPOSAL_KEY_PREFIX))
        .map(|(key, value)| {
            json!({
                "key_hex": hex(&key),
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_len": value.len(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "decoded": decode_autonomous_lens_proposal(&value).unwrap(),
            })
        })
        .collect()
}

fn ledger_rows(vault: &AsterVault) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Ledger)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            let entry = decode_ledger(&value).unwrap();
            json!({
                "key_hex": hex(&key),
                "kind": entry.kind.as_str(),
                "value_len": value.len(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "entry_hash_hex": hex(&entry.entry_hash),
                "hash_verified": entry.verify(),
                "payload": serde_json::from_slice::<Value>(&entry.payload).unwrap(),
            })
        })
        .collect()
}

fn raw_rows(vault: &AsterVault, cf: ColumnFamily) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), cf)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            json!({
                "key_hex": hex(&key),
                "value_len": value.len(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
            })
        })
        .collect()
}

fn edge_json(before: Value, after: Value, error: calyx_core::CalyxError) -> Value {
    json!({
        "before": before,
        "after": after,
        "error_code": error.code,
        "error_message": error.message,
        "error_remediation": error.remediation,
    })
}

fn assert_edge_preserved(edge: &Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

fn has_autonomous_ledger(rows: &Value) -> bool {
    rows.as_array().unwrap().iter().any(|row| {
        row["payload"]["details"]["mode"]
            .as_str()
            .is_some_and(|mode| mode == "autonomous_propose_lens")
    })
}

fn write_blake3_manifest(root: &Path, paths: &[PathBuf]) {
    let mut manifest = String::new();
    for path in paths {
        let bytes = fs::read(path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy();
        manifest.push_str(&format!("{}  {name}\n", blake3::hash(&bytes).to_hex()));
    }
    fs::write(root.join("BLAKE3SUMS.txt"), manifest).unwrap();
}

fn fsv_root() -> PathBuf {
    let base = std::env::var_os("CALYX_FSV_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target").join("fsv"));
    base.join("issue1410_autonomous_propose_lens").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn reset_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1410_autonomous_propose_lens")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1410 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1410 path {}: {error}", path.display()),
    }
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
