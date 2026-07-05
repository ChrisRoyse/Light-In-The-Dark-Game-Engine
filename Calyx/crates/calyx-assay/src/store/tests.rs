use super::*;
use crate::estimate::{EstimatorKind, MiEstimate, TrustTag};
use calyx_core::{AnchorKind, FixedClock, VaultId};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

#[test]
fn assay_store_roundtrips_through_aster_cf() {
    let dir = test_dir("assay-store");
    let mut router = CfRouter::open(&dir, 1024).unwrap();
    let mut store = AssayStore::default();
    let key = AssayCacheKey::scoped(7, "stage5-corpus", vault_a(), AnchorKind::Reward);
    let subject = AssaySubject::Lens {
        slot: SlotId::new(2),
    };
    store.put(
        key.clone(),
        subject.clone(),
        estimate(0.42),
        "stage5 assay persisted",
        99,
    );

    assert_eq!(store.persist_to_aster(&mut router).unwrap(), 1);
    drop(router);
    let reopened = CfRouter::open(&dir, 1024).unwrap();
    let loaded = AssayStore::load_from_aster(&reopened).unwrap();

    assert_eq!(loaded.get(&key, &subject).unwrap().written_at_seq, 99);
    cleanup(dir);
}

#[test]
fn outcome_entropy_subject_roundtrips_through_vault() {
    let vault = AsterVault::with_clock(vault_a(), b"assay-entropy", FixedClock::new(7));
    let mut store = AssayStore::default();
    let key = AssayCacheKey::scoped(8, "oracle-domain", vault_a(), AnchorKind::Reward);
    store.put(
        key.clone(),
        AssaySubject::OutcomeEntropy,
        MiEstimate::point(1.0, 120, EstimatorKind::OutcomeEntropy, TrustTag::Trusted),
        "oracle entropy fixture",
        7,
    );

    assert_eq!(store.persist_to_vault(&vault).unwrap(), 1);
    let loaded = AssayStore::load_from_vault(&vault).unwrap();

    assert_eq!(
        loaded
            .get(&key, &AssaySubject::OutcomeEntropy)
            .unwrap()
            .estimate
            .bits,
        1.0
    );
}

#[test]
fn assay_store_rejects_unscoped_rows_before_persistence() {
    let dir = test_dir("assay-unscoped");
    let mut router = CfRouter::open(&dir, 1024).unwrap();
    let mut store = AssayStore::default();
    #[allow(deprecated)]
    let key = AssayCacheKey::new(7, "legacy-unscoped");
    store.put(
        key,
        AssaySubject::Panel,
        estimate(0.42),
        "legacy unscoped row",
        9,
    );

    let error = store.persist_to_aster(&mut router).unwrap_err();
    assert_eq!(error.code, "CALYX_VAULT_ACCESS_DENIED");
    assert_eq!(router.iter_cf(ColumnFamily::Assay).unwrap().len(), 0);
    cleanup(dir);
}

#[test]
fn assay_store_rejects_unscoped_rows_on_load() {
    let dir = test_dir("assay-unscoped-load");
    let mut router = CfRouter::open(&dir, 1024).unwrap();
    #[allow(deprecated)]
    let key = AssayCacheKey::new(7, "legacy-unscoped");
    let row = AssayRow {
        cache_key: key,
        subject: AssaySubject::Panel,
        estimate: estimate(0.42),
        provenance: "legacy unscoped row".to_string(),
        written_at_seq: 9,
        payload: None,
    };
    router
        .put(
            ColumnFamily::Assay,
            b"legacy-unscoped-key",
            &serde_json::to_vec(&row).unwrap(),
        )
        .unwrap();
    router.flush_cf(ColumnFamily::Assay).unwrap();

    let error = AssayStore::load_from_aster(&router).unwrap_err();
    assert_eq!(error.code, "CALYX_VAULT_ACCESS_DENIED");
    cleanup(dir);
}

#[test]
fn assay_store_keys_are_vault_and_anchor_scoped() {
    let dir = test_dir("assay-scope");
    let mut router = CfRouter::open(&dir, 1024).unwrap();
    let mut store = AssayStore::default();
    let subject = AssaySubject::Lens {
        slot: SlotId::new(2),
    };
    let key_a = AssayCacheKey::scoped(7, "shared", vault_a(), AnchorKind::Reward);
    let key_b = AssayCacheKey::scoped(7, "shared", vault_b(), AnchorKind::Reward);
    let key_c = AssayCacheKey::scoped(
        7,
        "shared",
        vault_a(),
        AnchorKind::Label("gold".to_string()),
    );

    store.put(key_a.clone(), subject.clone(), estimate(0.31), "a", 1);
    store.put(key_b.clone(), subject.clone(), estimate(0.32), "b", 2);
    store.put(key_c.clone(), subject.clone(), estimate(0.33), "c", 3);
    assert_eq!(store.len(), 3);
    assert_eq!(store.persist_to_aster(&mut router).unwrap(), 3);

    let loaded = AssayStore::load_from_aster(&router).unwrap();
    assert_eq!(loaded.len(), 3);
    assert_eq!(loaded.get(&key_a, &subject).unwrap().estimate.bits, 0.31);
    assert_eq!(loaded.get(&key_b, &subject).unwrap().estimate.bits, 0.32);
    assert_eq!(loaded.get(&key_c, &subject).unwrap().estimate.bits, 0.33);
    cleanup(dir);
}

#[test]
fn assay_cf_key_mismatch_fails_closed() {
    let dir = test_dir("assay-key-mismatch");
    let mut router = CfRouter::open(&dir, 1024).unwrap();
    let key = AssayCacheKey::scoped(7, "shared", vault_a(), AnchorKind::Reward);
    let subject = AssaySubject::Lens {
        slot: SlotId::new(2),
    };
    let row = AssayRow {
        cache_key: key,
        subject,
        estimate: estimate(0.42),
        provenance: "bad-key-test".to_string(),
        written_at_seq: 9,
        payload: None,
    };
    router
        .put(
            ColumnFamily::Assay,
            b"wrong-assay-key",
            &serde_json::to_vec(&row).unwrap(),
        )
        .unwrap();
    router.flush_cf(ColumnFamily::Assay).unwrap();

    let err = AssayStore::load_from_aster(&router).unwrap_err();
    assert_eq!(err.code, "CALYX_ASTER_CORRUPT_SHARD");
    cleanup(dir);
}

#[test]
fn ensemble_card_payload_roundtrips_through_assay_cf() {
    let dir = test_dir("assay-ensemble-card");
    let mut router = CfRouter::open(&dir, 1024).unwrap();
    let mut store = AssayStore::default();
    let key = AssayCacheKey::scoped(9, "ensemble", vault_a(), AnchorKind::Label("gold".into()));
    let payload = serde_json::json!({
        "schema_version": 1,
        "panel_lens_count": 10,
        "n_eff": 7.5
    });
    store.put_with_payload(
        key.clone(),
        AssaySubject::EnsembleCard,
        estimate(1.25),
        "ensemble-card-fixture",
        101,
        payload.clone(),
    );

    assert_eq!(store.persist_to_aster(&mut router).unwrap(), 1);
    drop(router);
    let reopened = CfRouter::open(&dir, 1024).unwrap();
    let loaded = AssayStore::load_from_aster(&reopened).unwrap();
    let row = loaded.get(&key, &AssaySubject::EnsembleCard).unwrap();

    assert_eq!(row.payload.as_ref(), Some(&payload));
    assert_eq!(row.estimate.bits, 1.25);
    cleanup(dir);
}

fn estimate(bits: f32) -> MiEstimate {
    MiEstimate::new(
        bits,
        bits - 0.01,
        bits + 0.01,
        120,
        EstimatorKind::Ksg,
        TrustTag::Trusted,
    )
}

fn test_dir(name: &str) -> PathBuf {
    let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("calyx-assay-{name}-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cleanup(dir: PathBuf) {
    fs::remove_dir_all(dir).unwrap();
}

fn vault_a() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn vault_b() -> VaultId {
    "01BX5ZZKBKACTAV9WEVGEMMVS0".parse().unwrap()
}
