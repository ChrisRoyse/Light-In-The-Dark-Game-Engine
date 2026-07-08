use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use calyx_aster::cf::ColumnFamily;
use calyx_aster::sst::SstReader;
use calyx_aster::storage_names::{SstName, classify_sst};
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{
    Constellation, CxFlags, InputRef, LedgerRef, Modality, SlotId, SlotVector, VaultId, VaultStore,
};
use calyx_testkit::fsv::{fsv_root, list_files, reset_dir, write_blake3_sums, write_json};
use serde_json::json;

const VAULT_ID: &str = "01ARZ3NDEKTSV4RRFFQ69G5F33";
const SALT: &[u8] = b"issue1433-readback-cf-seq";

#[test]
fn issue1433_readback_cf_seq_scans_physical_sst_rows() {
    let (root, keep_root) = fsv_root("CALYX_ISSUE1433_FSV_ROOT", "issue1433-readback-cf-seq");
    reset_dir(&root);
    let vault_dir = root.join("vault");
    let vault = AsterVault::new_durable(
        &vault_dir,
        vault_id(),
        SALT.to_vec(),
        VaultOptions::default(),
    )
    .expect("open vault");
    let cx_id = vault
        .put(sample_constellation(&vault, "issue1433-base-row"))
        .expect("put base row");
    vault.flush().expect("flush vault");

    let direct_rows = physical_rows_for_seq(&vault_dir, ColumnFamily::Base, 1);
    assert!(!direct_rows.is_empty());
    let seq = command([
        "readback",
        "--cf",
        "base",
        "--vault",
        &display(&vault_dir),
        "--seq",
        "1",
    ]);
    assert_success(&seq);
    let seq_stdout = stdout(&seq);
    assert_eq!(cf_line_count(&seq_stdout), direct_rows.len());
    assert!(seq_stdout.contains("CF\tbase"));
    assert!(seq_stdout.contains(&direct_rows[0].key_hex));

    let all = command(["readback", "--cf", "base", "--vault", &display(&vault_dir)]);
    assert_success(&all);
    assert_eq!(cf_line_count(&stdout(&all)), direct_rows.len());

    let empty_seq = command([
        "readback",
        "--cf",
        "base",
        "--vault",
        &display(&vault_dir),
        "--seq",
        "999",
    ]);
    assert_success(&empty_seq);
    assert_eq!(stdout(&empty_seq), "");

    let bad_seq = command([
        "readback",
        "--cf",
        "base",
        "--vault",
        &display(&vault_dir),
        "--seq",
        "not-a-seq",
    ]);
    assert!(!bad_seq.status.success());
    assert!(stderr(&bad_seq).contains("CALYX_CLI_USAGE_ERROR"));

    let bad_cf = command([
        "readback",
        "--cf",
        "missing_cf",
        "--vault",
        &display(&vault_dir),
        "--seq",
        "1",
    ]);
    assert!(!bad_cf.status.success());
    assert!(stderr(&bad_cf).contains("CALYX_CLI_USAGE_ERROR"));

    let readback = json!({
        "issue": 1433,
        "source_of_truth": "physical Aster Base CF SST rows read separately from CLI stdout",
        "vault_dir": display(&vault_dir),
        "cx_id": cx_id.to_string(),
        "direct_rows": direct_rows,
        "cli_seq_stdout": seq_stdout,
        "cli_all_stdout": stdout(&all),
        "empty_seq_stdout": stdout(&empty_seq),
        "bad_seq_stderr": stderr(&bad_seq),
        "bad_cf_stderr": stderr(&bad_cf),
        "files": list_files(&root),
    });
    write_json(&root.join("issue1433-readback-cf-seq.json"), &readback);
    write_blake3_sums(&root);
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());

    if !keep_root {
        fs::remove_dir_all(root).expect("cleanup fsv root");
    }
}

#[derive(Debug, serde::Serialize)]
struct PhysicalRow {
    file: String,
    key_hex: String,
    value_hex_prefix: String,
}

fn physical_rows_for_seq(vault: &Path, cf: ColumnFamily, seq: u64) -> Vec<PhysicalRow> {
    let mut rows = Vec::new();
    for file in sst_files_for_seq(&vault.join("cf").join(cf.name()), seq) {
        let reader = SstReader::open(&file).expect("open SST");
        for row in reader.iter().expect("iterate SST") {
            rows.push(PhysicalRow {
                file: display(&file),
                key_hex: hex(&row.key),
                value_hex_prefix: hex_prefix(&row.value, 24),
            });
        }
    }
    rows
}

fn sst_files_for_seq(dir: &Path, seq: u64) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).expect("read CF dir") {
        let path = entry.expect("read CF entry").path();
        let Some(name) = classify_sst(&path).expect("classify SST") else {
            continue;
        };
        let matches = match name {
            SstName::Router { seq: actual } | SstName::DurableBatch { seq: actual, .. } => {
                actual == seq
            }
            SstName::Compacted { .. } => false,
        };
        if matches {
            files.push(path);
        }
    }
    files.sort();
    files
}

fn sample_constellation(vault: &AsterVault, label: &str) -> Constellation {
    let cx_id = vault.cx_id_for_input(label.as_bytes(), 1433);
    let mut input_hash = [0_u8; 32];
    input_hash[..label.len()].copy_from_slice(label.as_bytes());
    Constellation {
        cx_id,
        vault_id: vault_id(),
        panel_version: 1433,
        created_at: 1_786_000_143,
        input_ref: InputRef {
            hash: input_hash,
            pointer: Some(format!("synthetic://issue1433/{label}")),
            redacted: false,
        },
        modality: Modality::Structured,
        slots: BTreeMap::from([(
            SlotId::new(0),
            SlotVector::Dense {
                dim: 2,
                data: vec![14.33, 1.0],
            },
        )]),
        scalars: BTreeMap::from([("row_id".to_string(), 1433.0)]),
        metadata: BTreeMap::from([("label".to_string(), label.to_string())]),
        anchors: Vec::new(),
        provenance: LedgerRef {
            seq: 1,
            hash: [0x33; 32],
        },
        flags: CxFlags::default(),
    }
}

fn command<const N: usize>(args: [&str; N]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_calyx"));
    command.args(args);
    command.output().expect("run calyx")
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "status={} stderr={}",
        output.status,
        stderr(output)
    );
}

fn cf_line_count(stdout: &str) -> usize {
    stdout
        .lines()
        .filter(|line| line.starts_with("CF\t"))
        .count()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout utf8")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("stderr utf8")
}

fn display(path: &Path) -> String {
    path.display().to_string()
}

fn hex_prefix(bytes: &[u8], limit: usize) -> String {
    hex(&bytes[..bytes.len().min(limit)])
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
}

fn vault_id() -> VaultId {
    VAULT_ID.parse().expect("vault id")
}
