use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_oracle::{
    materialize_completion_autofill_with_assay_and_region, read_completion_autofill_at,
};
use serde_json::{Value, json};

mod issue1408_completion_autofill_support;
use issue1408_completion_autofill_support as support;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);
const ISSUE: u64 = 1_408;

#[test]
fn issue1408_completion_autofill_fsv() {
    let root = fsv_root();
    fs::create_dir_all(&root).unwrap();

    let happy = happy_path(&root.join("happy"));
    let insufficient = insufficient_preserves_state(&root.join("insufficient"));
    let zero_region = zero_region_preserves_state(&root.join("zero-region"));
    let overlap = overlap_preserves_state(&root.join("overlap"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "Completion autofill source constellation is read back from Aster Base CF; completed artifact is persisted in Aster Graph CF with Ledger provenance",
        "synapse_manual_verification": "No Synapse/computer-control tools are exposed in this session; Calyx-only state was verified by direct durable Aster Base, Graph, and Ledger CF byte readback",
        "happy": happy,
        "edges": {
            "insufficient_preserves_state": insufficient,
            "zero_region_preserves_state": zero_region,
            "overlap_preserves_state": overlap,
        },
    });
    let readback_path = root.join("issue1408-completion-autofill-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).unwrap(),
    )
    .unwrap();
    write_blake3_manifest(&root, std::slice::from_ref(&readback_path));

    println!("ISSUE1408_FSV_ROOT={}", root.display());
    println!("ISSUE1408_READBACK={}", readback_path.display());
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "issue": ISSUE,
            "readback": readback_path.display().to_string(),
            "happy": {
                "before": readback["happy"]["before"].clone(),
                "after": readback["happy"]["after"].clone(),
                "counts": {
                    "measured": readback["happy"]["run"]["row"]["measured_count"].clone(),
                    "inferred": readback["happy"]["run"]["row"]["inferred_count"].clone(),
                    "provisional": readback["happy"]["run"]["row"]["provisional_count"].clone(),
                },
            },
            "edges": {
                "insufficient": readback["edges"]["insufficient_preserves_state"]["error_code"].clone(),
                "zero_region": readback["edges"]["zero_region_preserves_state"]["error_code"].clone(),
                "overlap": readback["edges"]["overlap_preserves_state"]["error_code"].clone(),
            },
        }))
        .unwrap()
    );

    assert_eq!(readback["happy"]["before"]["autofill_rows"], 0);
    assert_eq!(readback["happy"]["before"]["ledger_rows"], 0);
    assert_eq!(readback["happy"]["after"]["autofill_rows"], 1);
    assert_eq!(readback["happy"]["after"]["ledger_rows"], 2);
    assert_eq!(
        readback["happy"]["loaded_row"],
        readback["happy"]["run"]["row"]
    );
    assert_eq!(
        readback["happy"]["autofill_rows"][0]["decoded"],
        readback["happy"]["run"]["row"]
    );
    assert_eq!(
        readback["happy"]["loaded_row"]["lowered_artifact"],
        readback["happy"]["run"]["row"]["lowered_artifact"]
    );
    assert_eq!(readback["happy"]["run"]["row"]["measured_count"], 1);
    assert_eq!(readback["happy"]["run"]["row"]["inferred_count"], 2);
    assert_eq!(readback["happy"]["run"]["row"]["provisional_count"], 0);
    assert_slot_tag(
        &readback["happy"]["run"]["row"],
        &support::lens_string(1),
        "measured",
    );
    assert_slot_tag(
        &readback["happy"]["run"]["row"],
        &support::lens_string(2),
        "inferred",
    );
    assert_slot_tag(
        &readback["happy"]["run"]["row"],
        &support::lens_string(3),
        "inferred",
    );
    assert!(
        readback["happy"]["ledger_rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["hash_verified"] == true)
    );
    assert!(
        readback["happy"]["ledger_rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["payload"]["tag"] == "oracle_completion_v1")
    );
    assert!(
        readback["happy"]["ledger_rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["payload"]["mode"] == "completion_autofill")
    );

    support::assert_edge_preserved(
        &readback["edges"]["insufficient_preserves_state"],
        "CALYX_ORACLE_INSUFFICIENT",
    );
    support::assert_edge_preserved(
        &readback["edges"]["zero_region_preserves_state"],
        "CALYX_ORACLE_ENERGY_EMPTY_REGION",
    );
    support::assert_edge_preserved(
        &readback["edges"]["overlap_preserves_state"],
        "CALYX_ORACLE_SLOT_CONFLICT",
    );
}

fn happy_path(root: &Path) -> Value {
    let fixture = support::Fixture::happy(root);
    let before = support::aggregate_state(&fixture.vault);
    let run = materialize_completion_autofill_with_assay_and_region(
        &fixture.vault,
        &support::FakeAssay::sufficient(),
        &fixture.cx,
        &fixture.panel,
        support::domain(),
        support::set(&[1]),
        support::set(&[2, 3]),
        &support::MapRegion::for_panel(&fixture.panel),
        support::self_consistency(0.82),
        &support::FixedAnneal,
        &fixture.clock,
    )
    .expect("completion autofill run");
    let after = support::aggregate_state(&fixture.vault);
    let loaded = read_completion_autofill_at(&fixture.vault, run.write_seq, &run.key)
        .unwrap()
        .expect("completion autofill row");
    assert_eq!(loaded, run.row);
    json!({
        "before": before,
        "after": after,
        "run": run,
        "loaded_row": loaded,
        "autofill_rows": support::raw_autofill_rows(&fixture.vault),
        "ledger_rows": support::raw_ledger_rows(&fixture.vault),
        "source_rows": support::source_rows(&fixture.vault),
    })
}

fn insufficient_preserves_state(root: &Path) -> Value {
    let fixture = support::Fixture::happy(root);
    let before = support::aggregate_state(&fixture.vault);
    let error = materialize_completion_autofill_with_assay_and_region(
        &fixture.vault,
        &support::FakeAssay::insufficient(),
        &fixture.cx,
        &fixture.panel,
        support::domain(),
        support::set(&[1]),
        support::set(&[2, 3]),
        &support::PanicRegion,
        support::self_consistency(1.0),
        &support::FixedAnneal,
        &fixture.clock,
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&fixture.vault), error)
}

fn zero_region_preserves_state(root: &Path) -> Value {
    let fixture = support::Fixture::happy(root);
    let before = support::aggregate_state(&fixture.vault);
    let error = materialize_completion_autofill_with_assay_and_region(
        &fixture.vault,
        &support::FakeAssay::sufficient(),
        &fixture.cx,
        &fixture.panel,
        support::domain(),
        support::set(&[1]),
        support::set(&[2, 3]),
        &support::MapRegion::default(),
        support::self_consistency(1.0),
        &support::FixedAnneal,
        &fixture.clock,
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&fixture.vault), error)
}

fn overlap_preserves_state(root: &Path) -> Value {
    let fixture = support::Fixture::happy(root);
    let before = support::aggregate_state(&fixture.vault);
    let error = materialize_completion_autofill_with_assay_and_region(
        &fixture.vault,
        &support::FakeAssay::sufficient(),
        &fixture.cx,
        &fixture.panel,
        support::domain(),
        support::set(&[1, 2]),
        support::set(&[2, 3]),
        &support::MapRegion::for_panel(&fixture.panel),
        support::self_consistency(1.0),
        &support::FixedAnneal,
        &fixture.clock,
    )
    .unwrap_err();
    support::edge_json(before, support::aggregate_state(&fixture.vault), error)
}

fn assert_slot_tag(row: &Value, lens_id: &str, expected: &str) {
    let slot = row["result"]["filled_cx"]
        .as_array()
        .unwrap()
        .iter()
        .find(|slot| slot["lens_id"] == lens_id)
        .unwrap_or_else(|| panic!("missing lens {lens_id}"));
    assert_eq!(slot["tag"], expected);
}

fn write_blake3_manifest(root: &Path, paths: &[PathBuf]) {
    let mut manifest = String::new();
    for path in paths {
        let bytes = fs::read(path).expect("read artifact");
        let name = path.file_name().unwrap().to_string_lossy();
        manifest.push_str(&format!("{}  {name}\n", blake3::hash(&bytes).to_hex()));
    }
    fs::write(root.join("BLAKE3SUMS.txt"), manifest).expect("write blake3 manifest");
}

fn fsv_root() -> PathBuf {
    let base = std::env::var_os("CALYX_FSV_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target").join("fsv"));
    base.join("issue1408_completion_autofill").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}
