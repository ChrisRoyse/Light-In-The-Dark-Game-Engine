use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use bincode::config;
use calyx_assay::{A37_DIVERSITY_GATE_PASSED, DEFAULT_GATE_PANEL_LENSES};
use calyx_aster::cf::{CfRouter, ColumnFamily};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use crate::calyx_content::EngineCalyxContentError;

const KEY_PREFIX: &[u8] = b"calyx/a37/admission/v1/";
const VALUE_MAGIC: &[u8] = b"CA37ADM1\0";
const CF_MEMTABLE_CAP: usize = 1_048_576;
const ADMISSION_ROLE: &str = "a37_multi_anchor_admission_card";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineContentA37AdmissionRef {
    pub cf_root: PathBuf,
    pub association_key: String,
}

impl EngineContentA37AdmissionRef {
    pub fn new(cf_root: impl Into<PathBuf>, association_key: impl Into<String>) -> Self {
        Self {
            cf_root: cf_root.into(),
            association_key: association_key.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineContentA37AdmissionReadback {
    pub cf_root: String,
    pub association_key: String,
    pub row_key_sha256: String,
    pub value_bytes: usize,
    pub value_sha256: String,
    pub readback_matches: bool,
    pub report: EngineContentA37AdmissionReport,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineContentA37AdmissionReport {
    pub schema_version: u32,
    pub role: String,
    pub status: String,
    pub mode: String,
    pub gate_passed: bool,
    pub report_count: usize,
    pub lens_count: usize,
    pub passing_lens_count: usize,
    pub min_lenses: usize,
    pub min_marginal_bits: f32,
    pub max_redundancy: f32,
    pub family_span_pass: bool,
    pub redundancy_bound_pass: bool,
    pub no_collapse_pass: bool,
    pub association_family_count: usize,
    pub association_families: BTreeMap<String, Vec<u16>>,
    pub min_best_marginal_bits: f32,
    pub max_best_marginal_bits: f32,
    pub weakest_lens: String,
    pub target_summaries: Vec<EngineContentA37TargetSummary>,
    pub lenses: Vec<EngineContentA37LensEvidence>,
    pub source_reports: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineContentA37TargetSummary {
    pub target_class: usize,
    pub domain: String,
    pub report_path: String,
    pub status: String,
    pub no_collapse_pass: bool,
    pub family_span_pass: bool,
    pub redundancy_bound_pass: bool,
    pub n_eff: f32,
    pub panel_bits: f32,
    pub max_marginal_bits: f32,
    pub keep_count: usize,
    pub park_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineContentA37LensEvidence {
    pub slot: u16,
    pub name: String,
    pub association_family: String,
    pub passed: bool,
    pub best_target_class: usize,
    pub best_domain: String,
    pub best_marginal_bits: f32,
    pub best_solo_bits: f32,
    pub target_values: Vec<EngineContentA37TargetLensValue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineContentA37TargetLensValue {
    pub target_class: usize,
    pub domain: String,
    pub marginal_bits: f32,
    pub solo_bits: f32,
    pub decision: String,
}

pub fn read_engine_content_a37_admission(
    admission: &EngineContentA37AdmissionRef,
    expected_slots: &[u16],
    expected_names: &[String],
) -> Result<EngineContentA37AdmissionReadback, EngineCalyxContentError> {
    let (report, readback) = read_record::<EngineContentA37AdmissionReport>(
        &admission.cf_root,
        &admission.association_key,
    )?;
    validate_engine_content_a37_admission_report(&report, expected_slots, expected_names)?;
    Ok(EngineContentA37AdmissionReadback { report, ..readback })
}

pub fn write_engine_content_a37_admission(
    admission: &EngineContentA37AdmissionRef,
    report: &EngineContentA37AdmissionReport,
) -> Result<EngineContentA37AdmissionReadback, EngineCalyxContentError> {
    let expected_slots = report
        .lenses
        .iter()
        .map(|lens| lens.slot)
        .collect::<Vec<_>>();
    let expected_names = report
        .lenses
        .iter()
        .map(|lens| lens.name.clone())
        .collect::<Vec<_>>();
    validate_engine_content_a37_admission_report(report, &expected_slots, &expected_names)?;
    let readback = write_record(&admission.cf_root, &admission.association_key, report)?;
    Ok(EngineContentA37AdmissionReadback {
        report: report.clone(),
        ..readback
    })
}

pub(crate) fn validate_engine_content_a37_admission_report(
    report: &EngineContentA37AdmissionReport,
    expected_slots: &[u16],
    expected_names: &[String],
) -> Result<(), EngineCalyxContentError> {
    if expected_slots.len() != expected_names.len() {
        return admission_invalid("expected measured slot/name roster is internally inconsistent");
    }
    let lens_count = expected_slots.len();
    let min_bits = report.min_marginal_bits;
    let header_passed = report.schema_version == 1
        && report.role == ADMISSION_ROLE
        && report.status == A37_DIVERSITY_GATE_PASSED
        && report.gate_passed
        && report.family_span_pass
        && report.redundancy_bound_pass
        && report.no_collapse_pass;
    if !header_passed {
        return admission_invalid(format!(
            "A37 admission refused: role={} status={} gate_passed={} family_span_pass={} redundancy_bound_pass={} no_collapse_pass={}",
            report.role,
            report.status,
            report.gate_passed,
            report.family_span_pass,
            report.redundancy_bound_pass,
            report.no_collapse_pass
        ));
    }
    if report.lens_count != lens_count
        || report.lenses.len() != lens_count
        || report.passing_lens_count != lens_count
        || lens_count < report.min_lenses.max(DEFAULT_GATE_PANEL_LENSES)
    {
        return admission_invalid(format!(
            "A37 admission roster count mismatch: expected={} lens_count={} lenses={} passing={} min_lenses={}",
            lens_count,
            report.lens_count,
            report.lenses.len(),
            report.passing_lens_count,
            report.min_lenses
        ));
    }
    if report.report_count == 0
        || report.target_summaries.is_empty()
        || report.source_reports.is_empty()
        || report.association_family_count < 2
        || !finite(min_bits)
        || !finite(report.min_best_marginal_bits)
        || !finite(report.max_best_marginal_bits)
        || report.min_best_marginal_bits < min_bits
    {
        return admission_invalid("A37 admission aggregate metrics are not gate-valid");
    }
    for target in &report.target_summaries {
        if target.domain.trim().is_empty()
            || !finite(target.n_eff)
            || !finite(target.panel_bits)
            || !finite(target.max_marginal_bits)
            || !target.redundancy_bound_pass
        {
            return admission_invalid(
                "A37 admission target summary is not finite and redundant-bound",
            );
        }
    }
    let mut seen_slots = BTreeSet::new();
    for (idx, lens) in report.lenses.iter().enumerate() {
        if lens.slot != expected_slots[idx] || lens.name != expected_names[idx] {
            return admission_invalid(format!(
                "A37 admission roster mismatch at index {idx}: expected {}:{} actual {}:{}",
                expected_slots[idx], expected_names[idx], lens.slot, lens.name
            ));
        }
        if !seen_slots.insert(lens.slot)
            || !lens.passed
            || lens.association_family.trim().is_empty()
            || lens.target_values.is_empty()
            || !finite(lens.best_marginal_bits)
            || !finite(lens.best_solo_bits)
            || lens.best_marginal_bits < min_bits
        {
            return admission_invalid(format!(
                "A37 admission lens {}:{} is not individually admitted",
                lens.slot, lens.name
            ));
        }
        for value in &lens.target_values {
            if value.domain.trim().is_empty()
                || !finite(value.marginal_bits)
                || !finite(value.solo_bits)
            {
                return admission_invalid(format!(
                    "A37 admission lens {}:{} has invalid target value",
                    lens.slot, lens.name
                ));
            }
        }
    }
    Ok(())
}

fn write_record<T>(
    cf_root: &Path,
    association_key: &str,
    record: &T,
) -> Result<EngineContentA37AdmissionReadback, EngineCalyxContentError>
where
    T: Serialize,
{
    let row_key = row_key(association_key)?;
    let value = encode(record)?;
    let mut router = CfRouter::open(cf_root, CF_MEMTABLE_CAP).map_err(admission_store_failed)?;
    router
        .put(ColumnFamily::Graph, &row_key, &value)
        .map_err(admission_store_failed)?;
    router
        .flush_cf(ColumnFamily::Graph)
        .map_err(admission_store_failed)?;
    let reopened = CfRouter::open(cf_root, CF_MEMTABLE_CAP).map_err(admission_store_failed)?;
    let readback = reopened
        .get(ColumnFamily::Graph, &row_key)
        .map_err(admission_store_failed)?
        .ok_or_else(|| admission_error("A37 admission row missing after write"))?;
    if readback != value {
        return Err(admission_error("A37 admission row changed after write"));
    }
    Ok(readback_report(
        cf_root,
        association_key,
        &row_key,
        &readback,
    ))
}

fn read_record<T>(
    cf_root: &Path,
    association_key: &str,
) -> Result<(T, EngineContentA37AdmissionReadback), EngineCalyxContentError>
where
    T: DeserializeOwned,
{
    let row_key = row_key(association_key)?;
    let router = CfRouter::open(cf_root, CF_MEMTABLE_CAP).map_err(admission_store_failed)?;
    let value = router
        .get(ColumnFamily::Graph, &row_key)
        .map_err(admission_store_failed)?
        .ok_or_else(|| admission_error("A37 admission row missing in Graph CF"))?;
    let record = decode(&value)?;
    Ok((
        record,
        readback_report(cf_root, association_key, &row_key, &value),
    ))
}

fn row_key(association_key: &str) -> Result<Vec<u8>, EngineCalyxContentError> {
    if association_key.trim().is_empty() {
        return Err(admission_error(
            "A37 admission association key must be non-empty",
        ));
    }
    let mut key = Vec::with_capacity(KEY_PREFIX.len() + association_key.len());
    key.extend_from_slice(KEY_PREFIX);
    key.extend_from_slice(association_key.as_bytes());
    Ok(key)
}

fn encode<T>(record: &T) -> Result<Vec<u8>, EngineCalyxContentError>
where
    T: Serialize,
{
    let mut bytes = VALUE_MAGIC.to_vec();
    let payload = bincode::serde::encode_to_vec(record, config::standard())
        .map_err(|error| admission_error(format!("encode A37 admission failed: {error}")))?;
    bytes.extend_from_slice(&payload);
    Ok(bytes)
}

fn decode<T>(bytes: &[u8]) -> Result<T, EngineCalyxContentError>
where
    T: DeserializeOwned,
{
    let payload = bytes
        .strip_prefix(VALUE_MAGIC)
        .ok_or_else(|| admission_error("A37 admission row has invalid magic"))?;
    let (record, consumed): (T, usize) =
        bincode::serde::decode_from_slice(payload, config::standard())
            .map_err(|error| admission_error(format!("decode A37 admission failed: {error}")))?;
    if consumed != payload.len() {
        return Err(admission_error("A37 admission row has trailing bytes"));
    }
    Ok(record)
}

fn readback_report(
    cf_root: &Path,
    association_key: &str,
    row_key: &[u8],
    value: &[u8],
) -> EngineContentA37AdmissionReadback {
    EngineContentA37AdmissionReadback {
        cf_root: cf_root.display().to_string(),
        association_key: association_key.to_string(),
        row_key_sha256: hex_sha256(row_key),
        value_bytes: value.len(),
        value_sha256: hex_sha256(value),
        readback_matches: true,
        report: placeholder_report(),
    }
}

fn placeholder_report() -> EngineContentA37AdmissionReport {
    EngineContentA37AdmissionReport {
        schema_version: 0,
        role: String::new(),
        status: String::new(),
        mode: String::new(),
        gate_passed: false,
        report_count: 0,
        lens_count: 0,
        passing_lens_count: 0,
        min_lenses: 0,
        min_marginal_bits: 0.0,
        max_redundancy: 0.0,
        family_span_pass: false,
        redundancy_bound_pass: false,
        no_collapse_pass: false,
        association_family_count: 0,
        association_families: BTreeMap::new(),
        min_best_marginal_bits: 0.0,
        max_best_marginal_bits: 0.0,
        weakest_lens: String::new(),
        target_summaries: Vec::new(),
        lenses: Vec::new(),
        source_reports: Vec::new(),
    }
}

fn finite(value: f32) -> bool {
    value.is_finite()
}

fn admission_invalid<T>(reason: impl ToString) -> Result<T, EngineCalyxContentError> {
    Err(EngineCalyxContentError::Measurement {
        phase: "a37_admission".to_string(),
        reason: reason.to_string(),
    })
}

fn admission_error(reason: impl ToString) -> EngineCalyxContentError {
    EngineCalyxContentError::Measurement {
        phase: "a37_admission".to_string(),
        reason: reason.to_string(),
    }
}

fn admission_store_failed(error: impl std::fmt::Display) -> EngineCalyxContentError {
    admission_error(error.to_string())
}

fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}
