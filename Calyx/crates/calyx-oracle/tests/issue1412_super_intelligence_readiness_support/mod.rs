use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use calyx_assay::{EstimateBound, PanelSufficiency, TrustTag};
use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{
    Asymmetry, CalyxError, Clock, CxId, FixedClock, LensId, Modality, Panel, QuantPolicy, Slot,
    SlotId, SlotKey, SlotShape, SlotState, VaultId,
};
use calyx_ledger::decode;
use calyx_lodestar::{LodestarError, RecallReport};
use calyx_oracle::{
    CalibrationMeasurement, CalibrationSource, DomainId, GoodhartDefenseMeasurement,
    GoodhartDefenseSource, HeldOutSplit, KernelRecallSource, MistakeClosureMeasurement,
    MistakeClosureSource, OracleConsistencySource, OracleError, OracleSelfConsistency,
    SUPER_INTELLIGENCE_READINESS_KEY_PREFIX, SufficiencyAssay, SuperIntelligenceDomainRequest,
    SuperIntelligenceReadinessRow,
};
use serde::Serialize;
use serde_json::{Value, json};

pub const GATE_ID: &str = "issue1412-game-domain-readiness";
pub const CREATED_AT: u64 = 1_412_000;
pub const DOMAINS: [&str; 3] = ["game-unit", "game-item", "game-ability"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct AggregateState {
    pub graph_rows: usize,
    pub readiness_rows: usize,
    pub ledger_rows: usize,
}

pub struct Fixture {
    pub vault: AsterVault<FixedClock>,
    pub clock: FixedClock,
    pub panel: Panel,
    pub held_out: HeldOutSplit,
    pub sources: Sources,
}

impl Fixture {
    pub fn all_pass(root: &Path) -> Self {
        Self::new(root, Sources::all_pass())
    }

    pub fn ability_panel_blocked(root: &Path) -> Self {
        Self::new(root, Sources::ability_panel_blocked())
    }

    pub fn calibration_error(root: &Path) -> Self {
        Self::new(root, Sources::calibration_error())
    }

    fn new(root: &Path, sources: Sources) -> Self {
        reset_path(root);
        fs::create_dir_all(root).unwrap();
        Self {
            vault: AsterVault::new_durable_with_clock(
                root.join("vault"),
                vault_id(),
                b"issue1412-super-intelligence-readiness".to_vec(),
                VaultOptions::default(),
                FixedClock::new(CREATED_AT),
            )
            .expect("create issue1412 vault"),
            clock: FixedClock::new(CREATED_AT),
            panel: panel(),
            held_out: held_out(),
            sources,
        }
    }

    pub fn requests<'a>(
        &'a self,
        domains: &[DomainId],
    ) -> Vec<
        SuperIntelligenceDomainRequest<
            'a,
            DomainOracle,
            DomainAssay,
            KernelSource,
            DomainCalibration,
            DomainGoodhart,
            DomainMistake,
        >,
    > {
        domains
            .iter()
            .cloned()
            .map(|domain| SuperIntelligenceDomainRequest {
                oracle: &self.sources.oracle,
                assay: &self.sources.assay,
                kernel: &self.sources.kernel,
                calibration: &self.sources.calibration,
                goodhart: &self.sources.goodhart,
                mistakes: &self.sources.mistakes,
                panel: &self.panel,
                domain,
                held_out: &self.held_out,
            })
            .collect()
    }
}

pub struct Sources {
    oracle: DomainOracle,
    assay: DomainAssay,
    kernel: KernelSource,
    calibration: DomainCalibration,
    goodhart: DomainGoodhart,
    mistakes: DomainMistake,
}

impl Sources {
    fn all_pass() -> Self {
        Self {
            oracle: DomainOracle(map_ok(|| {
                OracleSelfConsistency::with_provenance(0.0, 0.86, false, None)
            })),
            assay: DomainAssay(map_ok(|| panel_sufficiency(1.25, 1.0))),
            kernel: KernelSource(Ok(recall_report(1.0, 2))),
            calibration: DomainCalibration(map_ok(|| CalibrationMeasurement {
                calibration_error: 0.20,
                held_out_count: 2,
                calibrated_slots: 10,
            })),
            goodhart: DomainGoodhart(map_ok(|| GoodhartDefenseMeasurement {
                pass_rate: 0.95,
                held_out_count: 2,
                report_passed: true,
                violation_count: 0,
            })),
            mistakes: DomainMistake(map_ok(|| MistakeClosureMeasurement {
                recurring_mistakes: 0,
                replayed_mistakes: 4,
            })),
        }
    }

    fn ability_panel_blocked() -> Self {
        let mut sources = Self::all_pass();
        sources
            .assay
            .0
            .insert("game-ability".to_string(), Ok(panel_sufficiency(0.40, 1.0)));
        sources
    }

    fn calibration_error() -> Self {
        let mut sources = Self::all_pass();
        sources.calibration.0.insert(
            "game-item".to_string(),
            Err(synthetic_error("CALYX_SYNTHETIC_CALIBRATION_DOWN")),
        );
        sources
    }
}

#[derive(Clone)]
pub struct DomainOracle(BTreeMap<String, Result<OracleSelfConsistency, OracleError>>);

impl OracleConsistencySource for DomainOracle {
    fn oracle_self_consistency(
        &self,
        domain: DomainId,
        _clock: &dyn Clock,
    ) -> Result<OracleSelfConsistency, OracleError> {
        lookup(&self.0, &domain)
    }
}

#[derive(Clone)]
pub struct DomainAssay(BTreeMap<String, Result<PanelSufficiency, OracleError>>);

impl SufficiencyAssay for DomainAssay {
    fn panel_sufficiency(
        &self,
        _panel: &Panel,
        domain: &DomainId,
        _clock: &dyn Clock,
    ) -> Result<PanelSufficiency, OracleError> {
        lookup(&self.0, domain)
    }
}

#[derive(Clone)]
pub struct KernelSource(Result<RecallReport, LodestarError>);

impl KernelRecallSource for KernelSource {
    fn kernel_recall_report(
        &self,
        held_out: &HeldOutSplit,
        _clock: &dyn Clock,
    ) -> Result<RecallReport, LodestarError> {
        let mut report = self.0.clone()?;
        report.held_out = held_out.held_out_ids.clone();
        Ok(report)
    }
}

#[derive(Clone)]
pub struct DomainCalibration(BTreeMap<String, Result<CalibrationMeasurement, OracleError>>);

impl CalibrationSource for DomainCalibration {
    fn calibration_measurement(
        &self,
        domain: &DomainId,
        held_out: &HeldOutSplit,
        _clock: &dyn Clock,
    ) -> Result<CalibrationMeasurement, OracleError> {
        let mut measurement = lookup(&self.0, domain)?;
        measurement.held_out_count = held_out.held_out_count();
        Ok(measurement)
    }
}

#[derive(Clone)]
pub struct DomainGoodhart(BTreeMap<String, Result<GoodhartDefenseMeasurement, OracleError>>);

impl GoodhartDefenseSource for DomainGoodhart {
    fn goodhart_defense_measurement(
        &self,
        domain: &DomainId,
        held_out: &HeldOutSplit,
        _clock: &dyn Clock,
    ) -> Result<GoodhartDefenseMeasurement, OracleError> {
        let mut measurement = lookup(&self.0, domain)?;
        measurement.held_out_count = held_out.held_out_count();
        Ok(measurement)
    }
}

#[derive(Clone)]
pub struct DomainMistake(BTreeMap<String, Result<MistakeClosureMeasurement, OracleError>>);

impl MistakeClosureSource for DomainMistake {
    fn mistake_closure_measurement(
        &self,
        domain: &DomainId,
        _clock: &dyn Clock,
    ) -> Result<MistakeClosureMeasurement, OracleError> {
        lookup(&self.0, domain)
    }
}

pub fn domains() -> Vec<DomainId> {
    DOMAINS.iter().copied().map(DomainId::from).collect()
}

pub fn aggregate_state(vault: &AsterVault<FixedClock>) -> AggregateState {
    let snapshot = vault.latest_seq();
    AggregateState {
        graph_rows: scan_count(vault, snapshot, ColumnFamily::Graph),
        readiness_rows: raw_readiness_rows(vault).len(),
        ledger_rows: scan_count(vault, snapshot, ColumnFamily::Ledger),
    }
}

pub fn raw_readiness_rows(vault: &AsterVault<FixedClock>) -> Vec<Value> {
    vault
        .scan_cf_at(vault.latest_seq(), ColumnFamily::Graph)
        .unwrap()
        .into_iter()
        .filter(|(key, _)| key.starts_with(SUPER_INTELLIGENCE_READINESS_KEY_PREFIX))
        .map(|(key, value)| {
            let row: SuperIntelligenceReadinessRow =
                serde_json::from_slice(&value).expect("decode readiness row");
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

pub fn edge_json(before: AggregateState, after: AggregateState, error: OracleError) -> Value {
    json!({
        "before": before,
        "after": after,
        "error_code": error.code(),
        "error_message": error.to_string(),
        "error_remediation": error.remediation(),
    })
}

pub fn assert_edge_preserved(edge: &Value, code: &str) {
    assert_eq!(edge["error_code"], code);
    assert_eq!(edge["before"], edge["after"]);
}

fn panel_sufficiency(panel_bits: f32, entropy_bits: f32) -> PanelSufficiency {
    PanelSufficiency {
        panel_bits,
        sufficiency_basis_bits: panel_bits,
        anchor_entropy_bits: entropy_bits,
        sufficient: panel_bits >= entropy_bits,
        deficit_bits: (entropy_bits - panel_bits).max(0.0),
        deficits: Vec::new(),
        observation_scope: None,
        trust: TrustTag::Trusted,
        estimate_bound: EstimateBound::LowerBound,
        power_calibration: None,
    }
}

fn map_ok<T: Clone>(value: impl Fn() -> T) -> BTreeMap<String, Result<T, OracleError>> {
    DOMAINS
        .iter()
        .map(|domain| ((*domain).to_string(), Ok(value())))
        .collect()
}

fn lookup<T: Clone>(
    map: &BTreeMap<String, Result<T, OracleError>>,
    domain: &DomainId,
) -> Result<T, OracleError> {
    map.get(domain.as_str())
        .cloned()
        .unwrap_or(Err(OracleError::DomainNotFound))
}

fn panel() -> Panel {
    Panel {
        version: 1_412,
        slots: (1..=10).map(slot).collect(),
        created_at: CREATED_AT,
        kernel_ref: None,
        guard_ref: None,
    }
}

fn slot(id: u16) -> Slot {
    let slot_id = SlotId::new(id);
    Slot {
        slot_id,
        slot_key: SlotKey::new(slot_id, format!("structured-readiness-slot-{id}")),
        lens_id: LensId::from_bytes([id as u8; 16]),
        shape: SlotShape::Dense(2),
        modality: Modality::Structured,
        asymmetry: Asymmetry::None,
        quant: QuantPolicy::None,
        resource: Default::default(),
        axis: Some("issue1412-readiness".to_string()),
        retrieval_only: false,
        excluded_from_dedup: false,
        bits_about: BTreeMap::new(),
        state: SlotState::Active,
        added_at_panel_version: 1_412,
    }
}

fn held_out() -> HeldOutSplit {
    HeldOutSplit::new("issue1412-held-out", vec![cx(1), cx(2)], vec![cx(3), cx(4)])
}

fn recall_report(ratio: f32, n_queries_tested: usize) -> RecallReport {
    RecallReport {
        kernel_only: ratio,
        full: 1.0,
        ratio,
        n_queries_tested,
        ..RecallReport::default()
    }
}

fn synthetic_error(code: &'static str) -> OracleError {
    CalyxError {
        code,
        message: "synthetic issue1412 source unavailable".to_string(),
        remediation: "restore issue1412 source",
    }
    .into()
}

fn scan_count(vault: &AsterVault<FixedClock>, snapshot: u64, cf: ColumnFamily) -> usize {
    vault.scan_cf_at(snapshot, cf).unwrap().len()
}

fn reset_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1412_super_intelligence_readiness")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1412 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("failed to reset issue1412 path {}: {error}", path.display()),
    }
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap()
}

fn cx(seed: u8) -> CxId {
    CxId::from_bytes([seed; 16])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
