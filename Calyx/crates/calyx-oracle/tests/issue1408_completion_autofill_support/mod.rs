use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use calyx_assay::{DeficitSuggestedAction, PanelSufficiency, SufficiencyDeficit, TrustTag};
use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::{AsterVault, VaultOptions, encode};
use calyx_core::{
    AbsentReason, AnchorKind, Asymmetry, Clock, Constellation, CxFlags, CxId, FixedClock, InputRef,
    LedgerRef, LensId, Modality, Panel, QuantPolicy, Slot, SlotId, SlotShape, SlotState,
    SlotVector, VaultId,
};
use calyx_ledger::decode;
use calyx_oracle::{
    AnnealConfig, COMPLETION_AUTOFILL_KEY_PREFIX, CompletionRegion, DomainId, OracleError,
    OracleSelfConsistency, SlotSet, SufficiencyAssay,
};
use serde::Serialize;
use serde_json::{Value, json};

pub const CREATED_AT: u64 = 1_408_000;
pub const DOMAIN: &str = "issue1408-editor-autofill";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AggregateState {
    pub base_rows: usize,
    pub graph_rows: usize,
    pub autofill_rows: usize,
    pub ledger_rows: usize,
}

pub struct Fixture {
    pub vault: AsterVault<FixedClock>,
    pub panel: Panel,
    pub cx: Constellation,
    pub clock: FixedClock,
}

impl Fixture {
    pub fn happy(root: &Path) -> Self {
        let vault = create_vault(root);
        let panel = panel();
        let cx = constellation(&panel);
        write_base(&vault, &cx);
        vault.flush().unwrap();
        Self {
            vault,
            panel,
            cx,
            clock: FixedClock::new(CREATED_AT),
        }
    }
}

#[derive(Clone)]
pub struct FakeAssay {
    report: PanelSufficiency,
}

impl FakeAssay {
    pub fn sufficient() -> Self {
        Self {
            report: PanelSufficiency {
                panel_bits: 2.0,
                sufficiency_basis_bits: 2.0,
                anchor_entropy_bits: 1.0,
                sufficient: true,
                deficit_bits: 0.0,
                deficits: Vec::new(),
                observation_scope: None,
                trust: TrustTag::Trusted,
                estimate_bound: calyx_assay::EstimateBound::LowerBound,
                power_calibration: None,
            },
        }
    }

    pub fn insufficient() -> Self {
        Self {
            report: PanelSufficiency {
                panel_bits: 0.25,
                sufficiency_basis_bits: 0.25,
                anchor_entropy_bits: 1.0,
                sufficient: false,
                deficit_bits: 0.75,
                deficits: vec![SufficiencyDeficit {
                    panel_id: "issue1408-panel".to_string(),
                    anchor: AnchorKind::Reward,
                    slot: Some(SlotId::new(2)),
                    per_slot_gaps: BTreeMap::from([(SlotId::new(2), 0.5)]),
                    deficit_bits: 0.75,
                    suggested_action: DeficitSuggestedAction::ProposeLens,
                    computed_at_seq: 1,
                    observation_scope: None,
                    reason: "issue1408 insufficient honesty gate".to_string(),
                }],
                observation_scope: None,
                trust: TrustTag::Provisional,
                estimate_bound: calyx_assay::EstimateBound::LowerBound,
                power_calibration: None,
            },
        }
    }
}

impl SufficiencyAssay for FakeAssay {
    fn panel_sufficiency(
        &self,
        _panel: &Panel,
        _domain: &DomainId,
        _clock: &dyn Clock,
    ) -> Result<PanelSufficiency, OracleError> {
        Ok(self.report.clone())
    }
}

#[derive(Default)]
pub struct MapRegion {
    members: BTreeMap<LensId, Vec<Vec<f32>>>,
}

impl MapRegion {
    pub fn for_panel(panel: &Panel) -> Self {
        let mut members = BTreeMap::new();
        for slot in &panel.slots {
            let expected = expected_vector(slot.lens_id);
            members.insert(slot.lens_id, vec![expected.clone(), expected]);
        }
        Self { members }
    }
}

impl CompletionRegion for MapRegion {
    fn members_for_lens(
        &self,
        _domain: &DomainId,
        _cx: &Constellation,
        lens_id: LensId,
    ) -> Result<Vec<Vec<f32>>, OracleError> {
        Ok(self.members.get(&lens_id).cloned().unwrap_or_default())
    }
}

pub struct PanicRegion;

impl CompletionRegion for PanicRegion {
    fn members_for_lens(
        &self,
        _domain: &DomainId,
        _cx: &Constellation,
        _lens_id: LensId,
    ) -> Result<Vec<Vec<f32>>, OracleError> {
        panic!("region must not be queried when sufficiency fails");
    }
}

pub struct FixedAnneal;

impl AnnealConfig for FixedAnneal {
    fn energy_beta(&self, _domain: &DomainId) -> Option<f32> {
        Some(1.0)
    }
}

pub fn domain() -> DomainId {
    DomainId::from(DOMAIN)
}

pub fn self_consistency(ceiling: f32) -> OracleSelfConsistency {
    OracleSelfConsistency::measured(0.0, ceiling)
}

pub fn set(indices: &[u8]) -> SlotSet {
    indices.iter().map(|index| lens(*index)).collect()
}

pub fn lens_string(index: u8) -> String {
    lens(index).to_string()
}

pub fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        base_rows: scan_count(vault, snapshot, ColumnFamily::Base),
        graph_rows: scan_count(vault, snapshot, ColumnFamily::Graph),
        autofill_rows: raw_autofill_rows(vault).len(),
        ledger_rows: scan_count(vault, snapshot, ColumnFamily::Ledger),
    }
}

pub fn raw_autofill_rows(vault: &AsterVault<FixedClock>) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Graph)
        .unwrap()
        .into_iter()
        .filter(|(key, _)| key.starts_with(COMPLETION_AUTOFILL_KEY_PREFIX))
        .map(|(key, value)| {
            let row: calyx_oracle::CompletionAutofillRow =
                serde_json::from_slice(&value).expect("decode completion autofill row");
            json!({
                "key_hex": hex(&key),
                "value_hex": hex(&value),
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
                "decoded": row,
            })
        })
        .collect()
}

pub fn raw_ledger_rows(vault: &AsterVault<FixedClock>) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Ledger)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            let entry = decode(&value).expect("decode ledger row");
            let payload: Value = serde_json::from_slice(&entry.payload).expect("ledger json");
            json!({
                "key_hex": hex(&key),
                "value_hex": hex(&value),
                "key_blake3": blake3::hash(&key).to_hex().to_string(),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
                "seq": entry.seq,
                "kind": entry.kind.as_str(),
                "actor": format!("{:?}", entry.actor),
                "subject": format!("{:?}", entry.subject),
                "payload": payload,
                "entry_hash_hex": hex(&entry.entry_hash),
                "hash_verified": entry.verify(),
            })
        })
        .collect()
}

pub fn source_rows(vault: &AsterVault<FixedClock>) -> Value {
    let rows = vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Base)
        .unwrap()
        .into_iter()
        .map(|(key, value)| {
            json!({
                "key_hex": hex(&key),
                "value_blake3": blake3::hash(&value).to_hex().to_string(),
                "value_len": value.len(),
            })
        })
        .collect::<Vec<_>>();
    json!({ "base": rows })
}

pub fn edge_json(before: AggregateState, after: AggregateState, error: OracleError) -> Value {
    json!({
        "before": before,
        "after": after,
        "error_code": error.code(),
        "error_message": error.to_string(),
    })
}

pub fn assert_edge_preserved(edge: &Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

fn create_vault(root: &Path) -> AsterVault<FixedClock> {
    reset_path(root);
    fs::create_dir_all(root).unwrap();
    AsterVault::new_durable_with_clock(
        root.join("vault"),
        vault_id(),
        b"issue1408-completion-autofill".to_vec(),
        VaultOptions::default(),
        FixedClock::new(CREATED_AT),
    )
    .expect("create issue1408 vault")
}

fn panel() -> Panel {
    Panel {
        version: 1,
        slots: (1..=3).map(slot).collect(),
        created_at: CREATED_AT,
        kernel_ref: None,
        guard_ref: None,
    }
}

fn slot(index: u8) -> Slot {
    Slot {
        slot_id: SlotId::new(index as u16),
        slot_key: SlotId::new(index as u16).with_key(format!("slot-{index}")),
        lens_id: lens(index),
        shape: SlotShape::Dense(2),
        modality: Modality::Structured,
        asymmetry: Asymmetry::None,
        quant: QuantPolicy::None,
        resource: Default::default(),
        axis: None,
        retrieval_only: false,
        excluded_from_dedup: false,
        bits_about: BTreeMap::new(),
        state: SlotState::Active,
        added_at_panel_version: 1,
    }
}

fn constellation(panel: &Panel) -> Constellation {
    let slots = BTreeMap::from([
        (
            SlotId::new(1),
            SlotVector::Dense {
                dim: 2,
                data: expected_vector(lens(1)),
            },
        ),
        (
            SlotId::new(2),
            SlotVector::Absent {
                reason: AbsentReason::Deferred,
            },
        ),
        (
            SlotId::new(3),
            SlotVector::Absent {
                reason: AbsentReason::Deferred,
            },
        ),
    ]);
    Constellation {
        cx_id: CxId::from_bytes([0x48; 16]),
        vault_id: vault_id(),
        panel_version: panel.version,
        created_at: CREATED_AT,
        input_ref: InputRef {
            hash: [0xA8; 32],
            pointer: None,
            redacted: false,
        },
        modality: Modality::Structured,
        slots,
        scalars: BTreeMap::new(),
        metadata: BTreeMap::new(),
        anchors: Vec::new(),
        provenance: LedgerRef {
            seq: 0,
            hash: [0; 32],
        },
        flags: CxFlags::default(),
    }
}

fn write_base(vault: &AsterVault<FixedClock>, cx: &Constellation) {
    vault
        .write_cf(
            ColumnFamily::Base,
            base_key(cx.cx_id),
            encode::encode_constellation_base(cx).unwrap(),
        )
        .unwrap();
}

fn expected_vector(lens_id: LensId) -> Vec<f32> {
    if lens_id.to_bytes()[0].is_multiple_of(2) {
        vec![0.0, 1.0]
    } else {
        vec![1.0, 0.0]
    }
}

fn lens(seed: u8) -> LensId {
    LensId::from_bytes([seed; 16])
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn reset_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1408_completion_autofill")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1408 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1408 path {}: {error}", path.display()),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
