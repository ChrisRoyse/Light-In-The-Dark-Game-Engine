use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use calyx_aster::cf::{ColumnFamily, base_key, slot_key};
use calyx_aster::dedup::{
    CALYX_DEDUP_SLOT_NOT_IN_CONSTELLATION, CALYX_DEDUP_TEMPORAL_SLOT_IN_REQUIRED, DedupAction,
    DedupOnlineKind, DedupPolicy, DedupResult, EpochSecs, IngestInput, OccurrenceId, TauStrategy,
    TctCosineConfig, decode_dedup_online_event, dedup_online_key, ingest_at,
};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    Asymmetry, FixedClock, LensId, Modality, Panel, QuantPolicy, Slot, SlotId, SlotKey, SlotShape,
    SlotState, SlotVector, StructuredRecord, StructuredValue, VaultId, structured_input,
    structured_metadata,
};
use calyx_ledger::{EntryKind, decode as decode_ledger};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use ulid::Ulid;

const PANEL_VERSION: u32 = 1_415;
const VAULT_SALT: &[u8] = b"issue-1415-structured-tct-dedup";
const TAU: f32 = 0.95;
const ROLE_SLOT: SlotId = SlotId::new(31);
const ECON_SLOT: SlotId = SlotId::new(32);
const TEMPORAL_SLOT: SlotId = SlotId::new(35);

#[test]
fn issue1415_structured_tct_cosine_import_dedup_persists_to_aster() {
    let dir = fsv_dir("issue1415_structured_tct_dedup");
    fs::create_dir_all(&dir).unwrap();
    let vault_id = VaultId::from_ulid(Ulid::from_bytes([0x15; 16]));
    let vault = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        writer_options(),
        FixedClock::new(1_415_000),
    )
    .unwrap();

    let before = aggregate_state(&vault);
    let base = import_input("quest_reward_base", [1.0, 0.0], Some([1.0, 0.0]));
    let near = import_input("quest_reward_near", [0.99, 0.01], Some([0.98, 0.02]));
    let partial = import_input("quest_reward_econ_mismatch", [0.99, 0.01], Some([0.0, 1.0]));
    let missing = import_input("quest_reward_missing_econ", [0.99, 0.01], None);

    let base_result = ingest_at(&vault, &base, EpochSecs(1_415_001), None).unwrap();
    let DedupResult::New(base_id) = base_result else {
        panic!("base structured import must create a new constellation");
    };
    let near_id = cx_id_for(&near);
    let partial_id = cx_id_for(&partial);
    let near_result = ingest_at(&vault, &near, EpochSecs(1_415_002), None).unwrap();
    assert_eq!(
        near_result,
        DedupResult::DedupMerge {
            into: base_id,
            occurrence: OccurrenceId(0)
        }
    );

    let edge_partial_result = ingest_at(&vault, &partial, EpochSecs(1_415_003), None).unwrap();
    assert_eq!(edge_partial_result, DedupResult::New(partial_id));

    let state_before_error = aggregate_state(&vault);
    let edge_missing_error = ingest_at(&vault, &missing, EpochSecs(1_415_004), None)
        .expect_err("missing required structured slot rejects import");
    assert_eq!(
        edge_missing_error.code,
        CALYX_DEDUP_SLOT_NOT_IN_CONSTELLATION
    );
    assert_eq!(aggregate_state(&vault), state_before_error);

    let edge_temporal_error = temporal_required_policy_error(&dir, vault_id);
    assert_eq!(edge_temporal_error, CALYX_DEDUP_TEMPORAL_SLOT_IN_REQUIRED);
    vault.flush().unwrap();
    let committed_seq = vault.latest_seq();
    drop(vault);

    let reader = AsterVault::new_durable_with_clock(
        &dir,
        vault_id,
        VAULT_SALT.to_vec(),
        reader_options(),
        FixedClock::new(1_415_900),
    )
    .unwrap();
    assert_eq!(reader.latest_seq(), committed_seq);
    let after = aggregate_state(&reader);
    assert_eq!(after.base_rows, before.base_rows + 2);
    assert_eq!(after.ledger_rows, before.ledger_rows + 3);
    assert_eq!(after.online_rows, before.online_rows + 1);
    assert_eq!(after.role_slot_rows, before.role_slot_rows + 2);
    assert_eq!(after.econ_slot_rows, before.econ_slot_rows + 2);

    let base_readback = base_summary(&reader, base_id);
    let partial_readback = base_summary(&reader, partial_id);
    let near_base_key = base_key(near_id);
    let near_base_present = reader
        .read_cf_at(reader.latest_seq(), ColumnFamily::Base, &near_base_key)
        .unwrap()
        .is_some();
    assert!(!near_base_present);
    assert_eq!(read_dense_slot(&reader, base_id, ROLE_SLOT), vec![1.0, 0.0]);
    assert_eq!(read_dense_slot(&reader, base_id, ECON_SLOT), vec![1.0, 0.0]);
    assert_eq!(
        read_dense_slot(&reader, partial_id, ECON_SLOT),
        vec![0.0, 1.0]
    );

    let collapse = collapse_event_summary(&reader, base_id, near_id, OccurrenceId(0));
    let ledger = ledger_summaries(&reader);
    assert_eq!(ledger.len(), 3);
    assert!(
        ledger
            .iter()
            .any(|entry| entry["payload"]["dedup_result"] == "DedupMerge")
    );

    let report_path = dir.join("issue1415-structured-tct-dedup-readback.json");
    let report = json!({
        "issue": 1415,
        "source_of_truth": "read-only Aster router readback from Base, slot, Online, and Ledger CF row bytes",
        "vault_dir": dir.display().to_string(),
        "committed_seq": committed_seq,
        "policy": {
            "kind": "TctCosine",
            "action": "Collapse",
            "required_slots": [ROLE_SLOT.get(), ECON_SLOT.get()],
            "tau": TAU,
        },
        "structured_panel": {
            "panel_version": PANEL_VERSION,
            "role_slot": ROLE_SLOT.get(),
            "economy_slot": ECON_SLOT.get(),
            "temporal_rejected_slot": TEMPORAL_SLOT.get(),
        },
        "before": before,
        "after": after,
        "ids": {
            "base": base_id.to_string(),
            "near_candidate": near_id.to_string(),
            "partial_mismatch": partial_id.to_string(),
        },
        "base_cf": {
            "base": base_readback,
            "partial_mismatch": partial_readback,
            "near_candidate_base_key_hex": hex(&near_base_key),
            "near_candidate_base_present": near_base_present,
        },
        "slot_cf": {
            "base_role": read_slot_summary(&reader, base_id, ROLE_SLOT),
            "base_economy": read_slot_summary(&reader, base_id, ECON_SLOT),
            "partial_economy": read_slot_summary(&reader, partial_id, ECON_SLOT),
        },
        "online_cf": {
            "collapse": collapse,
        },
        "ledger_cf": ledger,
        "edges": [
            {
                "name": "partial_required_slot_mismatch_imports_as_new",
                "result": format!("{edge_partial_result:?}"),
                "base_rows_unchanged_by_collapse": after.base_rows == before.base_rows + 2,
            },
            {
                "name": "missing_required_slot_fails_closed",
                "actual_code": edge_missing_error.code,
                "state_preserved": aggregate_state(&reader) == after,
            },
            {
                "name": "temporal_slot_cannot_be_required_for_tct",
                "actual_code": edge_temporal_error,
            }
        ],
    });
    fs::write(&report_path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    let report_bytes = fs::read(&report_path).unwrap();
    let report_sha256 = hex(&Sha256::digest(&report_bytes));
    let report_blake3 = hex(blake3::hash(&report_bytes).as_bytes());
    fs::write(
        dir.join("BLAKE3SUMS"),
        format!("{report_blake3}  {}\n", report_path.display()),
    )
    .unwrap();

    println!("ISSUE1415_FSV_ROOT={}", dir.display());
    println!("ISSUE1415_READBACK={}", report_path.display());
    println!("ISSUE1415_READBACK_SHA256={report_sha256}");
    println!("ISSUE1415_READBACK_BLAKE3={report_blake3}");
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct AggregateState {
    base_rows: usize,
    ledger_rows: usize,
    online_rows: usize,
    role_slot_rows: usize,
    econ_slot_rows: usize,
}

fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        base_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Base)
            .unwrap()
            .len(),
        ledger_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Ledger)
            .unwrap()
            .len(),
        online_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::Online)
            .unwrap()
            .len(),
        role_slot_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::slot(ROLE_SLOT))
            .unwrap()
            .len(),
        econ_slot_rows: vault
            .scan_cf_at(snapshot, ColumnFamily::slot(ECON_SLOT))
            .unwrap()
            .len(),
    }
}

fn writer_options() -> VaultOptions {
    VaultOptions {
        dedup_policy: Some(tct_policy()),
        panel: Some(structured_panel()),
        ..VaultOptions::default()
    }
}

fn reader_options() -> VaultOptions {
    VaultOptions {
        dedup_policy: Some(tct_policy()),
        panel: Some(structured_panel()),
        restore_mvcc_rows: false,
        restore_ledger_hook: false,
        read_only: true,
        selected_cfs: Some(vec![
            ColumnFamily::Base,
            ColumnFamily::Ledger,
            ColumnFamily::Online,
            ColumnFamily::slot(ROLE_SLOT),
            ColumnFamily::slot(ECON_SLOT),
        ]),
        ..VaultOptions::default()
    }
}

fn tct_policy() -> DedupPolicy {
    DedupPolicy::TctCosine(
        TctCosineConfig::new(
            vec![ROLE_SLOT, ECON_SLOT],
            TauStrategy::PerSlot(vec![(ROLE_SLOT, TAU), (ECON_SLOT, TAU)]),
            DedupAction::Collapse,
        )
        .unwrap(),
    )
}

fn temporal_required_policy_error(dir: &PathBuf, vault_id: VaultId) -> &'static str {
    let error = AsterVault::new_durable_with_clock(
        dir.join("temporal-required-rejected"),
        vault_id,
        VAULT_SALT.to_vec(),
        VaultOptions {
            dedup_policy: Some(DedupPolicy::TctCosine(
                TctCosineConfig::new(
                    vec![TEMPORAL_SLOT],
                    TauStrategy::PerSlot(vec![(TEMPORAL_SLOT, TAU)]),
                    DedupAction::Collapse,
                )
                .unwrap(),
            )),
            panel: Some(structured_panel()),
            ..VaultOptions::default()
        },
        FixedClock::new(1_415_901),
    )
    .expect_err("temporal required slot must reject vault open");
    error.code
}

fn structured_panel() -> Panel {
    Panel {
        version: PANEL_VERSION,
        slots: vec![
            content_slot(ROLE_SLOT, "structured_role_tct", "role", [0x31; 16]),
            content_slot(ECON_SLOT, "structured_economy_tct", "economy", [0x32; 16]),
            Slot {
                slot_id: TEMPORAL_SLOT,
                slot_key: SlotKey::new(TEMPORAL_SLOT, "E2_recency"),
                lens_id: LensId::from_bytes([0x35; 16]),
                shape: SlotShape::Dense(2),
                modality: Modality::Structured,
                asymmetry: Asymmetry::None,
                quant: QuantPolicy::None,
                resource: Default::default(),
                axis: Some("E2_recency".to_string()),
                retrieval_only: true,
                excluded_from_dedup: true,
                bits_about: BTreeMap::new(),
                state: SlotState::Active,
                added_at_panel_version: PANEL_VERSION,
            },
        ],
        created_at: 1_415_000,
        kernel_ref: None,
        guard_ref: None,
    }
}

fn content_slot(slot_id: SlotId, key: &str, axis: &str, lens: [u8; 16]) -> Slot {
    Slot {
        slot_id,
        slot_key: SlotKey::new(slot_id, key),
        lens_id: LensId::from_bytes(lens),
        shape: SlotShape::Dense(2),
        modality: Modality::Structured,
        asymmetry: Asymmetry::None,
        quant: QuantPolicy::None,
        resource: Default::default(),
        axis: Some(axis.to_string()),
        retrieval_only: false,
        excluded_from_dedup: false,
        bits_about: BTreeMap::new(),
        state: SlotState::Active,
        added_at_panel_version: PANEL_VERSION,
    }
}

fn import_input(name: &str, role: [f32; 2], economy: Option<[f32; 2]>) -> IngestInput {
    let mut fields = BTreeMap::new();
    fields.insert(
        "entity_id".to_string(),
        StructuredValue::Text(name.to_string()),
    );
    fields.insert(
        "kind".to_string(),
        StructuredValue::Text("quest_reward".to_string()),
    );
    fields.insert("rarity".to_string(), StructuredValue::U64(4));
    let record = StructuredRecord::new("game_object", fields).unwrap();
    let input = structured_input(&record).unwrap();
    let mut ingest = IngestInput::new(input.bytes.clone(), PANEL_VERSION, Modality::Structured)
        .with_slot(ROLE_SLOT, dense(role));
    if let Some(economy) = economy {
        ingest = ingest.with_slot(ECON_SLOT, dense(economy));
    }
    ingest.metadata = structured_metadata(&input).unwrap();
    ingest
        .metadata
        .insert("structured.entity_type".to_string(), record.entity_type);
    ingest
        .metadata
        .insert("issue".to_string(), "1415".to_string());
    ingest.redacted = false;
    ingest
}

fn dense(data: [f32; 2]) -> SlotVector {
    SlotVector::Dense {
        dim: 2,
        data: data.to_vec(),
    }
}

fn cx_id_for(input: &IngestInput) -> calyx_core::CxId {
    calyx_core::CxId::from_input(&input.raw_bytes, PANEL_VERSION, VAULT_SALT)
}

fn base_summary(vault: &AsterVault<FixedClock>, id: calyx_core::CxId) -> Value {
    let key = base_key(id);
    let bytes = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::Base, &key)
        .unwrap()
        .expect("Base CF row");
    let decoded = encode::decode_constellation_base(&bytes).unwrap();
    json!({
        "key_hex": hex(&key),
        "value_blake3": hex(blake3::hash(&bytes).as_bytes()),
        "cx_id": decoded.cx_id.to_string(),
        "modality": format!("{:?}", decoded.modality),
        "panel_version": decoded.panel_version,
        "created_at": decoded.created_at,
        "metadata": decoded.metadata,
        "provenance_seq": decoded.provenance.seq,
    })
}

fn read_slot_summary(vault: &AsterVault<FixedClock>, id: calyx_core::CxId, slot: SlotId) -> Value {
    let key = slot_key(id);
    let bytes = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::slot(slot), &key)
        .unwrap()
        .expect("slot CF row");
    json!({
        "cf": ColumnFamily::slot(slot).name(),
        "key_hex": hex(&key),
        "value_blake3": hex(blake3::hash(&bytes).as_bytes()),
        "dense": read_dense_slot(vault, id, slot),
    })
}

fn read_dense_slot(vault: &AsterVault<FixedClock>, id: calyx_core::CxId, slot: SlotId) -> Vec<f32> {
    let bytes = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::slot(slot), &slot_key(id))
        .unwrap()
        .expect("slot CF row");
    match encode::decode_slot_vector(&bytes).unwrap() {
        SlotVector::Dense { data, .. } => data,
        other => panic!("expected dense slot vector, got {other:?}"),
    }
}

fn collapse_event_summary(
    vault: &AsterVault<FixedClock>,
    into: calyx_core::CxId,
    source: calyx_core::CxId,
    occurrence: OccurrenceId,
) -> Value {
    let key = dedup_online_key(DedupOnlineKind::Collapse, into, occurrence);
    let bytes = vault
        .read_cf_at(vault.latest_seq(), ColumnFamily::Online, &key)
        .unwrap()
        .expect("collapse Online CF row");
    let event = decode_dedup_online_event(&bytes).unwrap();
    assert_eq!(event.kind, DedupOnlineKind::Collapse);
    assert_eq!(event.action, DedupAction::Collapse);
    assert_eq!(event.into, into);
    assert_eq!(event.source, source);
    assert!(event.per_slot_cos.iter().all(|(_, cos)| *cos >= TAU));
    json!({
        "key_hex": hex(&key),
        "value_blake3": hex(blake3::hash(&bytes).as_bytes()),
        "kind": format!("{:?}", event.kind),
        "into": event.into.to_string(),
        "source": event.source.to_string(),
        "occurrence": event.occurrence.0,
        "at": event.at.0,
        "action": format!("{:?}", event.action),
        "per_slot_cos": event.per_slot_cos.iter().map(|(slot, cos)| {
            json!({"slot": slot.get(), "cos": cos})
        }).collect::<Vec<_>>(),
    })
}

fn ledger_summaries(vault: &AsterVault<FixedClock>) -> Vec<Value> {
    let mut entries = vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Ledger)
        .unwrap()
        .into_iter()
        .map(|(key, bytes)| {
            let entry = decode_ledger(&bytes).unwrap();
            assert_eq!(entry.kind, EntryKind::Ingest);
            let payload: Value = serde_json::from_slice(&entry.payload).unwrap();
            (
                entry.seq,
                json!({
                    "key_hex": hex(&key),
                    "value_blake3": hex(blake3::hash(&bytes).as_bytes()),
                    "seq": entry.seq,
                    "entry_hash": hex(&entry.entry_hash),
                    "kind": format!("{:?}", entry.kind),
                    "payload": payload,
                }),
            )
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|(seq, _)| *seq);
    entries.into_iter().map(|(_, value)| value).collect()
}

fn fsv_dir(name: &str) -> PathBuf {
    if let Some(path) = std::env::var_os("CALYX_FSV_ROOT") {
        return PathBuf::from(path);
    }
    std::env::temp_dir().join(format!(
        "calyx-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
