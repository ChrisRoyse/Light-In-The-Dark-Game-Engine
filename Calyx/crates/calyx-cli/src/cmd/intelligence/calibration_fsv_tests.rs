use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use calyx_assay::AssayStore;
use calyx_aster::cf::{CfRouter, ColumnFamily};
use calyx_core::{AnchorKind, CxId, FixedClock, Modality, Panel, SlotId, SlotVector, VaultStore};
use calyx_loom::{CrossTermValue, LoomStore, agreement_scalar};
use calyx_oracle::{CALYX_ORACLE_INSUFFICIENT, DomainId, OracleError, check_sufficiency};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::calibration_fsv_support::{
    DOMAIN, FsvPaths, HYBRID_MISMATCH_SEED, KNOWN_PAIR_ANCHOR, MEDLINEPLUS_URL,
    ashen_reach_readme_bytes, assert_close_f32, assert_close_f64, durable_vault,
    panel_hybrid_active, panel_ten_active, panel_two_active, planted_ashen_reach_acceptance_corpus,
    planted_hybrid_fusion_corpus, planted_known_pair_corpus, planted_known_pair_corpus_ten_lenses,
    put_oracle_evidence, scan_count, slot, slot_with_modality, ungrounded_corpus, vault_id,
};
use super::core::{load_docs, read_json_row, write_json_row};
use super::model::{
    BitsOut, HybridFusionOut, KernelFirstOut, KernelOut, ProposeLensOut, bits_report_key,
    hybrid_fusion_key, kernel_first_key, kernel_key,
};
use super::{bits, hybrid_fusion, kernel, kernel_first, propose};

#[test]
fn planted_calibration_signals_roundtrip_from_durable_state() {
    let fsv = FsvPaths::new();
    let evidence_dir = fsv.case_dir.join("bits-kernel-vault");
    let vault = durable_vault(&evidence_dir, vault_id());
    let panel = panel_two_active();
    let anchor = AnchorKind::Label(KNOWN_PAIR_ANCHOR.to_string());
    let label = "label:metformin_type_2_diabetes";

    assert_eq!(scan_count(&vault, ColumnFamily::Base), 0);
    let ids = vault
        .put_batch(planted_known_pair_corpus(vault_id()))
        .expect("persist planted calibration corpus");
    vault.flush().expect("flush planted corpus");
    assert_eq!(ids.len(), 100);
    assert_eq!(scan_count(&vault, ColumnFamily::Base), 100);

    let docs = load_docs(&vault).expect("load durable planted docs");
    assert_eq!(docs.len(), 100);
    let first_positive = docs
        .values()
        .find(|cx| cx.metadata_value("drug") == Some("metformin"))
        .expect("metformin planted row exists");
    assert_eq!(
        first_positive.metadata_value("source_url"),
        Some(MEDLINEPLUS_URL)
    );

    let bits_key = bits_report_key(label);
    let bits_report = bits::calculate(&panel, &docs, &anchor, label, true, &bits_key)
        .expect("planted drug-disease bits should recover");
    let high = bits_report
        .per_slot
        .iter()
        .find(|slot| slot.slot == 0)
        .expect("slot 0 bits");
    let low = bits_report
        .per_slot
        .iter()
        .find(|slot| slot.slot == 1)
        .expect("slot 1 bits");
    assert_close_f64(high.bits, 0.5);
    assert_close_f64(low.bits, 0.0);
    let bits_bytes = write_json_row(
        &vault,
        ColumnFamily::AnnealReport,
        bits_key.clone(),
        &bits_report,
    )
    .unwrap();
    let bits_raw = vault
        .read_cf_at(vault.snapshot(), ColumnFamily::AnnealReport, &bits_key)
        .expect("read anneal report CF")
        .expect("bits row persisted");
    assert_eq!(bits_raw, bits_bytes);
    let bits_readback: BitsOut = read_json_row(&vault, ColumnFamily::AnnealReport, &bits_key)
        .unwrap()
        .expect("bits JSON readback");
    assert_eq!(bits_readback, bits_report);

    let kernel_key = kernel_key(Some(label));
    let kernel_report =
        kernel::calculate(&docs, Some(&anchor)).expect("anchored kernel should ground");
    assert_eq!(kernel_report.total_cx, 100);
    assert_eq!(kernel_report.kernel_size, 1);
    assert_close_f32(kernel_report.recall, 1.0);
    assert!(kernel_report.grounding_gaps.is_empty());
    let kernel_bytes = write_json_row(
        &vault,
        ColumnFamily::Kernel,
        kernel_key.clone(),
        &kernel_report,
    )
    .unwrap();
    let kernel_raw = vault
        .read_cf_at(vault.snapshot(), ColumnFamily::Kernel, &kernel_key)
        .expect("read kernel CF")
        .expect("kernel row persisted");
    assert_eq!(kernel_raw, kernel_bytes);
    let kernel_readback: KernelOut = read_json_row(&vault, ColumnFamily::Kernel, &kernel_key)
        .unwrap()
        .expect("kernel JSON readback");
    assert_eq!(kernel_readback, kernel_report);

    let low_only_panel = Panel {
        slots: vec![slot(1)],
        ..panel.clone()
    };
    let report_rows_before_low_edge = scan_count(&vault, ColumnFamily::AnnealReport);
    let low_signal_error = bits::calculate(
        &low_only_panel,
        &docs,
        &anchor,
        label,
        false,
        b"bits\0low-only",
    )
    .expect_err("low-only planted panel must fail closed");
    assert_eq!(low_signal_error.code(), "CALYX_ASSAY_LOW_SIGNAL");
    assert_eq!(
        scan_count(&vault, ColumnFamily::AnnealReport),
        report_rows_before_low_edge
    );

    let insufficient = insufficient_sample_edge(&fsv.case_dir);
    let ungrounded = ungrounded_kernel_edge(&fsv.case_dir);
    let loom = loom_agreement_roundtrip(&fsv.case_dir);
    let oracle = oracle_gate_roundtrip(&fsv.case_dir, &panel);

    let artifact = json!({
        "schema": "calyx-medicalsearch-calibration-fsv-v1",
        "known_pair": {
            "drug": "metformin",
            "disease": "type_2_diabetes",
            "source_url": MEDLINEPLUS_URL,
            "anchor": label
        },
        "bits": {
            "vault_dir": evidence_dir.display().to_string(),
            "base_rows_before": 0,
            "base_rows_after": scan_count(&vault, ColumnFamily::Base),
            "assay_rows_after": scan_count(&vault, ColumnFamily::Assay),
            "anneal_report_rows_after": scan_count(&vault, ColumnFamily::AnnealReport),
            "n": bits_report.n,
            "slot0_bits": high.bits,
            "slot1_bits": low.bits,
            "panel_sufficiency": bits_report.panel_sufficiency,
            "bits_row_bytes": bits_raw.len()
        },
        "kernel": {
            "kernel_rows_after": scan_count(&vault, ColumnFamily::Kernel),
            "kernel_size": kernel_report.kernel_size,
            "recall": kernel_report.recall,
            "total_cx": kernel_report.total_cx,
            "kernel_row_bytes": kernel_raw.len()
        },
        "loom": loom,
        "oracle": oracle,
        "edge_cases": {
            "low_signal_code": low_signal_error.code(),
            "low_signal_anneal_report_rows_before": report_rows_before_low_edge,
            "low_signal_anneal_report_rows_after": scan_count(&vault, ColumnFamily::AnnealReport),
            "insufficient_samples": insufficient,
            "ungrounded_kernel": ungrounded
        }
    });
    let artifact_bytes = serde_json::to_vec_pretty(&artifact).expect("serialize artifact");
    fs::write(&fsv.artifact_path, artifact_bytes).expect("write FSV artifact");

    if !fsv.keep {
        fs::remove_dir_all(&fsv.case_dir).ok();
        fs::remove_file(&fsv.artifact_path).ok();
    }
}

#[test]
fn kernel_first_orchestrator_roundtrip_from_durable_state() {
    let fsv = FsvPaths::new();
    let artifact_path = fsv
        .artifact_path
        .with_file_name("issue1424_kernel_first_fsv_readback.json");
    let evidence_dir = fsv.case_dir.join("kernel-first-orchestrator-vault");
    let vault = durable_vault(&evidence_dir, vault_id());
    let panel = panel_ten_active();
    let anchor = AnchorKind::Label(KNOWN_PAIR_ANCHOR.to_string());
    let label = "label:metformin_type_2_diabetes";

    let before = cf_counts(&vault);
    println!("ISSUE1424_BEFORE {before}");
    assert_eq!(scan_count(&vault, ColumnFamily::Base), 0);
    let ids = vault
        .put_batch(planted_known_pair_corpus_ten_lenses(vault_id()))
        .expect("persist ten-lens planted corpus");
    vault.flush().expect("flush ten-lens corpus");
    assert_eq!(ids.len(), 100);
    assert_eq!(scan_count(&vault, ColumnFamily::Base), 100);

    let docs = load_docs(&vault).expect("load ten-lens durable docs");
    assert_eq!(docs.len(), 100);
    let report = kernel_first::calculate(&panel, &docs, &anchor, label, &kernel_first_key(label))
        .expect("kernel-first happy path should compose from ten grounded lenses");
    assert_eq!(report.stages.decompose.active_lenses, 10);
    assert_eq!(report.stages.decompose.anchored_records, 100);
    assert_eq!(report.stages.associate.within_record_slot_pairs, 4500);
    assert_eq!(report.stages.associate.between_record_pairs, 4950);
    assert_eq!(report.stages.associate.temporal_lead_lag_pairs, 99);
    assert_eq!(report.stages.associate.xterm_rows, 4500);
    assert_eq!(report.stages.associate.temporal_xterm_rows, 99);
    assert_close_f64(report.bits.panel_sufficiency, 1.0);
    assert_close_f32(report.kernel.recall, 1.0);
    assert!(report.kernel.grounding_gaps.is_empty());
    assert!(
        report
            .composed_capabilities
            .kernel_index
            .starts_with("ready:")
    );
    assert!(
        report
            .composed_capabilities
            .kernel_answer
            .starts_with("ready:")
    );
    assert!(report.composed_capabilities.guard.starts_with("ready:"));
    assert!(report.composed_capabilities.predict.starts_with("ready:"));
    assert!(report.composed_capabilities.impute.starts_with("ready:"));
    assert!(report.composed_capabilities.forecast.starts_with("ready:"));
    assert!(report.composed_capabilities.search.starts_with("ready:"));
    assert!(!report.growth.proposal_required);

    let xterm_rows = kernel_first::write_and_verify_xterm_rows(&vault, &panel, &docs)
        .expect("write and verify kernel-first XTerm rows");
    assert_eq!(xterm_rows as u64, report.stages.associate.xterm_rows);
    let temporal_rows = kernel_first::write_and_verify_temporal_rows(&vault, &docs)
        .expect("write and verify kernel-first TemporalXTerm rows");
    assert_eq!(
        temporal_rows as u64,
        report.stages.associate.temporal_xterm_rows
    );

    let bits_key = bits_report_key(label);
    let bits_bytes = write_json_row(
        &vault,
        ColumnFamily::AnnealReport,
        bits_key.clone(),
        &report.bits,
    )
    .expect("write kernel-first bits row");
    let bits_raw = vault
        .read_cf_at(vault.snapshot(), ColumnFamily::AnnealReport, &bits_key)
        .expect("read anneal report CF")
        .expect("kernel-first bits row persisted");
    assert_eq!(bits_raw, bits_bytes);
    let bits_readback: BitsOut = read_json_row(&vault, ColumnFamily::AnnealReport, &bits_key)
        .unwrap()
        .expect("bits JSON readback");
    assert_eq!(bits_readback, report.bits);

    let kernel_key = kernel_key(Some(label));
    let kernel_bytes = write_json_row(
        &vault,
        ColumnFamily::Kernel,
        kernel_key.clone(),
        &report.kernel,
    )
    .expect("write kernel-first kernel row");
    let kernel_raw = vault
        .read_cf_at(vault.snapshot(), ColumnFamily::Kernel, &kernel_key)
        .expect("read kernel CF")
        .expect("kernel-first kernel row persisted");
    assert_eq!(kernel_raw, kernel_bytes);
    let kernel_readback: KernelOut = read_json_row(&vault, ColumnFamily::Kernel, &kernel_key)
        .unwrap()
        .expect("kernel JSON readback");
    assert_eq!(kernel_readback, report.kernel);

    let proposal_key = propose::proposal_key(label);
    let proposal_bytes = write_json_row(
        &vault,
        ColumnFamily::AnnealOperators,
        proposal_key.clone(),
        &report.growth.proposal,
    )
    .expect("write kernel-first proposal row");
    let proposal_raw = vault
        .read_cf_at(
            vault.snapshot(),
            ColumnFamily::AnnealOperators,
            &proposal_key,
        )
        .expect("read anneal operators CF")
        .expect("kernel-first proposal row persisted");
    assert_eq!(proposal_raw, proposal_bytes);
    let proposal_readback: ProposeLensOut =
        read_json_row(&vault, ColumnFamily::AnnealOperators, &proposal_key)
            .unwrap()
            .expect("proposal JSON readback");
    assert_eq!(proposal_readback, report.growth.proposal);

    let final_key = kernel_first_key(label);
    let final_bytes = write_json_row(&vault, ColumnFamily::Kernel, final_key.clone(), &report)
        .expect("write kernel-first final row");
    let final_raw = vault
        .read_cf_at(vault.snapshot(), ColumnFamily::Kernel, &final_key)
        .expect("read kernel CF for final report")
        .expect("kernel-first final row persisted");
    assert_eq!(final_raw, final_bytes);
    let final_readback: KernelFirstOut = read_json_row(&vault, ColumnFamily::Kernel, &final_key)
        .unwrap()
        .expect("kernel-first JSON readback");
    assert_eq!(final_readback, report);

    let after = cf_counts(&vault);
    println!("ISSUE1424_AFTER {after}");
    assert_eq!(after["base_rows"], json!(100));
    assert_eq!(after["assay_rows"], json!(0));
    assert_eq!(after["kernel_rows"], json!(2));
    assert_eq!(after["anneal_operator_rows"], json!(1));
    assert_eq!(after["anneal_report_rows"], json!(1));
    assert_eq!(after["xterm_rows"], json!(4500));
    assert_eq!(after["temporal_xterm_rows"], json!(99));

    let empty_edge = kernel_first_empty_edge(&fsv.case_dir);
    let insufficient_lenses_edge = kernel_first_insufficient_lenses_edge(&vault, &docs, &anchor);
    let low_signal_edge = kernel_first_low_signal_edge(&fsv.case_dir);

    let artifact = json!({
        "schema": "calyx-issue1424-kernel-first-fsv-v1",
        "source_of_truth": "Aster Base, AnnealReport, Kernel, and AnnealOperators column families",
        "known_pair": {
            "drug": "metformin",
            "disease": "type_2_diabetes",
            "source_url": MEDLINEPLUS_URL,
            "anchor": label
        },
        "happy_path": {
            "vault_dir": evidence_dir.display().to_string(),
            "before": before,
            "after": after,
            "active_lenses": report.stages.decompose.active_lenses,
            "anchored_records": report.stages.decompose.anchored_records,
            "within_record_slot_pairs": report.stages.associate.within_record_slot_pairs,
            "between_record_pairs": report.stages.associate.between_record_pairs,
            "temporal_lead_lag_pairs": report.stages.associate.temporal_lead_lag_pairs,
            "xterm_rows_written": xterm_rows,
            "temporal_xterm_rows_written": temporal_rows,
            "panel_sufficiency": report.bits.panel_sufficiency,
            "kernel_recall": report.kernel.recall,
            "kernel_size": report.kernel.kernel_size,
            "grounding_gap_count": report.kernel.grounding_gaps.len(),
            "capabilities": report.composed_capabilities,
            "bits_row_bytes": bits_raw.len(),
            "kernel_row_bytes": kernel_raw.len(),
            "proposal_row_bytes": proposal_raw.len(),
            "final_row_bytes": final_raw.len(),
            "bits_row_blake3": blake3::hash(&bits_raw).to_hex().to_string(),
            "kernel_row_blake3": blake3::hash(&kernel_raw).to_hex().to_string(),
            "proposal_row_blake3": blake3::hash(&proposal_raw).to_hex().to_string(),
            "final_row_blake3": blake3::hash(&final_raw).to_hex().to_string()
        },
        "edge_cases": {
            "empty_corpus": empty_edge,
            "insufficient_lenses": insufficient_lenses_edge,
            "low_signal": low_signal_edge
        }
    });
    let artifact_bytes = serde_json::to_vec_pretty(&artifact).expect("serialize issue1424 FSV");
    fs::write(&artifact_path, artifact_bytes).expect("write issue1424 FSV artifact");
    let artifact_readback = GetArtifactReadback::read(&artifact_path);
    println!(
        "ISSUE1424_ARTIFACT path={} bytes={} sha256={}",
        artifact_path.display(),
        artifact_readback.bytes,
        artifact_readback.sha256
    );

    if !fsv.keep {
        fs::remove_dir_all(&fsv.case_dir).ok();
        fs::remove_file(&artifact_path).ok();
    }
}

#[test]
fn hybrid_fusion_roundtrip_from_durable_state() {
    let fsv = FsvPaths::new();
    let artifact_path = fsv
        .artifact_path
        .with_file_name("issue1423_hybrid_fusion_fsv_readback.json");
    let evidence_dir = fsv.case_dir.join("hybrid-fusion-vault");
    let vault = durable_vault(&evidence_dir, vault_id());
    let panel = panel_hybrid_active();
    let anchor = AnchorKind::Label(KNOWN_PAIR_ANCHOR.to_string());
    let label = "label:metformin_type_2_diabetes";

    let before = cf_counts(&vault);
    println!("ISSUE1423_BEFORE {before}");
    assert_eq!(scan_count(&vault, ColumnFamily::Base), 0);
    let ids = vault
        .put_batch(planted_hybrid_fusion_corpus(vault_id()))
        .expect("persist hybrid planted corpus");
    vault.flush().expect("flush hybrid planted corpus");
    assert_eq!(ids.len(), 100);
    assert_eq!(scan_count(&vault, ColumnFamily::Base), 100);

    let docs = load_docs(&vault).expect("load hybrid durable docs");
    assert_eq!(docs.len(), 100);
    let mismatch_cx = CxId::from_bytes([HYBRID_MISMATCH_SEED; 16]);
    let mismatch_doc = docs.get(&mismatch_cx).expect("planted mismatch row");
    assert_eq!(
        mismatch_doc.metadata_value("structured_role"),
        Some("healer")
    );
    assert_eq!(mismatch_doc.metadata_value("lore_role"), Some("scout"));

    let report =
        hybrid_fusion::calculate(&panel, &docs, &anchor, label, &hybrid_fusion_key(label), 10)
            .expect("hybrid fusion happy path should recover planted structured/text signal");
    assert_eq!(report.schema, "calyx.hybrid_fusion.v1");
    assert_eq!(report.issue, 1423);
    assert_eq!(report.slot_span.structured_slots, vec![0]);
    assert_eq!(report.slot_span.embedding_slots, vec![1]);
    assert_eq!(report.slot_span.structured_materialized, 100);
    assert_eq!(report.slot_span.embedding_materialized, 100);
    assert!(report.slot_span.structured_bits > 0.0);
    assert!(report.slot_span.embedding_bits > 0.0);
    assert_eq!(report.fusion.fused_hits.len(), 10);
    assert!(report.fusion.fused_hits[0].anchored);
    assert_eq!(report.cross_terms.xterm_rows, 100);
    assert_eq!(report.cross_terms.mismatches.len(), 1);
    assert_eq!(
        report.cross_terms.mismatches[0].cx_id,
        mismatch_cx.to_string()
    );
    assert_close_f32(report.kernel.recall, 1.0);
    assert!(report.kernel.grounding_gaps.is_empty());

    let structured = panel
        .slots
        .iter()
        .filter(|slot| slot.modality == Modality::Structured)
        .collect::<Vec<_>>();
    let embedding = panel
        .slots
        .iter()
        .filter(|slot| slot.modality != Modality::Structured)
        .collect::<Vec<_>>();
    let xterm_rows = hybrid_fusion::build_hybrid_xterm_rows(&docs, &structured, &embedding)
        .expect("build hybrid XTerm rows");
    assert_eq!(xterm_rows.rows.len(), report.cross_terms.xterm_rows);
    assert_eq!(xterm_rows.mismatches, report.cross_terms.mismatches);
    hybrid_fusion::write_and_verify_xterm_rows(&vault, &xterm_rows.rows)
        .expect("write and verify hybrid XTerm rows");

    let bits_key = bits_report_key(label);
    let bits_raw = hybrid_fusion::write_and_verify_json_row(
        &vault,
        ColumnFamily::AnnealReport,
        bits_key.clone(),
        &report.bits,
    )
    .expect("write and verify hybrid bits row");
    let bits_readback: BitsOut = read_json_row(&vault, ColumnFamily::AnnealReport, &bits_key)
        .unwrap()
        .expect("hybrid bits JSON readback");
    assert_eq!(bits_readback, report.bits);

    let kernel_key = kernel_key(Some(label));
    let kernel_raw = hybrid_fusion::write_and_verify_json_row(
        &vault,
        ColumnFamily::Kernel,
        kernel_key.clone(),
        &report.kernel,
    )
    .expect("write and verify hybrid kernel row");
    let kernel_readback: KernelOut = read_json_row(&vault, ColumnFamily::Kernel, &kernel_key)
        .unwrap()
        .expect("hybrid kernel JSON readback");
    assert_eq!(kernel_readback, report.kernel);

    let final_key = hybrid_fusion_key(label);
    let final_raw = hybrid_fusion::write_and_verify_json_row(
        &vault,
        ColumnFamily::AnnealReport,
        final_key.clone(),
        &report,
    )
    .expect("write and verify final hybrid report row");
    let final_readback: HybridFusionOut =
        read_json_row(&vault, ColumnFamily::AnnealReport, &final_key)
            .unwrap()
            .expect("hybrid report JSON readback");
    assert_eq!(final_readback, report);

    let after = cf_counts(&vault);
    println!("ISSUE1423_AFTER {after}");
    assert_eq!(after["base_rows"], json!(100));
    assert_eq!(after["assay_rows"], json!(0));
    assert_eq!(after["kernel_rows"], json!(1));
    assert_eq!(after["anneal_report_rows"], json!(2));
    assert_eq!(after["xterm_rows"], json!(100));

    let empty_edge = hybrid_fusion_empty_edge(&fsv.case_dir);
    let no_structured_edge = hybrid_fusion_no_structured_edge(&vault, &docs, &anchor);
    let no_embedding_edge = hybrid_fusion_no_embedding_edge(&vault, &docs, &anchor);

    let artifact = json!({
        "schema": "calyx-issue1423-hybrid-fusion-fsv-v1",
        "source_of_truth": "Aster Base, AnnealReport, Kernel, and XTerm column families",
        "known_pair": {
            "drug": "metformin",
            "disease": "type_2_diabetes",
            "source_url": MEDLINEPLUS_URL,
            "anchor": label
        },
        "happy_path": {
            "vault_dir": evidence_dir.display().to_string(),
            "before": before,
            "after": after,
            "structured_slots": report.slot_span.structured_slots,
            "embedding_slots": report.slot_span.embedding_slots,
            "structured_materialized": report.slot_span.structured_materialized,
            "embedding_materialized": report.slot_span.embedding_materialized,
            "structured_bits": report.slot_span.structured_bits,
            "embedding_bits": report.slot_span.embedding_bits,
            "rrf_top_k": report.fusion.top_k,
            "rrf_top_hit": report.fusion.fused_hits[0],
            "xterm_rows_written": xterm_rows.rows.len(),
            "mismatch_count": report.cross_terms.mismatches.len(),
            "mismatch": report.cross_terms.mismatches[0],
            "kernel_recall": report.kernel.recall,
            "kernel_size": report.kernel.kernel_size,
            "bits_row_bytes": bits_raw.len(),
            "kernel_row_bytes": kernel_raw.len(),
            "final_row_bytes": final_raw.len(),
            "bits_row_blake3": blake3::hash(&bits_raw).to_hex().to_string(),
            "kernel_row_blake3": blake3::hash(&kernel_raw).to_hex().to_string(),
            "final_row_blake3": blake3::hash(&final_raw).to_hex().to_string()
        },
        "edge_cases": {
            "empty_corpus": empty_edge,
            "no_structured_slot": no_structured_edge,
            "no_embedding_slot": no_embedding_edge
        }
    });
    let artifact_bytes = serde_json::to_vec_pretty(&artifact).expect("serialize issue1423 FSV");
    fs::write(&artifact_path, artifact_bytes).expect("write issue1423 FSV artifact");
    let artifact_readback = GetArtifactReadback::read(&artifact_path);
    println!(
        "ISSUE1423_ARTIFACT path={} bytes={} sha256={}",
        artifact_path.display(),
        artifact_readback.bytes,
        artifact_readback.sha256
    );

    if !fsv.keep {
        fs::remove_dir_all(&fsv.case_dir).ok();
        fs::remove_file(&artifact_path).ok();
    }
}

#[test]
fn ashen_reach_e2e_acceptance_roundtrip_from_durable_state() {
    let fsv = FsvPaths::new();
    let artifact_path = fsv
        .artifact_path
        .with_file_name("issue1422_ashen_reach_e2e_fsv_readback.json");
    let evidence_dir = fsv.case_dir.join("ashen-reach-e2e-vault");
    let vault = durable_vault(&evidence_dir, vault_id());
    let panel = panel_ten_active();
    let anchor = AnchorKind::Label(KNOWN_PAIR_ANCHOR.to_string());
    let label = "label:metformin_type_2_diabetes";

    let source_bytes = ashen_reach_readme_bytes();
    validate_ashen_reach_source(&source_bytes).expect("README contains real Ashen Reach source");
    let source_sha256 = sha256_hex(&source_bytes);

    let before = cf_counts(&vault);
    println!("ISSUE1422_BEFORE {before}");
    assert_eq!(scan_count(&vault, ColumnFamily::Base), 0);
    let ids = vault
        .put_batch(planted_ashen_reach_acceptance_corpus(
            vault_id(),
            &source_sha256,
        ))
        .expect("ingest Ashen Reach acceptance corpus into Aster");
    vault.flush().expect("flush Ashen Reach acceptance corpus");
    assert_eq!(ids.len(), 100);
    assert_eq!(scan_count(&vault, ColumnFamily::Base), 100);

    let docs = load_docs(&vault).expect("load Ashen Reach durable docs");
    assert_eq!(docs.len(), 100);
    let source_row = docs
        .values()
        .find(|cx| cx.metadata_value("zone") == Some("The Ashen Reach"))
        .expect("Ashen Reach source row is present");
    assert_eq!(
        source_row.metadata_value("source_sha256"),
        Some(source_sha256.as_str())
    );

    let kernel_first_report =
        kernel_first::calculate(&panel, &docs, &anchor, label, &kernel_first_key(label))
            .expect("kernel-first acceptance stage should compose");
    assert_eq!(kernel_first_report.stages.decompose.active_lenses, 10);
    assert_eq!(kernel_first_report.stages.associate.xterm_rows, 4500);
    assert_close_f32(kernel_first_report.kernel.recall, 1.0);

    let xterm_rows = kernel_first::write_and_verify_xterm_rows(&vault, &panel, &docs)
        .expect("write and verify acceptance XTerm rows");
    assert_eq!(xterm_rows, 4500);
    let temporal_rows = kernel_first::write_and_verify_temporal_rows(&vault, &docs)
        .expect("write and verify acceptance TemporalXTerm rows");
    assert_eq!(temporal_rows, 99);

    let bits_key = bits_report_key(label);
    let bits_report = bits::calculate(&panel, &docs, &anchor, label, true, &bits_key)
        .expect("Ashen Reach bits should recover anchored slice");
    assert_close_f64(bits_report.panel_sufficiency, 1.0);
    let bits_raw = write_json_row(
        &vault,
        ColumnFamily::AnnealReport,
        bits_key.clone(),
        &bits_report,
    )
    .unwrap();
    let bits_readback: BitsOut = read_json_row(&vault, ColumnFamily::AnnealReport, &bits_key)
        .unwrap()
        .expect("Ashen Reach bits JSON readback");
    assert_eq!(bits_readback, bits_report);

    let kernel_key = kernel_key(Some(label));
    let kernel_report =
        kernel::calculate(&docs, Some(&anchor)).expect("Ashen Reach kernel should ground");
    assert_close_f32(kernel_report.recall, 1.0);
    let kernel_raw = write_json_row(
        &vault,
        ColumnFamily::Kernel,
        kernel_key.clone(),
        &kernel_report,
    )
    .unwrap();
    let kernel_readback: KernelOut = read_json_row(&vault, ColumnFamily::Kernel, &kernel_key)
        .unwrap()
        .expect("Ashen Reach kernel JSON readback");
    assert_eq!(kernel_readback, kernel_report);

    let oracle_slot_bits = (0..10).map(|slot| (slot, 0.11_f32)).collect::<Vec<_>>();
    put_oracle_evidence(&vault, &panel, 1.05, 1.0, &oracle_slot_bits);
    let oracle_bound = check_sufficiency(
        &vault,
        &panel,
        DomainId::from(DOMAIN),
        &FixedClock::new(1_785_500_999),
    )
    .expect("oracle sufficiency should pass for planted Ashen Reach evidence");
    assert!(oracle_bound.sufficient);

    let lowered_payload = json!({
        "schema": "calyx-issue1422-lowered-deterministic-v1",
        "source_sha256": source_sha256,
        "anchor": label,
        "base_rows": scan_count(&vault, ColumnFamily::Base),
        "xterm_rows": scan_count(&vault, ColumnFamily::XTerm),
        "temporal_xterm_rows": scan_count(&vault, ColumnFamily::TemporalXTerm),
        "bits_panel_sufficiency": bits_report.panel_sufficiency,
        "kernel_recall": kernel_report.recall,
        "kernel_size": kernel_report.kernel_size,
        "oracle_sufficient": oracle_bound.sufficient,
        "lowered_values": {
            "game": "Ashen Reach",
            "zone": "The Ashen Reach",
            "mechanic": "legendary relic pressure",
            "deterministic_decision": "ship_acceptance_slice"
        }
    });
    let lowered_payload_bytes =
        serde_json::to_vec(&lowered_payload).expect("serialize lowered payload");
    let lowered_blake3 = blake3::hash(&lowered_payload_bytes).to_hex().to_string();
    let lowered_row = json!({
        "payload": lowered_payload,
        "payload_blake3": lowered_blake3
    });
    let lowered_key = acceptance_key("lowered");
    let lowered_raw = write_json_row(
        &vault,
        ColumnFamily::AnnealReport,
        lowered_key.clone(),
        &lowered_row,
    )
    .expect("write lowered deterministic row");
    let lowered_readback: serde_json::Value =
        read_json_row(&vault, ColumnFamily::AnnealReport, &lowered_key)
            .unwrap()
            .expect("lowered deterministic JSON readback");
    assert_eq!(lowered_readback, lowered_row);

    let acceptance_report = json!({
        "schema": "calyx-issue1422-ashen-reach-e2e-acceptance-v1",
        "source_of_truth": "Aster Base, XTerm, TemporalXTerm, Assay, Kernel, Ledger, and AnnealReport CF rows",
        "source_sha256": source_sha256,
        "pipeline": ["ingest", "loom", "assay_bits", "kernel", "oracle", "lowering_valve"],
        "observed": {
            "base_rows": scan_count(&vault, ColumnFamily::Base),
            "xterm_rows": scan_count(&vault, ColumnFamily::XTerm),
            "temporal_xterm_rows": scan_count(&vault, ColumnFamily::TemporalXTerm),
            "assay_rows": scan_count(&vault, ColumnFamily::Assay),
            "kernel_rows": scan_count(&vault, ColumnFamily::Kernel),
            "anneal_report_rows": scan_count(&vault, ColumnFamily::AnnealReport),
            "ledger_rows": scan_count(&vault, ColumnFamily::Ledger)
        },
        "bits": {
            "panel_sufficiency": bits_report.panel_sufficiency,
            "row_blake3": blake3::hash(&bits_raw).to_hex().to_string()
        },
        "kernel": {
            "recall": kernel_report.recall,
            "kernel_size": kernel_report.kernel_size,
            "row_blake3": blake3::hash(&kernel_raw).to_hex().to_string()
        },
        "oracle": {
            "sufficient": oracle_bound.sufficient,
            "i_panel_oracle": oracle_bound.i_panel_oracle,
            "dpi_ceiling": oracle_bound.dpi_ceiling
        },
        "lowered": {
            "key_hex": hex_bytes(&lowered_key),
            "payload_blake3": lowered_blake3,
            "row_blake3": blake3::hash(&lowered_raw).to_hex().to_string()
        }
    });
    let report_key = acceptance_key("report");
    let report_raw = write_json_row(
        &vault,
        ColumnFamily::AnnealReport,
        report_key.clone(),
        &acceptance_report,
    )
    .expect("write acceptance report row");
    let report_readback: serde_json::Value =
        read_json_row(&vault, ColumnFamily::AnnealReport, &report_key)
            .unwrap()
            .expect("acceptance report JSON readback");
    assert_eq!(report_readback, acceptance_report);

    let after = cf_counts(&vault);
    println!("ISSUE1422_AFTER {after}");
    assert_eq!(after["base_rows"], json!(100));
    assert_eq!(after["xterm_rows"], json!(4500));
    assert_eq!(after["temporal_xterm_rows"], json!(99));
    assert_eq!(after["assay_rows"], json!(12));
    assert_eq!(after["kernel_rows"], json!(1));
    assert_eq!(after["anneal_report_rows"], json!(3));
    assert_eq!(after["ledger_rows"], json!(1));

    let source_edge = acceptance_missing_source_edge(&fsv.case_dir);
    let lens_edge = acceptance_insufficient_lenses_edge(&fsv.case_dir, &source_sha256);
    let oracle_edge = acceptance_oracle_insufficient_edge(&fsv.case_dir, &source_sha256);

    let artifact = json!({
        "schema": "calyx-issue1422-ashen-reach-e2e-fsv-v1",
        "source_of_truth": "Aster Base, XTerm, TemporalXTerm, Assay, Kernel, Ledger, and AnnealReport column families",
        "source": {
            "path": "README.md",
            "sha256": source_sha256,
            "contains": ["Ashen Reach", "legendary relics", "The Ashen Reach"]
        },
        "happy_path": {
            "vault_dir": evidence_dir.display().to_string(),
            "before": before,
            "after": after,
            "ids_written": ids.len(),
            "xterm_rows_written": xterm_rows,
            "temporal_xterm_rows_written": temporal_rows,
            "bits_row_bytes": bits_raw.len(),
            "kernel_row_bytes": kernel_raw.len(),
            "lowered_row_bytes": lowered_raw.len(),
            "report_row_bytes": report_raw.len(),
            "lowered_payload_blake3": lowered_blake3,
            "oracle_sufficient": oracle_bound.sufficient
        },
        "edge_cases": {
            "missing_source": source_edge,
            "insufficient_lenses": lens_edge,
            "oracle_insufficient": oracle_edge
        }
    });
    let artifact_bytes = serde_json::to_vec_pretty(&artifact).expect("serialize issue1422 FSV");
    fs::write(&artifact_path, artifact_bytes).expect("write issue1422 FSV artifact");
    let artifact_readback = GetArtifactReadback::read(&artifact_path);
    println!(
        "ISSUE1422_ARTIFACT path={} bytes={} sha256={}",
        artifact_path.display(),
        artifact_readback.bytes,
        artifact_readback.sha256
    );

    if !fsv.keep {
        fs::remove_dir_all(&fsv.case_dir).ok();
        fs::remove_file(&artifact_path).ok();
    }
}

fn insufficient_sample_edge(root: &Path) -> serde_json::Value {
    let dir = root.join("insufficient-samples-vault");
    let vault = durable_vault(&dir, vault_id());
    let anchor = AnchorKind::Label(KNOWN_PAIR_ANCHOR.to_string());
    vault
        .put_batch(planted_known_pair_corpus(vault_id()).into_iter().take(10))
        .expect("persist insufficient-sample corpus");
    vault.flush().expect("flush insufficient edge");
    let docs = load_docs(&vault).expect("load insufficient edge docs");
    let before = scan_count(&vault, ColumnFamily::Assay);
    let err = bits::calculate(
        &panel_two_active(),
        &docs,
        &anchor,
        "label:metformin_type_2_diabetes",
        false,
        b"bits\0insufficient",
    )
    .expect_err("under-50 planted outcomes must fail closed");
    let after = scan_count(&vault, ColumnFamily::Assay);
    assert_eq!(err.code(), "CALYX_ASSAY_INSUFFICIENT_SAMPLES");
    assert_eq!(before, after);
    json!({
        "base_rows": scan_count(&vault, ColumnFamily::Base),
        "assay_rows_before": before,
        "assay_rows_after": after,
        "code": err.code()
    })
}

fn kernel_first_empty_edge(root: &Path) -> serde_json::Value {
    let dir = root.join("kernel-first-empty-vault");
    let vault = durable_vault(&dir, vault_id());
    let before = cf_counts(&vault);
    let err = kernel_first::calculate(
        &panel_ten_active(),
        &BTreeMap::new(),
        &AnchorKind::Label(KNOWN_PAIR_ANCHOR.to_string()),
        "label:metformin_type_2_diabetes",
        &kernel_first_key("label:metformin_type_2_diabetes"),
    )
    .expect_err("empty kernel-first corpus must fail closed");
    let after = cf_counts(&vault);
    assert_eq!(err.code(), "CALYX_KERNEL_FIRST_EMPTY_CORPUS");
    assert_eq!(before, after);
    println!("ISSUE1424_EDGE empty before={before} after={after}");
    json!({
        "before": before,
        "after": after,
        "code": err.code()
    })
}

fn kernel_first_insufficient_lenses_edge(
    vault: &calyx_aster::vault::AsterVault,
    docs: &BTreeMap<CxId, calyx_core::Constellation>,
    anchor: &AnchorKind,
) -> serde_json::Value {
    let before = cf_counts(vault);
    let err = kernel_first::calculate(
        &panel_two_active(),
        docs,
        anchor,
        "label:metformin_type_2_diabetes",
        &kernel_first_key("label:metformin_type_2_diabetes"),
    )
    .expect_err("kernel-first must reject panels below ten active lenses");
    let after = cf_counts(vault);
    assert_eq!(err.code(), "CALYX_KERNEL_FIRST_INSUFFICIENT_LENSES");
    assert_eq!(before, after);
    println!("ISSUE1424_EDGE insufficient_lenses before={before} after={after}");
    json!({
        "before": before,
        "after": after,
        "code": err.code()
    })
}

fn kernel_first_low_signal_edge(root: &Path) -> serde_json::Value {
    let dir = root.join("kernel-first-low-signal-vault");
    let vault = durable_vault(&dir, vault_id());
    let mut corpus = planted_known_pair_corpus_ten_lenses(vault_id());
    for cx in &mut corpus {
        for slot in cx.slots.values_mut() {
            *slot = SlotVector::Dense {
                dim: 2,
                data: vec![1.0, 0.0],
            };
        }
    }
    vault
        .put_batch(corpus)
        .expect("persist low-signal kernel-first corpus");
    vault.flush().expect("flush low-signal corpus");
    let docs = load_docs(&vault).expect("load low-signal docs");
    let before = cf_counts(&vault);
    let err = kernel_first::calculate(
        &panel_ten_active(),
        &docs,
        &AnchorKind::Label(KNOWN_PAIR_ANCHOR.to_string()),
        "label:metformin_type_2_diabetes",
        &kernel_first_key("label:metformin_type_2_diabetes"),
    )
    .expect_err("kernel-first must reject all-low-signal panels");
    let after = cf_counts(&vault);
    assert_eq!(err.code(), "CALYX_ASSAY_LOW_SIGNAL");
    assert_eq!(before, after);
    println!("ISSUE1424_EDGE low_signal before={before} after={after}");
    json!({
        "before": before,
        "after": after,
        "code": err.code()
    })
}

fn hybrid_fusion_empty_edge(root: &Path) -> serde_json::Value {
    let dir = root.join("hybrid-fusion-empty-vault");
    let vault = durable_vault(&dir, vault_id());
    let before = cf_counts(&vault);
    let err = hybrid_fusion::calculate(
        &panel_hybrid_active(),
        &BTreeMap::new(),
        &AnchorKind::Label(KNOWN_PAIR_ANCHOR.to_string()),
        "label:metformin_type_2_diabetes",
        &hybrid_fusion_key("label:metformin_type_2_diabetes"),
        10,
    )
    .expect_err("empty hybrid fusion corpus must fail closed");
    let after = cf_counts(&vault);
    assert_eq!(err.code(), "CALYX_HYBRID_FUSION_EMPTY_CORPUS");
    assert_eq!(before, after);
    println!("ISSUE1423_EDGE empty before={before} after={after}");
    json!({
        "before": before,
        "after": after,
        "code": err.code()
    })
}

fn hybrid_fusion_no_structured_edge(
    vault: &calyx_aster::vault::AsterVault,
    docs: &BTreeMap<CxId, calyx_core::Constellation>,
    anchor: &AnchorKind,
) -> serde_json::Value {
    let before = cf_counts(vault);
    let panel = Panel {
        slots: vec![slot_with_modality(1, Modality::Text)],
        ..panel_hybrid_active()
    };
    let err = hybrid_fusion::calculate(
        &panel,
        docs,
        anchor,
        "label:metformin_type_2_diabetes",
        &hybrid_fusion_key("label:metformin_type_2_diabetes"),
        10,
    )
    .expect_err("hybrid fusion must reject panels with no structured slot");
    let after = cf_counts(vault);
    assert_eq!(err.code(), "CALYX_HYBRID_FUSION_NO_STRUCTURED_SLOTS");
    assert_eq!(before, after);
    println!("ISSUE1423_EDGE no_structured before={before} after={after}");
    json!({
        "before": before,
        "after": after,
        "code": err.code()
    })
}

fn hybrid_fusion_no_embedding_edge(
    vault: &calyx_aster::vault::AsterVault,
    docs: &BTreeMap<CxId, calyx_core::Constellation>,
    anchor: &AnchorKind,
) -> serde_json::Value {
    let before = cf_counts(vault);
    let panel = Panel {
        slots: vec![slot_with_modality(0, Modality::Structured)],
        ..panel_hybrid_active()
    };
    let err = hybrid_fusion::calculate(
        &panel,
        docs,
        anchor,
        "label:metformin_type_2_diabetes",
        &hybrid_fusion_key("label:metformin_type_2_diabetes"),
        10,
    )
    .expect_err("hybrid fusion must reject panels with no embedding slot");
    let after = cf_counts(vault);
    assert_eq!(err.code(), "CALYX_HYBRID_FUSION_NO_EMBEDDING_SLOTS");
    assert_eq!(before, after);
    println!("ISSUE1423_EDGE no_embedding before={before} after={after}");
    json!({
        "before": before,
        "after": after,
        "code": err.code()
    })
}

fn acceptance_missing_source_edge(root: &Path) -> serde_json::Value {
    let dir = root.join("acceptance-missing-source-vault");
    let vault = durable_vault(&dir, vault_id());
    let before = cf_counts(&vault);
    let err = validate_ashen_reach_source(b"control source without the target game").unwrap_err();
    let after = cf_counts(&vault);
    assert_eq!(before, after);
    println!("ISSUE1422_EDGE missing_source before={before} after={after}");
    json!({
        "before": before,
        "after": after,
        "code": err
    })
}

fn acceptance_insufficient_lenses_edge(root: &Path, source_sha256: &str) -> serde_json::Value {
    let dir = root.join("acceptance-insufficient-lenses-vault");
    let vault = durable_vault(&dir, vault_id());
    vault
        .put_batch(planted_ashen_reach_acceptance_corpus(
            vault_id(),
            source_sha256,
        ))
        .expect("persist insufficient-lens acceptance corpus");
    vault.flush().expect("flush insufficient-lens corpus");
    let docs = load_docs(&vault).expect("load insufficient-lens docs");
    let before = cf_counts(&vault);
    let err = kernel_first::calculate(
        &panel_two_active(),
        &docs,
        &AnchorKind::Label(KNOWN_PAIR_ANCHOR.to_string()),
        "label:metformin_type_2_diabetes",
        &kernel_first_key("label:metformin_type_2_diabetes"),
    )
    .expect_err("acceptance must reject panels below ten active lenses");
    let after = cf_counts(&vault);
    assert_eq!(err.code(), "CALYX_KERNEL_FIRST_INSUFFICIENT_LENSES");
    assert_eq!(before, after);
    println!("ISSUE1422_EDGE insufficient_lenses before={before} after={after}");
    json!({
        "before": before,
        "after": after,
        "code": err.code()
    })
}

fn acceptance_oracle_insufficient_edge(root: &Path, source_sha256: &str) -> serde_json::Value {
    let dir = root.join("acceptance-oracle-insufficient-vault");
    let vault = durable_vault(&dir, vault_id());
    let panel = panel_ten_active();
    vault
        .put_batch(planted_ashen_reach_acceptance_corpus(
            vault_id(),
            source_sha256,
        ))
        .expect("persist oracle-insufficient acceptance corpus");
    vault.flush().expect("flush oracle-insufficient corpus");
    let low_slot_bits = (0..10).map(|slot| (slot, 0.01_f32)).collect::<Vec<_>>();
    put_oracle_evidence(&vault, &panel, 0.46, 1.0, &low_slot_bits);
    let before = cf_counts(&vault);
    let err = check_sufficiency(
        &vault,
        &panel,
        DomainId::from(DOMAIN),
        &FixedClock::new(1_785_501_111),
    )
    .expect_err("acceptance must reject insufficient oracle evidence");
    let after = cf_counts(&vault);
    assert_eq!(err.code(), CALYX_ORACLE_INSUFFICIENT);
    assert_eq!(before, after);
    println!("ISSUE1422_EDGE oracle_insufficient before={before} after={after}");
    json!({
        "before": before,
        "after": after,
        "code": err.code()
    })
}

fn cf_counts(vault: &calyx_aster::vault::AsterVault) -> serde_json::Value {
    json!({
        "base_rows": scan_count(vault, ColumnFamily::Base),
        "assay_rows": scan_count(vault, ColumnFamily::Assay),
        "kernel_rows": scan_count(vault, ColumnFamily::Kernel),
        "anneal_operator_rows": scan_count(vault, ColumnFamily::AnnealOperators),
        "anneal_report_rows": scan_count(vault, ColumnFamily::AnnealReport),
        "kv_rows": scan_count(vault, ColumnFamily::Kv),
        "ledger_rows": scan_count(vault, ColumnFamily::Ledger),
        "xterm_rows": scan_count(vault, ColumnFamily::XTerm),
        "temporal_xterm_rows": scan_count(vault, ColumnFamily::TemporalXTerm)
    })
}

fn validate_ashen_reach_source(bytes: &[u8]) -> Result<(), &'static str> {
    let text = std::str::from_utf8(bytes).map_err(|_| "CALYX_ACCEPTANCE_SOURCE_UTF8")?;
    if text.contains("Ashen Reach") && text.contains("legendary relics") {
        Ok(())
    } else {
        Err("CALYX_ACCEPTANCE_SOURCE_MISSING_ASHEN_REACH")
    }
}

fn acceptance_key(kind: &str) -> Vec<u8> {
    let mut key = Vec::with_capacity("acceptance".len() + 1 + kind.len());
    key.extend_from_slice(b"acceptance");
    key.push(0);
    key.extend_from_slice(kind.as_bytes());
    key
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

struct GetArtifactReadback {
    bytes: usize,
    sha256: String,
}

impl GetArtifactReadback {
    fn read(path: &Path) -> Self {
        let bytes = fs::read(path).expect("read persisted FSV artifact");
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        Self {
            bytes: bytes.len(),
            sha256: format!("{:x}", hasher.finalize()),
        }
    }
}

fn ungrounded_kernel_edge(root: &Path) -> serde_json::Value {
    let dir = root.join("ungrounded-kernel-vault");
    let vault = durable_vault(&dir, vault_id());
    vault
        .put_batch(ungrounded_corpus(vault_id()))
        .expect("persist ungrounded corpus");
    vault.flush().expect("flush ungrounded edge");
    let docs = load_docs(&vault).expect("load ungrounded docs");
    let before = scan_count(&vault, ColumnFamily::Kernel);
    let err = kernel::calculate(&docs, Some(&AnchorKind::TestPass))
        .expect_err("kernel with no anchors must fail closed");
    let after = scan_count(&vault, ColumnFamily::Kernel);
    assert_eq!(err.code(), "CALYX_KERNEL_UNGROUNDED");
    assert_eq!(before, after);
    json!({
        "base_rows": scan_count(&vault, ColumnFamily::Base),
        "kernel_rows_before": before,
        "kernel_rows_after": after,
        "code": err.code()
    })
}

fn loom_agreement_roundtrip(root: &Path) -> serde_json::Value {
    let dir = root.join("loom-xterm-cf");
    fs::create_dir_all(&dir).expect("create loom CF dir");
    let mut store = LoomStore::new(8);
    let mut slots = BTreeMap::new();
    slots.insert(SlotId::new(0), vec![1.0, 0.0, 0.0]);
    slots.insert(SlotId::new(1), vec![1.0, 0.0, 0.0]);
    let direct_agreement = agreement_scalar(&slots[&SlotId::new(0)], &slots[&SlotId::new(1)])
        .expect("identical vectors should have agreement");
    assert_close_f32(direct_agreement, 1.0);
    assert_eq!(
        store
            .weave(CxId::from_bytes([77; 16]), &slots)
            .expect("weave agreement xterm"),
        1
    );
    let mut router = CfRouter::open(&dir, 1024).expect("open loom CF");
    assert_eq!(
        store
            .persist_xterms_to_aster(&mut router)
            .expect("persist xterm CF"),
        1
    );
    drop(router);
    let reopened = CfRouter::open(&dir, 1024).expect("reopen loom CF");
    let loaded = LoomStore::load_xterms_from_aster(&reopened, 8).expect("load xterm CF");
    let rows = loaded.xterm_rows();
    assert_eq!(rows.len(), 1);
    let CrossTermValue::Scalar(persisted) = rows[0].value.clone() else {
        panic!("agreement xterm must persist a scalar");
    };
    assert_close_f32(persisted, 1.0);
    let graph = loaded.agreement_graph().unwrap();
    assert_eq!(graph.len(), 1);
    assert_close_f32(graph[0].raw_mean_agreement, 1.0);
    json!({
        "xterm_rows_readback": rows.len(),
        "direct_agreement": direct_agreement,
        "persisted_agreement": persisted,
        "agreement_weight": graph[0].agreement_weight,
        "graph_n": graph[0].n
    })
}

fn oracle_gate_roundtrip(root: &Path, panel: &Panel) -> serde_json::Value {
    let sufficient_dir = root.join("oracle-sufficient-vault");
    let sufficient_vault = durable_vault(&sufficient_dir, vault_id());
    put_oracle_evidence(&sufficient_vault, panel, 1.05, 1.0, &[(0, 0.50), (1, 0.55)]);
    let sufficient_rows = AssayStore::load_from_vault(&sufficient_vault)
        .expect("load sufficient assay rows")
        .len();
    let sufficient = check_sufficiency(
        &sufficient_vault,
        panel,
        DomainId::from(DOMAIN),
        &FixedClock::new(41),
    )
    .expect("planted sufficient gate should pass");
    assert!(sufficient.sufficient);

    let insufficient_dir = root.join("oracle-insufficient-vault");
    let insufficient_vault = durable_vault(&insufficient_dir, vault_id());
    put_oracle_evidence(
        &insufficient_vault,
        panel,
        0.46,
        1.0,
        &[(0, 0.04), (1, 0.42)],
    );
    let insufficient_rows = AssayStore::load_from_vault(&insufficient_vault)
        .expect("load insufficient assay rows")
        .len();
    let err = check_sufficiency(
        &insufficient_vault,
        panel,
        DomainId::from(DOMAIN),
        &FixedClock::new(51),
    )
    .expect_err("planted insufficient gate should refuse");
    assert_eq!(err.code(), CALYX_ORACLE_INSUFFICIENT);
    let OracleError::Insufficient { bound } = err else {
        panic!("expected insufficient bound");
    };
    assert!(!bound.sufficient);
    assert!(!bound.per_sensor_deficit.is_empty());

    json!({
        "sufficient": {
            "assay_rows_readback": sufficient_rows,
            "I_panel_oracle": sufficient.i_panel_oracle,
            "dpi_ceiling": sufficient.dpi_ceiling,
            "sufficient": sufficient.sufficient,
            "per_sensor_deficit_count": sufficient.per_sensor_deficit.len()
        },
        "insufficient": {
            "assay_rows_readback": insufficient_rows,
            "code": CALYX_ORACLE_INSUFFICIENT,
            "I_panel_oracle": bound.i_panel_oracle,
            "dpi_ceiling": bound.dpi_ceiling,
            "sufficient": bound.sufficient,
            "per_sensor_deficit_count": bound.per_sensor_deficit.len()
        }
    })
}
