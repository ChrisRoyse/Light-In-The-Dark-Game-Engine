use std::{env, path::PathBuf};

use litd_engine::calyx_content::EngineContentA37AdmissionRef;
use serde_json::Value;

const A37_ADMISSION_CF_ENV: &str = "LITD_ENGINE_CONTENT_A37_ADMISSION_CF_ROOT";
const A37_ADMISSION_KEY_ENV: &str = "LITD_ENGINE_CONTENT_A37_ADMISSION_KEY";
const DEFAULT_A37_ADMISSION_KEY: &str = "a37_multi_anchor_admission";

pub(super) fn admission_ref_from_env() -> Option<EngineContentA37AdmissionRef> {
    let cf_root = env::var_os(A37_ADMISSION_CF_ENV).map(PathBuf::from)?;
    let association_key = env::var(A37_ADMISSION_KEY_ENV)
        .ok()
        .filter(|key| !key.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_A37_ADMISSION_KEY.to_string());
    Some(EngineContentA37AdmissionRef::new(cf_root, association_key))
}

pub(super) fn admission_config_summary(admission: Option<&EngineContentA37AdmissionRef>) -> Value {
    match admission {
        Some(admission) => serde_json::json!({
            "configured": true,
            "cf_root": admission.cf_root.display().to_string(),
            "association_key": admission.association_key,
            "cf_root_env": A37_ADMISSION_CF_ENV,
            "association_key_env": A37_ADMISSION_KEY_ENV
        }),
        None => serde_json::json!({
            "configured": false,
            "cf_root_env": A37_ADMISSION_CF_ENV,
            "association_key_env": A37_ADMISSION_KEY_ENV
        }),
    }
}

pub(super) fn exact_sparse_multi_roster_gate_passed(
    assay_gate: &Value,
    roster: &[Value],
    measured_learned_lenses: usize,
) -> bool {
    if assay_gate["passed"] != true
        || assay_gate["assayed_lens_count"].as_u64() != Some(measured_learned_lenses as u64)
        || !accepted_outcome(assay_gate)
    {
        return false;
    }
    let Some(assayed) = assay_gate["assayed_lenses"].as_array() else {
        return false;
    };
    if assayed.len() != roster.len() || assayed.len() != measured_learned_lenses {
        return false;
    }
    let has_sparse = assayed.iter().any(|lens| {
        lens["lens_name"] == "a38_spladepp_v1_sparse"
            && lens["source_vector_kind"] == "sparse"
            && lens["assay_projection"] == "sparse_hash_dense_8192"
            && lens["assay_dim"].as_u64() == Some(8192)
            && lens["assay_vector_sha256"]
                .as_str()
                .is_some_and(|value| !value.is_empty())
    });
    let has_colbert = assayed.iter().any(|lens| {
        lens["lens_name"] == "a38_answerai_colbert_small_v1"
            && lens["source_vector_kind"] == "multi"
            && lens["assay_projection"] == "multi_mean_dense"
            && lens["assay_dim"].as_u64() == Some(384)
            && lens["assay_vector_sha256"]
                .as_str()
                .is_some_and(|value| !value.is_empty())
    });
    let db_admission_valid = assay_gate["outcome"] == "db_native_a37_admission_persisted"
        && assay_gate["a37_gate_source"] == "db_native_multi_anchor_admission"
        && assay_gate["a37_admission"]["report"]["status"] == "gate_passed"
        && assay_gate["a37_admission"]["report"]["gate_passed"] == true
        && assay_gate["a37_admission"]["report"]["lens_count"].as_u64()
            == Some(measured_learned_lenses as u64);
    let single_card_valid = assay_gate["outcome"] == "gate_passed_persisted";
    has_sparse && has_colbert && (single_card_valid || db_admission_valid)
}

fn accepted_outcome(assay_gate: &Value) -> bool {
    assay_gate["outcome"] == "gate_passed_persisted"
        || assay_gate["outcome"] == "db_native_a37_admission_persisted"
}
