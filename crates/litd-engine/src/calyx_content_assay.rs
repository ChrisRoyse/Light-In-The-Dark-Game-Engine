use std::collections::BTreeSet;

use calyx_assay::{
    A37_DIVERSITY_GATE_PASSED, EnsembleCard, EnsembleConfig, EnsembleLensInput, ensemble_card,
};
use calyx_core::{Modality, SlotId, SlotVector};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    calyx_content::{
        ENGINE_CALYX_CONTENT_MEASUREMENT_SCHEMA, EngineCalyxContentError,
        EngineContentConstellationReadback,
    },
    calyx_persistence::{
        EngineCalyxDatabase, EngineCalyxDatabaseReadback, EngineCalyxRecord, EngineCalyxRecordKind,
    },
};

pub const ENGINE_CALYX_CONTENT_ASSAY_SCHEMA: &str = "litd.engine.calyx_content_assay.v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineContentAssayReport {
    pub schema: String,
    pub assay_id: String,
    pub sample_count: usize,
    pub positive_count: usize,
    pub negative_count: usize,
    pub content_keys: Vec<String>,
    pub panel_source: String,
    pub panel_version: u32,
    pub measured_learned_lenses: usize,
    pub assayed_dense_lenses: usize,
    pub measured_slot_ids: Vec<u16>,
    pub assayed_slot_ids: Vec<u16>,
    pub assayed_lens_names: Vec<String>,
    pub sufficiency_state: String,
    pub ensemble: EnsembleCard,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineContentAssayReadback {
    pub schema: String,
    pub database: EngineCalyxDatabaseReadback,
    pub report: EngineContentAssayReport,
}

pub fn store_engine_content_assay(
    database: &EngineCalyxDatabase,
    assay_id: &str,
    readbacks: &[EngineContentConstellationReadback],
    labels: &[bool],
) -> Result<EngineContentAssayReadback, EngineCalyxContentError> {
    validate_assay_id(assay_id)?;
    validate_samples(readbacks, labels)?;
    let lenses = ensemble_lenses(readbacks)?;
    let config = EnsembleConfig {
        source: format!("engine_content_assay:{assay_id}"),
        ..EnsembleConfig::default()
    };
    let ensemble = ensemble_card(&lenses, labels, None, &config).map_err(|error| {
        EngineCalyxContentError::Measurement {
            phase: "assay".to_string(),
            reason: format!(
                "engine content ensemble assay failed: {}: {}",
                error.code, error.message
            ),
        }
    })?;
    validate_a37_gate(&ensemble)?;
    let first = &readbacks[0].measurement;
    let report = EngineContentAssayReport {
        schema: ENGINE_CALYX_CONTENT_ASSAY_SCHEMA.to_string(),
        assay_id: assay_id.to_string(),
        sample_count: readbacks.len(),
        positive_count: labels.iter().filter(|label| **label).count(),
        negative_count: labels.iter().filter(|label| !**label).count(),
        content_keys: readbacks
            .iter()
            .map(|readback| format!("{}/{}", readback.kind.as_str(), readback.id))
            .collect(),
        panel_source: first.panel_source.clone(),
        panel_version: first.panel_version,
        measured_learned_lenses: first.measured_learned_lenses,
        assayed_dense_lenses: lenses.len(),
        measured_slot_ids: first.measured_slot_ids.clone(),
        assayed_slot_ids: lenses.iter().map(|lens| lens.slot.get()).collect(),
        assayed_lens_names: lenses.iter().map(|lens| lens.name.clone()).collect(),
        sufficiency_state: "measured".to_string(),
        ensemble,
    };
    let row_id = assay_row_id(assay_id);
    let record = EngineCalyxRecord::new(
        EngineCalyxRecordKind::Provenance,
        row_id.clone(),
        serde_json::to_value(&report).map_err(content_store_failed)?,
        json!({
            "source_issue": 1456,
            "assay_id": assay_id,
            "sample_count": report.sample_count,
            "assayed_dense_lenses": report.assayed_dense_lenses,
            "sufficient": report.ensemble.sufficient,
            "a37_status": report.ensemble.a37_diversity.status,
            "a37_no_collapse_pass": report.ensemble.a37_diversity.no_collapse_pass,
            "a37_keep_count": report.ensemble.keep_count,
            "a37_park_count": report.ensemble.park_count
        }),
    );
    let database_readback = database.put_record(&record)?;
    parse_assay_readback(database_readback, &row_id)
}

pub fn read_engine_content_assay(
    database: &EngineCalyxDatabase,
    assay_id: &str,
) -> Result<EngineContentAssayReadback, EngineCalyxContentError> {
    validate_assay_id(assay_id)?;
    let row_id = assay_row_id(assay_id);
    let database_readback = database.get_record(EngineCalyxRecordKind::Provenance, &row_id)?;
    parse_assay_readback(database_readback, &row_id)
}

fn ensemble_lenses(
    readbacks: &[EngineContentConstellationReadback],
) -> Result<Vec<EnsembleLensInput>, EngineCalyxContentError> {
    let first = &readbacks[0];
    let measured = first
        .measurement
        .measured_slot_ids
        .iter()
        .zip(first.measurement.measured_lens_names.iter())
        .collect::<Vec<_>>();
    let mut lenses = Vec::new();
    let mut non_dense_slots = Vec::new();
    for (slot_id, lens_name) in measured {
        let slot = SlotId::new(*slot_id);
        let rows = readbacks
            .iter()
            .map(|readback| dense_row(readback, slot))
            .collect::<Result<Vec<_>, _>>()?;
        if rows.iter().all(|row| row.is_some()) {
            lenses.push(EnsembleLensInput::new(
                lens_name.clone(),
                slot,
                rows.into_iter().flatten().collect(),
            ));
        } else {
            non_dense_slots.push(format!("{}:{lens_name}", slot.get()));
        }
    }
    if !non_dense_slots.is_empty() {
        return Err(EngineCalyxContentError::Measurement {
            phase: "assay".to_string(),
            reason: format!(
                "A37 content assay refused dense-only surrogate: measured roster contains non-dense learned slots [{}]; exact sparse/multi A37 admission is required",
                non_dense_slots.join(", ")
            ),
        });
    }
    if lenses.len() < first.measurement.min_learned_lenses {
        return Err(EngineCalyxContentError::Measurement {
            phase: "assay".to_string(),
            reason: format!(
                "content assay requires at least {} dense measured learned lenses; got {}",
                first.measurement.min_learned_lenses,
                lenses.len()
            ),
        });
    }
    Ok(lenses)
}

fn dense_row(
    readback: &EngineContentConstellationReadback,
    slot: SlotId,
) -> Result<Option<Vec<f32>>, EngineCalyxContentError> {
    match readback.constellation.slots.get(&slot) {
        Some(SlotVector::Dense { data, .. }) => Ok(Some(data.clone())),
        Some(SlotVector::Sparse { .. } | SlotVector::Multi { .. }) => Ok(None),
        Some(SlotVector::Absent { .. }) => Err(EngineCalyxContentError::Measurement {
            phase: "assay".to_string(),
            reason: format!("measured slot {} is absent in {}", slot.get(), readback.id),
        }),
        None => Err(EngineCalyxContentError::Measurement {
            phase: "assay".to_string(),
            reason: format!("measured slot {} is missing in {}", slot.get(), readback.id),
        }),
    }
}

fn validate_samples(
    readbacks: &[EngineContentConstellationReadback],
    labels: &[bool],
) -> Result<(), EngineCalyxContentError> {
    if readbacks.len() != labels.len() {
        return invalid_assay(
            "labels",
            format!(
                "labels len {} != readbacks len {}",
                labels.len(),
                readbacks.len()
            ),
        );
    }
    if labels.iter().all(|label| *label) || labels.iter().all(|label| !*label) {
        return invalid_assay("labels", "content assay labels require both classes");
    }
    let first = readbacks
        .first()
        .ok_or_else(|| EngineCalyxContentError::InvalidContent {
            field: "content_assay.readbacks".to_string(),
            reason: "at least one measured content readback is required".to_string(),
        })?;
    let expected_slots = &first.measurement.measured_slot_ids;
    let expected_source = &first.measurement.panel_source;
    let expected_version = first.measurement.panel_version;
    let mut seen = BTreeSet::new();
    for readback in readbacks {
        if readback.constellation.modality != Modality::Text {
            return invalid_assay(
                "readback.modality",
                "content assay requires text constellations",
            );
        }
        if readback.measurement.schema != ENGINE_CALYX_CONTENT_MEASUREMENT_SCHEMA {
            return invalid_assay(
                "readback.measurement.schema",
                "unexpected measurement schema",
            );
        }
        if &readback.measurement.measured_slot_ids != expected_slots {
            return invalid_assay(
                "readback.measurement.measured_slot_ids",
                "all samples must share the same measured slot roster",
            );
        }
        if &readback.measurement.panel_source != expected_source
            || readback.measurement.panel_version != expected_version
        {
            return invalid_assay(
                "readback.measurement.panel",
                "all samples must share the same measured panel source and version",
            );
        }
        if !seen.insert(format!("{}/{}", readback.kind.as_str(), readback.id)) {
            return invalid_assay("readback.id", format!("duplicate sample {}", readback.id));
        }
    }
    Ok(())
}

fn parse_assay_readback(
    database: EngineCalyxDatabaseReadback,
    expected_row_id: &str,
) -> Result<EngineContentAssayReadback, EngineCalyxContentError> {
    if database.id != expected_row_id {
        return Err(EngineCalyxContentError::ReadbackMismatch {
            field: "assay.database.id".to_string(),
            expected: expected_row_id.to_string(),
            actual: database.id.clone(),
        });
    }
    let report = serde_json::from_value::<EngineContentAssayReport>(database.payload.clone())
        .map_err(content_store_failed)?;
    if report.schema != ENGINE_CALYX_CONTENT_ASSAY_SCHEMA {
        return Err(EngineCalyxContentError::ReadbackMismatch {
            field: "assay.schema".to_string(),
            expected: ENGINE_CALYX_CONTENT_ASSAY_SCHEMA.to_string(),
            actual: report.schema.clone(),
        });
    }
    if report.sufficiency_state != "measured" {
        return invalid_assay("sufficiency_state", "assay sufficiency was not measured");
    }
    validate_a37_gate(&report.ensemble)?;
    Ok(EngineContentAssayReadback {
        schema: ENGINE_CALYX_CONTENT_ASSAY_SCHEMA.to_string(),
        database,
        report,
    })
}

fn validate_a37_gate(ensemble: &EnsembleCard) -> Result<(), EngineCalyxContentError> {
    let gate = &ensemble.a37_diversity;
    if gate.status == A37_DIVERSITY_GATE_PASSED
        && gate.family_span_pass
        && gate.redundancy_bound_pass
        && gate.no_collapse_pass
    {
        return Ok(());
    }
    Err(EngineCalyxContentError::Measurement {
        phase: "a37_gate".to_string(),
        reason: format!(
            "A37 content assay refused: status={} family_span_pass={} redundancy_bound_pass={} no_collapse_pass={} content_lens_count={} association_family_count={} n_eff={:.6} n_eff_floor={:.6} mean_pairwise_corr={:.6} mean_pairwise_nmi={:.6} min_marginal_bits={:.6} sum_unique_pid_bits={:.6} keep_count={} park_count={} retire_count={}",
            gate.status,
            gate.family_span_pass,
            gate.redundancy_bound_pass,
            gate.no_collapse_pass,
            gate.content_lens_count,
            gate.association_family_count,
            gate.n_eff,
            gate.n_eff_floor,
            gate.mean_pairwise_corr,
            gate.mean_pairwise_nmi,
            gate.min_marginal_bits,
            gate.sum_unique_pid_bits,
            ensemble.keep_count,
            ensemble.park_count,
            ensemble.retire_count
        ),
    })
}

fn validate_assay_id(assay_id: &str) -> Result<(), EngineCalyxContentError> {
    if assay_id.trim().is_empty() || assay_id.chars().any(char::is_control) {
        return invalid_assay("assay_id", "assay id must be non-empty and printable");
    }
    Ok(())
}

fn assay_row_id(assay_id: &str) -> String {
    format!("content_assay/{assay_id}")
}

fn invalid_assay<T>(
    field: impl Into<String>,
    reason: impl ToString,
) -> Result<T, EngineCalyxContentError> {
    Err(EngineCalyxContentError::InvalidContent {
        field: format!("content_assay.{}", field.into()),
        reason: reason.to_string(),
    })
}

fn content_store_failed(error: impl std::fmt::Display) -> EngineCalyxContentError {
    EngineCalyxContentError::Codec(error.to_string())
}
