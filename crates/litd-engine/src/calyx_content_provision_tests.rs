use calyx_assay::DEFAULT_GATE_PANEL_LENSES;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_registry::persist_vault_panel_state;

use super::*;
use crate::calyx_content_measurement_panel::load_cpu_explicit_panel_state;

/// The declared roster carries at least the diversity-gate floor of CPU-explicit
/// learned-encoder lenses.
#[test]
fn roster_declares_at_least_the_gate_floor() {
    assert!(
        roster().len() >= DEFAULT_GATE_PANEL_LENSES,
        "declared roster {} must be >= gate floor {}",
        roster().len(),
        DEFAULT_GATE_PANEL_LENSES
    );
}

/// The provisioned (panel, registry) writes to a real Aster vault and loads back through
/// the REAL engine CPU-explicit loader as a panel of declared learned-encoder lenses. In a
/// bare test process (no ORT), every lens degrades to pending -- exactly the honestly
/// pending substrate the asset pipeline persists against (#1791/#1866). This proves the
/// provisioned vault shape is valid without touching the canonical Calyx root.
#[test]
fn provisioned_panel_loads_through_the_real_cpu_explicit_loader() {
    let (panel, registry) = build_panel_and_registry().expect("build panel+registry");
    assert_eq!(panel.slots.len(), roster().len());

    let temp = crate::test_temp::TestTempDir::new("engine-content-panel-provision");
    let vault_id =
        VaultId::from_str(ENGINE_CONTENT_PANEL_VAULT_ID).expect("fixed vault id parses as ULID");
    let vault_dir = temp.path().join("vaults").join(vault_id.to_string());
    std::fs::create_dir_all(temp.path().join("vaults")).expect("mk vaults dir");
    AsterVault::new_durable(
        &vault_dir,
        vault_id,
        vault_salt(vault_id, ENGINE_CONTENT_PANEL_VAULT_NAME),
        VaultOptions {
            panel: Some(panel.clone()),
            ..VaultOptions::default()
        },
    )
    .expect("create durable temp vault");
    persist_vault_panel_state(&vault_dir, &panel, &registry).expect("persist panel state");

    let state = load_cpu_explicit_panel_state(&vault_dir)
        .expect("real CPU-explicit loader accepts the provisioned panel");
    assert_eq!(
        state.panel.slots.len(),
        roster().len(),
        "loader keeps every declared lens slot"
    );
    for slot in &state.panel.slots {
        assert_eq!(slot.state, calyx_core::SlotState::Active);
    }
    println!(
        "engine_content_panel_provision_hermetic declared={} vault={}",
        state.panel.slots.len(),
        vault_dir.display()
    );
}

/// Provisioning harness (NOT run by the gate; `#[ignore]`d because it writes the CANONICAL
/// external Calyx root). Run explicitly to (re)materialize the substrate:
///   cargo test -p litd-engine --lib \
///     calyx_content_provision::tests::provision_writes_canonical_engine_content_panel \
///     -- --ignored --exact --nocapture
#[test]
#[ignore = "provisioning harness: writes the canonical C:/code/GameEditor/Calyx root; run explicitly"]
fn provision_writes_canonical_engine_content_panel() {
    let report = provision_canonical_engine_content_panel().expect("provision canonical panel");
    assert_eq!(report.vault_name, ENGINE_CONTENT_PANEL_VAULT_NAME);
    assert!(report.declared_lens_count >= DEFAULT_GATE_PANEL_LENSES);
    assert!(
        report.vault_dir.join("CURRENT").is_file(),
        "vault manifest CURRENT exists"
    );
    assert!(report.index_path.is_file(), "vaults/index.json exists");
    println!(
        "PROVISIONED_ENGINE_CONTENT_PANEL root={} vault_id={} vault_dir={} index={} declared_lenses={} manifest_seq={}",
        report.calyx_root.display(),
        report.vault_id,
        report.vault_dir.display(),
        report.index_path.display(),
        report.declared_lens_count,
        report.manifest_seq
    );
}
