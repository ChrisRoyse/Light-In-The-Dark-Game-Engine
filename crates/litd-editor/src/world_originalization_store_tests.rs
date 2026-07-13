use std::{
    collections::BTreeSet,
    fs,
    sync::atomic::{AtomicU64, Ordering},
};

use litd_engine::{
    calyx_content::canonical_gameeditor_calyx_root,
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
};

use super::*;

static NEXT_VAULT: AtomicU64 = AtomicU64::new(0);

struct RealVault {
    path: std::path::PathBuf,
}

impl RealVault {
    fn new(label: &str) -> Self {
        let root = canonical_gameeditor_calyx_root().expect("canonical Calyx root must exist");
        let tmp = root.join("tmp");
        ensure_real_directory_component(&tmp);
        let test_root = tmp.join("issue1670-tests");
        ensure_real_directory_component(&test_root);
        let path = test_root.join(format!(
            "{label}-{}-{}",
            std::process::id(),
            NEXT_VAULT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).expect("create real Aster test vault under canonical Calyx root");
        assert_not_reparse_point(&path);
        let path = fs::canonicalize(&path).expect("canonicalize owned issue1670 test vault");
        let test_root = fs::canonicalize(&test_root).expect("canonicalize issue1670 test root");
        assert!(path != test_root && path.starts_with(&test_root));
        Self { path }
    }

    fn store(&self, source_inventory: &BTreeSet<String>) -> WorldOriginalizationStore {
        let database = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&self.path))
            .expect("open real Aster test database");
        WorldOriginalizationStore::new(
            database,
            source_inventory.clone(),
            no_extra_forbidden_names(),
        )
    }
}

impl Drop for RealVault {
    fn drop(&mut self) {
        let root = canonical_gameeditor_calyx_root().expect("canonical Calyx root must exist");
        assert!(
            self.path
                .starts_with(root.join("tmp").join("issue1670-tests"))
        );
        let tmp = root.join("tmp");
        let test_root = tmp.join("issue1670-tests");
        assert_not_reparse_point(&tmp);
        assert_not_reparse_point(&test_root);
        let test_root = fs::canonicalize(test_root).expect("canonicalize issue1670 test root");
        let path = fs::canonicalize(&self.path).expect("canonicalize owned test vault on cleanup");
        assert!(path != test_root && path.starts_with(&test_root));
        assert_no_reparse_points(&path);
        fs::remove_dir_all(&self.path).expect("remove owned issue1670 Aster test vault");
    }
}

fn ensure_real_directory_component(path: &std::path::Path) {
    match fs::symlink_metadata(path) {
        Ok(metadata) => assert!(metadata.is_dir(), "{} is not a directory", path.display()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => match fs::create_dir(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => panic!(
                "create issue1670 test directory component {}: {error}",
                path.display()
            ),
        },
        Err(error) => panic!(
            "inspect issue1670 test directory {}: {error}",
            path.display()
        ),
    }
    assert_not_reparse_point(path);
}

fn assert_not_reparse_point(path: &std::path::Path) {
    let metadata = fs::symlink_metadata(path).expect("inspect owned issue1670 test path");
    assert!(
        !metadata.file_type().is_symlink(),
        "refusing recursive cleanup through symlink {}",
        path.display()
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        assert_eq!(
            metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT,
            0,
            "refusing recursive cleanup through reparse point {}",
            path.display()
        );
    }
}

fn assert_no_reparse_points(path: &std::path::Path) {
    assert_not_reparse_point(path);
    if path.is_dir() {
        for entry in fs::read_dir(path).expect("enumerate owned issue1670 test path") {
            assert_no_reparse_points(&entry.expect("read owned test entry").path());
        }
    }
}

fn committed() -> (WorldOriginalizationLedger, BTreeSet<String>) {
    let raw = include_str!("../../../content/ashen-reach/world_originalization.v1.json");
    let ledger = serde_json::from_str::<WorldOriginalizationLedger>(raw)
        .expect("committed ledger must decode");
    let inventory = ledger
        .entries
        .iter()
        .map(|entry| entry.source_node_id.clone())
        .collect();
    (ledger, inventory)
}

fn no_extra_forbidden_names() -> BTreeSet<String> {
    BTreeSet::new()
}

fn test_validation_context(source_inventory: &BTreeSet<String>) -> ValidationContext {
    ValidationContext {
        source_inventory: source_inventory.clone(),
        forbidden_player_facing_names: no_extra_forbidden_names(),
    }
}

#[test]
fn real_aster_stage_publish_and_independent_readback_match() {
    let vault = RealVault::new("happy");
    let (ledger, inventory) = committed();
    let store = vault.store(&inventory);
    assert!(
        store
            .read_active_manifest()
            .expect("read manifest")
            .is_none()
    );

    let staged = store.stage(&ledger).expect("stage complete generation");
    assert!(
        store
            .read_active_manifest()
            .expect("read manifest")
            .is_none()
    );
    let published = store
        .publish(&staged, None, "happy-1", "issue1670-test")
        .expect("publish generation one");
    let reread = store
        .read_active()
        .expect("independently read active generation");

    assert_eq!(published, reread);
    assert_eq!(published.manifest.seq, published.generation.seq);
    assert_eq!(reread.ledger, ledger);
    assert_eq!(reread.generation.entry_count, 149);
    assert_eq!(reread.manifest.generation, 1);
    assert_eq!(
        reread.manifest.ledger_sha256,
        reread.generation.ledger_sha256
    );
}

#[test]
fn invalid_and_conflicting_writes_leave_manifest_unchanged() {
    let vault = RealVault::new("fail-closed");
    let (ledger, inventory) = committed();
    let store = vault.store(&inventory);
    let staged = store.stage(&ledger).expect("stage generation one");
    store
        .publish(&staged, None, "fail-closed-1", "issue1670-test")
        .expect("publish generation one");
    let before = store.read_active().expect("read before invalid attempts");
    assert!(validate_audit_field("request_id", " outer-space").is_err());
    assert!(validate_audit_field("requested_by", "bad\0actor").is_err());

    let mut empty = ledger.clone();
    empty.generation = 2;
    empty.entries.clear();
    assert!(store.stage(&empty).is_err());

    let mut collision = ledger.clone();
    collision.generation = 2;
    collision.entries[1].canonical_slug = collision.entries[0].canonical_slug.clone();
    assert!(store.stage(&collision).is_err());
    assert!(
        store
            .publish(&staged, None, "stale-expected", "issue1670-test")
            .is_err()
    );

    let after = store.read_active().expect("read after invalid attempts");
    assert_eq!(before, after);
}

#[test]
fn rename_changes_generation_but_preserves_stable_identity() {
    let vault = RealVault::new("rename");
    let (ledger, inventory) = committed();
    let store = vault.store(&inventory);
    let first = store.stage(&ledger).expect("stage generation one");
    store
        .publish(&first, None, "rename-1", "issue1670-test")
        .expect("publish generation one");

    let mut renamed = ledger.clone();
    renamed.generation = 2;
    let stable_id = renamed.entries[0].entry_id.clone();
    renamed.entries[0].canonical_slug = "ironroot-refuge".to_string();
    renamed.entries[0].display_name = "Ironroot Refuge".to_string();
    renamed.entries[0].lore =
        "Forge families seal this hill refuge with witnessed oaths.".to_string();
    let second = store.stage(&renamed).expect("stage generation two");
    let active = store
        .publish(&second, Some(1), "rename-2", "issue1670-test")
        .expect("publish generation two");

    assert_eq!(active.manifest.generation, 2);
    assert_ne!(active.manifest.ledger_sha256, first.ledger_sha256);
    assert_eq!(active.ledger.entries[0].entry_id, stable_id);
    assert_eq!(active.ledger.entries[0].display_name, "Ironroot Refuge");
}

#[test]
fn inventory_removal_publishes_tombstone_under_new_validation_context() {
    use crate::{
        world_originalization_ledger::WorldOriginalizationEntryStatus,
        world_originalization_validation::source_inventory_fingerprint,
    };

    let vault = RealVault::new("inventory-transition");
    let (ledger, inventory) = committed();
    let store = vault.store(&inventory);
    let first = store.stage(&ledger).expect("stage generation one");
    store
        .publish(&first, None, "inventory-1", "issue1670-test")
        .expect("publish generation one");
    let removed_source = ledger.entries[0].source_node_id.clone();
    let stable_id = ledger.entries[0].entry_id.clone();
    drop(store);

    let mut next_inventory = inventory;
    assert!(next_inventory.remove(&removed_source));
    let next_store = vault.store(&next_inventory);
    let previous = next_store
        .read_active()
        .expect("historical generation validates under embedded context");
    assert_eq!(
        previous.generation.validation_context_sha256,
        first.validation_context_sha256
    );

    let mut next = ledger;
    next.generation = 2;
    next.source_inventory_fingerprint = source_inventory_fingerprint(&next_inventory);
    next.entries[0].status = WorldOriginalizationEntryStatus::Tombstone;
    next.entries[0].canonical_slug.clear();
    next.entries[0].display_name.clear();
    next.entries[0].lore.clear();
    let second = next_store
        .stage(&next)
        .expect("stage removal as a retained tombstone");
    assert_ne!(
        second.validation_context_sha256,
        first.validation_context_sha256
    );
    let active = next_store
        .publish(&second, Some(1), "inventory-2", "issue1670-test")
        .expect("publish generation under changed inventory context");

    assert_eq!(active.manifest.generation, 2);
    assert_eq!(active.ledger.entries[0].entry_id, stable_id);
    assert_eq!(
        active.ledger.entries[0].status,
        WorldOriginalizationEntryStatus::Tombstone
    );
    assert_eq!(
        active.generation.validation_context_sha256,
        second.validation_context_sha256
    );
}

#[test]
fn mismatched_embedded_generation_is_rejected_from_real_aster() {
    let vault = RealVault::new("corrupt-generation");
    let (ledger, inventory) = committed();
    let store = vault.store(&inventory);
    let ledger_sha256 = ledger_hash(&ledger).expect("hash committed ledger");
    let validation_context = test_validation_context(&inventory);
    let validation_context_sha256 =
        validation_context_hash(&validation_context).expect("hash validation context");
    let generation_id = generation_id(2, &ledger_sha256, &validation_context_sha256);
    let payload = GenerationPayload {
        schema: WORLD_ORIGINALIZATION_GENERATION_SCHEMA.to_string(),
        generation: 2,
        generation_id: generation_id.clone(),
        ledger_sha256: ledger_sha256.clone(),
        validation_context_sha256,
        validation_context,
        entry_count: ledger.entries.len(),
        ledger,
    };
    store
        .content
        .put_content(&EngineContentRecord {
            kind: EngineContentKind::Lore,
            id: content_id(&generation_id),
            display_name: "Corrupt generation fixture".to_string(),
            payload: serde_json::to_value(payload).expect("encode corrupt generation"),
            source: EngineContentSource {
                path: "calyx://editor/world-originalization/corruption-test".to_string(),
                author: "issue1670-corruption-test".to_string(),
                source_hash: ledger_sha256,
            },
            anchors: Vec::new(),
        })
        .expect("persist deliberately corrupt real Aster row");

    let error = store
        .read_generation(&generation_id)
        .expect_err("outer and embedded generations must agree")
        .to_string();
    assert!(error.contains("embedded_ledger_generation"), "{error}");
}

#[test]
fn content_addressed_but_semantically_invalid_generation_is_rejected() {
    let vault = RealVault::new("invalid-generation-semantics");
    let (mut ledger, inventory) = committed();
    let store = vault.store(&inventory);
    ledger.entries[1].canonical_slug = ledger.entries[0].canonical_slug.clone();
    let ledger_sha256 = ledger_hash(&ledger).expect("hash invalid ledger fixture");
    let validation_context = test_validation_context(&inventory);
    let validation_context_sha256 =
        validation_context_hash(&validation_context).expect("hash validation context");
    let generation_id = generation_id(
        ledger.generation,
        &ledger_sha256,
        &validation_context_sha256,
    );
    let payload = GenerationPayload {
        schema: WORLD_ORIGINALIZATION_GENERATION_SCHEMA.to_string(),
        generation: ledger.generation,
        generation_id: generation_id.clone(),
        ledger_sha256: ledger_sha256.clone(),
        validation_context_sha256,
        validation_context,
        entry_count: ledger.entries.len(),
        ledger,
    };
    store
        .content
        .put_content(&EngineContentRecord {
            kind: EngineContentKind::Lore,
            id: content_id(&generation_id),
            display_name: "Semantically invalid generation fixture".to_string(),
            payload: serde_json::to_value(payload).expect("encode invalid generation"),
            source: EngineContentSource {
                path: "calyx://editor/world-originalization/semantic-corruption-test".to_string(),
                author: "issue1670-corruption-test".to_string(),
                source_hash: ledger_sha256,
            },
            anchors: Vec::new(),
        })
        .expect("persist self-consistent but invalid real Aster row");

    let error = store
        .read_generation(&generation_id)
        .expect_err("persisted generation semantics must be revalidated")
        .to_string();
    assert!(error.contains("entries[1].canonical_slug"), "{error}");
    assert!(error.contains("duplicate/colliding value"), "{error}");
    assert!(
        store
            .read_active_manifest()
            .expect("read manifest after rejection")
            .is_none()
    );
}

#[test]
fn corrupt_active_manifest_cannot_be_overwritten() {
    let vault = RealVault::new("corrupt-active");
    let (ledger, inventory) = committed();
    let store = vault.store(&inventory);
    let first = store.stage(&ledger).expect("stage generation one");
    store
        .publish(&first, None, "corrupt-active-1", "issue1670-test")
        .expect("publish generation one");

    let mut next = ledger;
    next.generation = 2;
    next.entries[0].display_name = "Ironroot Refuge".to_string();
    let second = store.stage(&next).expect("stage generation two");
    let mut corrupt = manifest_payload(&second, "corrupt-active", "issue1670-test");
    let invalid_audit = manifest_payload(&first, " outer-space", "issue1670-test");
    store
        .database
        .put_record(&EngineCalyxRecord::new(
            EngineCalyxRecordKind::WorldActivationLedger,
            ACTIVE_MANIFEST_ID,
            serde_json::to_value(invalid_audit).expect("encode invalid audit manifest"),
            serde_json::json!({"author": "issue1670-corruption-test", "source_issue": 1670}),
        ))
        .expect("persist invalid audit manifest");
    let audit_error = store
        .read_active()
        .expect_err("persisted audit grammar must be revalidated")
        .to_string();
    assert!(audit_error.contains("request_id"), "{audit_error}");

    corrupt.generation = 1;
    store
        .database
        .put_record(&EngineCalyxRecord::new(
            EngineCalyxRecordKind::WorldActivationLedger,
            ACTIVE_MANIFEST_ID,
            serde_json::to_value(corrupt).expect("encode corrupt manifest"),
            serde_json::json!({
                "author": "issue1670-corruption-test",
                "source_issue": 1670
            }),
        ))
        .expect("persist deliberately corrupt active manifest");

    let error = store
        .publish(&second, Some(1), "must-not-mask", "issue1670-test")
        .expect_err("publish must fail before masking corrupt active state")
        .to_string();
    assert!(error.contains("readback mismatch"), "{error}");
    assert!(store.read_active().is_err());
}

#[test]
fn stable_identity_cannot_be_replaced_between_generations() {
    let vault = RealVault::new("identity-continuity");
    let (ledger, inventory) = committed();
    let store = vault.store(&inventory);
    let first = store.stage(&ledger).expect("stage generation one");
    store
        .publish(&first, None, "identity-1", "issue1670-test")
        .expect("publish generation one");
    let before = store.read_active().expect("read generation one");

    let mut replaced = ledger;
    replaced.generation = 2;
    replaced.entries[0].entry_id = "wore_ffffffffffffffffffffffffffffffff".to_string();
    let staged = store
        .stage(&replaced)
        .expect("replacement is internally valid before history check");
    let error = store
        .publish(&staged, Some(1), "identity-2", "issue1670-test")
        .expect_err("historical stable identity replacement must fail")
        .to_string();
    assert!(
        error.contains("retained as active row or tombstone"),
        "{error}"
    );
    let mut after = store.read_active().expect("read after rejection");
    // Staging the immutable rejected generation advances the vault snapshot,
    // but must not change either active row or its decoded payload.
    after.manifest.seq = before.manifest.seq;
    after.generation.seq = before.generation.seq;
    assert_eq!(after, before);
}
