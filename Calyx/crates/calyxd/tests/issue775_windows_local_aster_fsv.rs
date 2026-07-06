#![cfg(windows)]

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::compaction::TieringPolicy;
use calyx_aster::pressure::DiskPressureGuard;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{
    Anchor, AnchorKind, AnchorValue, Constellation, CxFlags, CxId, FixedClock, InputRef, LedgerRef,
    Modality, SlotId, SlotVector, VaultId, VaultStore,
};
use calyxd::verify::verify_restore;
use serde_json::json;

#[test]
#[ignore = "manual FSV for #775: requires local Windows CUDA/calyxd environment"]
fn issue775_windows_local_aster_fsv() {
    let fsv_root = calyx_fsv::required_fsv_root("CALYX_FSV_ROOT");
    fs::create_dir_all(&fsv_root).unwrap();
    let hot_root = required_env_path("CALYX_HOT_PATH");
    let cold_root = required_env_path("CALYX_COLD_PATH");
    let missing_cold = required_env_path("CALYX_ISSUE775_MISSING_COLD_PATH");
    fs::create_dir_all(&hot_root).unwrap();
    fs::create_dir_all(&cold_root).unwrap();

    let clock = FixedClock::new(1_785_775_000);
    let daemon_vault = hot_root.join("daemon-vault");
    let registry = hot_root.join("registry.json");
    let config = fsv_root.join("calyxd.issue775.toml");
    let logs = fsv_root.join("logs");
    fs::create_dir_all(&logs).unwrap();
    fs::write(
        fsv_root.join("cleanup-tag.txt"),
        b"issue775 synthetic local Windows vault FSV\n",
    )
    .unwrap();
    write_registry(&registry);

    let seeded = seed_daemon_vault(&daemon_vault, clock);
    eprintln!("issue775_fsv_stage=seeded_daemon");
    write_config(&config, &logs);

    let first = run_calyxd_once(&config, &fsv_root, "first");
    eprintln!("issue775_fsv_stage=calyxd_first");
    let after_first = read_daemon_vault(&daemon_vault, seeded.cx_id, clock);
    let second = run_calyxd_once(&config, &fsv_root, "second");
    eprintln!("issue775_fsv_stage=calyxd_second");
    let after_second = read_daemon_vault(&daemon_vault, seeded.cx_id, clock);
    let restore_report = verify_restore(&daemon_vault).unwrap();
    assert!(
        restore_report.success(),
        "{:?}",
        restore_report.failure_reasons()
    );
    eprintln!("issue775_fsv_stage=restore_verified");

    let tiered = run_tiered_hot_cold_vault(&hot_root, &cold_root, clock);
    eprintln!("issue775_fsv_stage=tiered_hot_cold");
    let missing_cold_error = missing_cold_path_fails_loud(&hot_root, &missing_cold, clock);
    eprintln!("issue775_fsv_stage=missing_cold_error");
    let disk_pressure = disk_pressure_fails_before_wal(&daemon_vault, clock);
    eprintln!("issue775_fsv_stage=disk_pressure_error");
    let lock_contention = lock_contention_fails_loud(&daemon_vault, clock);
    eprintln!("issue775_fsv_stage=lock_contention_error");

    let report = json!({
        "issue": 775,
        "source_of_truth": "local Windows filesystem Aster vault bytes plus two real calyxd.exe --config --once process starts",
        "fsv_root": fsv_root,
        "env": {
            "calyx_home": std::env::var("CALYX_HOME").ok(),
            "calyx_hot_path": hot_root,
            "calyx_cold_path": cold_root,
            "missing_cold_path": missing_cold,
        },
        "daemon_restart": {
            "vault_path": daemon_vault,
            "config_path": config,
            "registry_path": registry,
            "seeded_cx_id": seeded.cx_id.to_string(),
            "seeded_index_key_hex": hex(INDEX_KEY),
            "first_calyxd": first,
            "second_calyxd": second,
            "after_first": after_first,
            "after_second": after_second,
            "verify_restore": restore_report,
        },
        "tiered_hot_cold": tiered,
        "edges": {
            "missing_cold_path": missing_cold_error,
            "disk_pressure": disk_pressure,
            "lock_contention": lock_contention,
        }
    });
    fs::write(
        fsv_root.join("issue775-windows-local-aster-fsv.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
}

const INDEX_KEY: &[u8] = b"issue775-index-key";
const INDEX_VALUE: &[u8] = b"issue775-index-value";

#[derive(Clone, Copy)]
struct Seeded {
    cx_id: CxId,
}

fn seed_daemon_vault(vault_dir: &Path, clock: FixedClock) -> Seeded {
    let _ = fs::remove_dir_all(vault_dir);
    fs::create_dir_all(vault_dir).unwrap();
    let vault = AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue775-daemon".to_vec(),
        VaultOptions::default(),
        clock,
    )
    .unwrap();
    let cx = constellation(0x75, 7, &[0]);
    let cx_id = cx.cx_id;
    vault.put(cx).unwrap();
    vault
        .write_cf(
            ColumnFamily::IndexBtree,
            INDEX_KEY.to_vec(),
            INDEX_VALUE.to_vec(),
        )
        .unwrap();
    vault.flush().unwrap();
    Seeded { cx_id }
}

fn read_daemon_vault(vault_dir: &Path, cx_id: CxId, clock: FixedClock) -> serde_json::Value {
    let vault = AsterVault::open_with_clock(
        vault_dir,
        vault_id(),
        b"issue775-daemon".to_vec(),
        VaultOptions::default(),
        clock,
    )
    .unwrap();
    let got = vault.get(cx_id, vault.latest_seq()).unwrap();
    let index = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::IndexBtree, INDEX_KEY)
        .unwrap();
    json!({
        "latest_seq": vault.latest_seq(),
        "cx_present": true,
        "slot_count": got.slots.len(),
        "anchor_count": got.anchors.len(),
        "index_value_hex": index.as_deref().map(hex),
        "wal_bytes": wal_bytes(vault_dir),
        "base_ssts": sst_names(&vault_dir.join("cf/base")),
        "index_ssts": sst_names(&vault_dir.join("cf/index_btree")),
    })
}

fn run_tiered_hot_cold_vault(
    hot_root: &Path,
    cold_root: &Path,
    clock: FixedClock,
) -> serde_json::Value {
    let vault_root = hot_root.join("tiered-vault");
    let _ = fs::remove_dir_all(&vault_root);
    fs::create_dir_all(&vault_root).unwrap();
    let options = VaultOptions {
        tiering_policy: Some(TieringPolicy::manual([SlotId::new(0)], 7)),
        ..VaultOptions::default()
    };
    let vault = AsterVault::new_durable_with_clock(
        &vault_root,
        vault_id(),
        b"issue775-tiered".to_vec(),
        options.clone(),
        clock,
    )
    .unwrap();
    let cx = constellation(0x76, 7, &[0, 1]);
    let cx_id = cx.cx_id;
    vault.put(cx).unwrap();
    vault.flush().unwrap();

    let hot_base = hot_root.join("cf/base");
    let hot_slot = hot_root.join("cf/slot_00");
    let cold_slot = cold_root.join("cf/slot_01");
    let misplaced_cold = vault_root.join("cf/slot_01");
    assert!(!sst_names(&hot_base).is_empty());
    assert!(!sst_names(&hot_slot).is_empty());
    assert!(!sst_names(&cold_slot).is_empty());
    assert!(sst_names(&misplaced_cold).is_empty());

    let reopened = AsterVault::open_with_clock(
        &vault_root,
        vault_id(),
        b"issue775-tiered".to_vec(),
        options,
        clock,
    )
    .unwrap();
    let got = reopened.get(cx_id, reopened.latest_seq()).unwrap();
    assert!(got.slots.contains_key(&SlotId::new(1)));

    json!({
        "vault_root": vault_root,
        "latest_seq": reopened.latest_seq(),
        "cx_id": cx_id.to_string(),
        "hot_base_ssts": sst_names(&hot_base),
        "hot_active_slot_ssts": sst_names(&hot_slot),
        "cold_inactive_slot_ssts": sst_names(&cold_slot),
        "vault_inactive_slot_ssts": sst_names(&misplaced_cold),
    })
}

fn missing_cold_path_fails_loud(
    hot_root: &Path,
    missing_cold: &Path,
    clock: FixedClock,
) -> serde_json::Value {
    let vault_root = hot_root.join("missing-cold-vault");
    let _ = fs::remove_dir_all(&vault_root);
    let options = VaultOptions {
        tiering_policy: Some(TieringPolicy::new(
            hot_root,
            missing_cold,
            [SlotId::new(0)],
            7,
        )),
        ..VaultOptions::default()
    };
    let error = AsterVault::new_durable_with_clock(
        &vault_root,
        vault_id(),
        b"issue775-missing-cold".to_vec(),
        options,
        clock,
    )
    .unwrap_err();
    assert_eq!(error.code, "CALYX_DISK_PRESSURE");
    json!({
        "error_code": error.code,
        "message": error.message,
        "remediation": error.remediation,
        "vault_root": vault_root,
        "missing_cold": missing_cold,
    })
}

fn disk_pressure_fails_before_wal(vault_dir: &Path, clock: FixedClock) -> serde_json::Value {
    let before_wal = wal_bytes(vault_dir);
    let before_seq = read_latest_seq(vault_dir, clock);
    let guard = DiskPressureGuard::new(vault_dir, 0.0, Arc::new(clock));
    let vault = AsterVault::open_with_clock(
        vault_dir,
        vault_id(),
        b"issue775-daemon".to_vec(),
        VaultOptions {
            disk_pressure_guard: Some(guard),
            ..VaultOptions::default()
        },
        clock,
    )
    .unwrap();
    let error = vault
        .write_cf(
            ColumnFamily::Base,
            b"issue775-blocked-disk".to_vec(),
            b"value".to_vec(),
        )
        .unwrap_err();
    let after_wal = wal_bytes(vault_dir);
    let blocked_absent = vault
        .read_cf_at(
            vault.latest_seq(),
            ColumnFamily::Base,
            b"issue775-blocked-disk",
        )
        .unwrap()
        .is_none();
    assert_eq!(error.code, "CALYX_DISK_PRESSURE");
    assert_eq!(before_wal, after_wal);
    assert!(blocked_absent);
    json!({
        "error_code": error.code,
        "message": error.message,
        "before_seq": before_seq,
        "after_seq": vault.latest_seq(),
        "before_wal_bytes": before_wal,
        "after_wal_bytes": after_wal,
        "wal_unchanged": before_wal == after_wal,
        "blocked_absent": blocked_absent,
    })
}

fn lock_contention_fails_loud(vault_dir: &Path, clock: FixedClock) -> serde_json::Value {
    let lock_path = vault_dir.join("locks").join("durable.commit.lock");
    fs::create_dir_all(lock_path.parent().unwrap()).unwrap();
    let before_wal = wal_bytes(vault_dir);
    let vault = AsterVault::open_with_clock(
        vault_dir,
        vault_id(),
        b"issue775-daemon".to_vec(),
        VaultOptions::default(),
        clock,
    )
    .unwrap();
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&lock_path)
        .unwrap();
    lock_file.lock().unwrap();
    let error = vault
        .write_cf(
            ColumnFamily::Base,
            b"issue775-blocked-lock".to_vec(),
            b"value".to_vec(),
        )
        .unwrap_err();
    let after_wal = wal_bytes(vault_dir);
    drop(lock_file);
    assert_eq!(error.code, "CALYX_BACKPRESSURE");
    assert_eq!(before_wal, after_wal);
    json!({
        "error_code": error.code,
        "message": error.message,
        "lock_path": lock_path,
        "before_wal_bytes": before_wal,
        "after_wal_bytes": after_wal,
        "wal_unchanged": before_wal == after_wal,
    })
}

fn run_calyxd_once(config: &Path, fsv_root: &Path, label: &str) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_calyxd"))
        .arg("--config")
        .arg(config)
        .arg("--once")
        .output()
        .expect("run calyxd --config --once");
    let stdout_path = fsv_root.join(format!("calyxd-{label}.stdout.txt"));
    let stderr_path = fsv_root.join(format!("calyxd-{label}.stderr.txt"));
    fs::write(&stdout_path, &output.stdout).unwrap();
    fs::write(&stderr_path, &output.stderr).unwrap();
    assert!(
        output.status.success(),
        "calyxd {label} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("calyx_verify_restore_constellation_count"));
    json!({
        "exit_code": output.status.code(),
        "stdout_path": stdout_path,
        "stderr_path": stderr_path,
        "stdout_contains_restore_metrics": stdout.contains("calyx_verify_restore_constellation_count"),
        "stdout_contains_chain_ok": stdout.contains("calyx_ledger_chain_verify_ok"),
    })
}

fn write_registry(path: &Path) {
    fs::write(
        path,
        br#"{"lenses":[{"lens_id":"issue775-lens","name":"Issue 775 local lens","runtime":"algorithmic"}]}"#,
    )
    .unwrap();
}

fn write_config(path: &Path, logs: &Path) {
    let health = logs.join("health.json");
    let text = format!(
        "bind_addr = \"127.0.0.1:0\"\n\
         vault_path = \"$CALYX_HOT_PATH/daemon-vault\"\n\
         registry_path = \"$CALYX_HOT_PATH/registry.json\"\n\
         vram_budget_mib = 28672\n\
         log_dir = \"{}\"\n\
         health_log_path = \"{}\"\n",
        toml_path(logs),
        toml_path(&health)
    );
    fs::write(path, text).unwrap();
}

fn constellation(seed: u8, panel_version: u32, slots: &[u16]) -> Constellation {
    let mut slot_map = BTreeMap::new();
    for slot in slots {
        slot_map.insert(
            SlotId::new(*slot),
            SlotVector::Dense {
                dim: 3,
                data: vec![f32::from(seed), f32::from(*slot), 1.0],
            },
        );
    }
    Constellation {
        cx_id: CxId::from_bytes([seed; 16]),
        vault_id: vault_id(),
        panel_version,
        created_at: 1_785_775_000 + u64::from(seed),
        input_ref: InputRef {
            hash: [seed; 32],
            pointer: Some(format!("synthetic://issue775/{seed:02x}")),
            redacted: false,
        },
        modality: Modality::Text,
        slots: slot_map,
        scalars: BTreeMap::new(),
        metadata: BTreeMap::new(),
        anchors: vec![Anchor {
            kind: AnchorKind::TestPass,
            value: AnchorValue::Bool(true),
            source: "issue775-windows-local-aster-fsv".to_string(),
            observed_at: 1_785_775_000,
            confidence: 1.0,
        }],
        provenance: LedgerRef {
            seq: 0,
            hash: [0; 32],
        },
        flags: CxFlags::default(),
    }
}

fn read_latest_seq(vault_dir: &Path, clock: FixedClock) -> u64 {
    AsterVault::open_with_clock(
        vault_dir,
        vault_id(),
        b"issue775-daemon".to_vec(),
        VaultOptions::default(),
        clock,
    )
    .unwrap()
    .latest_seq()
}

fn wal_bytes(vault_dir: &Path) -> u64 {
    let wal = vault_dir.join("wal");
    if !wal.is_dir() {
        return 0;
    }
    fs::read_dir(wal)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            (path.extension().and_then(|ext| ext.to_str()) == Some("wal")).then_some(path)
        })
        .map(|path| fs::metadata(path).unwrap().len())
        .sum()
}

fn sst_names(dir: &Path) -> Vec<String> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut names = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .filter(|name| name.ends_with(".sst"))
        .collect::<Vec<_>>();
    names.sort();
    names
}

fn required_env_path(name: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("{name} must be set for #775 FSV"))
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn toml_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "\\\\")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
