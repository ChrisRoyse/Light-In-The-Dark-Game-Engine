use std::collections::BTreeMap;

use calyx_assay::{EnsembleConfig, EnsembleLensInput, MIN_ASSAY_SAMPLES, ensemble_card};
use calyx_core::{SlotId, SlotVector, SparseEntry};
use serde_json::json;

use crate::{
    calyx_content::{
        EngineCalyxContentError, EngineContentA37AdmissionRef, EngineContentA37InputReport,
        EngineContentA37MultiAnchorConfig, EngineContentKind,
        build_engine_content_a37_admission_report, read_engine_content_assay,
        store_engine_content_assay, store_engine_content_assay_with_a37_admission,
    },
    calyx_content_a37_admission::{
        EngineContentA37AdmissionReport, EngineContentA37LensEvidence,
        EngineContentA37TargetLensValue, EngineContentA37TargetSummary,
        write_engine_content_a37_admission,
    },
    calyx_content_tests::{content, fixture_content_store, unique_vault_dir},
    calyx_content_vectors::compact_non_dense_vectors_for_content_row,
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
};

#[test]
fn content_assay_consumes_exact_db_admission_for_sparse_multi_roster() {
    let (database, readbacks, labels, sparse_slot, multi_slot, vault_dir) =
        non_dense_roster_fixture("assay-non-dense-roster");
    match store_engine_content_assay(
        &database,
        "issue1479-exact-non-dense-without-admission",
        &readbacks,
        &labels,
    ) {
        Err(EngineCalyxContentError::Measurement { phase, reason }) => {
            assert_eq!(phase, "a37_gate");
            assert!(reason.contains("status=diagnostic_only"));
            assert!(reason.contains("no_collapse_pass=false"));
        }
        other => panic!("expected single-card A37 refusal before admission, got {other:?}"),
    }

    let admission_ref =
        EngineContentA37AdmissionRef::new(vault_dir.join("a37-admission-cf"), "issue1479-exact");
    let first = &readbacks[0].measurement;
    write_engine_content_a37_admission(
        &admission_ref,
        &passing_admission(&first.measured_slot_ids, &first.measured_lens_names),
    )
    .unwrap();
    let stored = store_engine_content_assay_with_a37_admission(
        &database,
        "issue1479-exact-non-dense-roster",
        &readbacks,
        &labels,
        &admission_ref,
    )
    .unwrap();

    assert_eq!(stored.report.measured_learned_lenses, 12);
    assert_eq!(stored.report.assayed_dense_lenses, 10);
    assert_eq!(stored.report.assayed_lens_count, 12);
    assert_eq!(
        stored.report.a37_gate_source,
        "db_native_multi_anchor_admission"
    );
    assert_eq!(
        stored.report.a37_admission.as_ref().unwrap().report.status,
        "gate_passed"
    );
    assert_non_dense_lenses(&stored, sparse_slot, multi_slot);

    println!(
        "issue1479_exact_db_admission samples={} sparse_slot={} multi_slot={} row_sha={} admission_sha={} vault={}",
        readbacks.len(),
        sparse_slot.get(),
        multi_slot.get(),
        stored.database.sha256,
        stored.report.a37_admission.as_ref().unwrap().value_sha256,
        vault_dir.display()
    );
}

#[test]
fn content_assay_refuses_stale_db_admission_roster() {
    let (database, readbacks, labels, _sparse_slot, _multi_slot, vault_dir) =
        non_dense_roster_fixture("assay-stale-admission");
    let first = &readbacks[0].measurement;
    let mut stale_names = first.measured_lens_names.clone();
    stale_names[11] = "stale-colbert-roster".to_string();
    let admission_ref =
        EngineContentA37AdmissionRef::new(vault_dir.join("a37-admission-cf"), "issue1479-stale");
    write_engine_content_a37_admission(
        &admission_ref,
        &passing_admission(&first.measured_slot_ids, &stale_names),
    )
    .unwrap();

    match store_engine_content_assay_with_a37_admission(
        &database,
        "issue1479-stale-admission-roster",
        &readbacks,
        &labels,
        &admission_ref,
    ) {
        Err(EngineCalyxContentError::Measurement { phase, reason }) => {
            assert_eq!(phase, "a37_admission");
            assert!(reason.contains("roster mismatch"));
        }
        other => panic!("expected stale A37 admission refusal, got {other:?}"),
    }
    assert!(matches!(
        read_engine_content_assay(&database, "issue1479-stale-admission-roster"),
        Err(EngineCalyxContentError::Persistence(_))
    ));
}

#[test]
fn multi_anchor_builder_admits_exact_real_ensemble_cards() {
    let names = fixture_roster_names();
    let cards = (0..2)
        .map(|target| {
            let card = synthetic_multi_anchor_card(target, &names);
            EngineContentA37InputReport {
                target_class: target,
                domain: format!("issue1479-target-{target}"),
                source: format!("memory://issue1479-target-{target}"),
                card,
            }
        })
        .collect::<Vec<_>>();

    let report = build_engine_content_a37_admission_report(
        &cards,
        &EngineContentA37MultiAnchorConfig::default(),
    )
    .unwrap();

    assert!(report.gate_passed);
    assert_eq!(report.status, "gate_passed");
    assert_eq!(report.lens_count, names.len());
    assert_eq!(report.passing_lens_count, names.len());
    assert_eq!(report.report_count, 2);
    assert!(report.association_family_count >= 3);
    assert!(report.min_best_marginal_bits >= report.min_marginal_bits);
}

#[test]
fn a37_admission_writer_refuses_diagnostic_report() {
    let vault_dir = unique_vault_dir("a37-writer-refuses-diagnostic");
    let admission_ref =
        EngineContentA37AdmissionRef::new(vault_dir.join("a37-admission-cf"), "diagnostic");
    let slots = (0..12).map(|slot| slot as u16).collect::<Vec<_>>();
    let names = fixture_roster_names();
    let mut report = passing_admission(&slots, &names);
    report.status = "diagnostic_only".to_string();
    report.gate_passed = false;
    report.no_collapse_pass = false;

    match write_engine_content_a37_admission(&admission_ref, &report) {
        Err(EngineCalyxContentError::Measurement { phase, reason }) => {
            assert_eq!(phase, "a37_admission");
            assert!(reason.contains("A37 admission refused"));
        }
        other => panic!("expected diagnostic A37 admission write refusal, got {other:?}"),
    }
}

fn non_dense_roster_fixture(
    label: &str,
) -> (
    EngineCalyxDatabase,
    Vec<crate::calyx_content::EngineContentConstellationReadback>,
    Vec<bool>,
    SlotId,
    SlotId,
    crate::test_temp::TestTempDir,
) {
    let vault_dir = unique_vault_dir(label);
    let database =
        EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap();
    let store = fixture_content_store(database.clone(), label, 10);
    let mut readbacks = Vec::new();
    let mut labels = Vec::new();
    let sparse_slot = SlotId::new(99);
    let multi_slot = SlotId::new(100);
    for idx in 0..MIN_ASSAY_SAMPLES {
        let positive = idx % 2 == 0;
        let mut record = content(EngineContentKind::Story, &format!("story-assay-{idx:02}"));
        record.payload = json!({
            "id": record.id,
            "kind": "story",
            "assay_positive": positive,
            "assay_text": if positive { "radiant archive ward clue" } else { "ashen ruin false trail" }
        });
        labels.push(positive);
        let mut readback = store.put_content(&record).unwrap();
        readback
            .measurement
            .measured_slot_ids
            .push(sparse_slot.get());
        readback
            .measurement
            .measured_lens_names
            .push("a38_spladepp_v1_sparse".to_string());
        readback
            .measurement
            .measured_slot_ids
            .push(multi_slot.get());
        readback
            .measurement
            .measured_lens_names
            .push("a38_answerai_colbert_small_v1".to_string());
        readback.measurement.measured_learned_lenses += 2;

        let mut non_dense_slots = BTreeMap::new();
        non_dense_slots.insert(
            sparse_slot,
            SlotVector::Sparse {
                dim: 30_522,
                entries: sparse_signal_entries(idx, positive),
            },
        );
        non_dense_slots.insert(
            multi_slot,
            SlotVector::Multi {
                token_dim: 4,
                tokens: multi_signal_tokens(idx, positive),
            },
        );
        let mut non_dense_metadata = BTreeMap::new();
        compact_non_dense_vectors_for_content_row(&mut non_dense_slots, &mut non_dense_metadata)
            .unwrap();
        readback.constellation.slots.extend(non_dense_slots);
        readback.constellation.metadata.extend(non_dense_metadata);
        readbacks.push(readback);
    }
    (
        database,
        readbacks,
        labels,
        sparse_slot,
        multi_slot,
        vault_dir,
    )
}

fn assert_non_dense_lenses(
    stored: &crate::calyx_content::EngineContentAssayReadback,
    sparse_slot: SlotId,
    multi_slot: SlotId,
) {
    let sparse = stored
        .report
        .assayed_lenses
        .iter()
        .find(|lens| lens.slot_id == sparse_slot.get())
        .unwrap();
    assert_eq!(sparse.source_vector_kind, "sparse");
    assert_eq!(sparse.assay_projection, "sparse_hash_dense_8192");
    assert_eq!(sparse.assay_dim, 8192);
    let multi = stored
        .report
        .assayed_lenses
        .iter()
        .find(|lens| lens.slot_id == multi_slot.get())
        .unwrap();
    assert_eq!(multi.source_vector_kind, "multi");
    assert_eq!(multi.assay_projection, "multi_mean_dense");
    assert_eq!(multi.assay_dim, 4);
}

fn sparse_signal_entries(idx: usize, positive: bool) -> Vec<SparseEntry> {
    let active = (idx / 2) % 12 == 10;
    vec![
        SparseEntry {
            idx: 30_000,
            val: if active && positive { 8.0 } else { 0.001 },
        },
        SparseEntry {
            idx: 30_001,
            val: if active && !positive { -8.0 } else { -0.001 },
        },
    ]
}

fn multi_signal_tokens(idx: usize, positive: bool) -> Vec<Vec<f32>> {
    let active = (idx / 2) % 12 == 11;
    let signal = if active && positive {
        8.0
    } else if active {
        -8.0
    } else {
        0.001
    };
    vec![
        vec![signal, 0.001, 0.001, 0.001],
        vec![signal, -0.001, 0.001, -0.001],
    ]
}

fn passing_admission(slots: &[u16], names: &[String]) -> EngineContentA37AdmissionReport {
    EngineContentA37AdmissionReport {
        schema_version: 1,
        role: "a37_multi_anchor_admission_card".to_string(),
        status: "gate_passed".to_string(),
        mode: "gate".to_string(),
        gate_passed: true,
        report_count: 2,
        lens_count: slots.len(),
        passing_lens_count: slots.len(),
        min_lenses: 10,
        min_marginal_bits: 0.05,
        max_redundancy: 0.6,
        family_span_pass: true,
        redundancy_bound_pass: true,
        no_collapse_pass: true,
        association_family_count: 3,
        association_families: BTreeMap::new(),
        min_best_marginal_bits: 0.07,
        max_best_marginal_bits: 0.09,
        weakest_lens: names[0].clone(),
        target_summaries: vec![EngineContentA37TargetSummary {
            target_class: 1,
            domain: "issue1479-fixture".to_string(),
            report_path: "db://issue1479-fixture".to_string(),
            status: "diagnostic_only".to_string(),
            no_collapse_pass: false,
            family_span_pass: true,
            redundancy_bound_pass: true,
            n_eff: slots.len() as f32,
            panel_bits: 1.0,
            max_marginal_bits: 0.09,
            keep_count: slots.len(),
            park_count: 0,
        }],
        lenses: slots
            .iter()
            .zip(names.iter())
            .enumerate()
            .map(|(idx, (slot, name))| EngineContentA37LensEvidence {
                slot: *slot,
                name: name.clone(),
                association_family: if name.contains("splade") {
                    "lexical_sparse"
                } else if name.contains("colbert") {
                    "late_interaction_token"
                } else {
                    "dense_semantic_general"
                }
                .to_string(),
                passed: true,
                best_target_class: 1,
                best_domain: "issue1479-fixture".to_string(),
                best_marginal_bits: 0.07 + idx as f32 * 0.001,
                best_solo_bits: 0.1,
                target_values: vec![EngineContentA37TargetLensValue {
                    target_class: 1,
                    domain: "issue1479-fixture".to_string(),
                    marginal_bits: 0.07 + idx as f32 * 0.001,
                    solo_bits: 0.1,
                    decision: "Keep".to_string(),
                }],
            })
            .collect(),
        source_reports: vec!["db://issue1479-fixture".to_string()],
    }
}

fn fixture_roster_names() -> Vec<String> {
    [
        "semantic-general-alpha",
        "semantic-general-beta",
        "legal-domain",
        "medical-domain",
        "splade-lexical",
        "colbert-late-interaction",
        "entity-graph",
        "structural-style",
        "scientific-domain",
        "financial-domain",
        "splade-issue1479-sparse",
        "colbert-issue1479-late",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

fn synthetic_multi_anchor_card(target: usize, names: &[String]) -> calyx_assay::EnsembleCard {
    let sample_count = MIN_ASSAY_SAMPLES * 6;
    let labels = (0..sample_count)
        .map(|idx| idx % 2 == 0)
        .collect::<Vec<_>>();
    let lenses = names
        .iter()
        .enumerate()
        .map(|(slot, name)| {
            let vectors = labels
                .iter()
                .enumerate()
                .map(|(idx, positive)| {
                    let active = ((idx / 2) + target) % names.len() == slot;
                    let signal = if active && *positive {
                        8.0
                    } else if active {
                        -8.0
                    } else {
                        0.001
                    };
                    vec![signal, slot as f32 * 0.01 + 0.001]
                })
                .collect();
            EnsembleLensInput::new(name.clone(), SlotId::new(slot as u16), vectors)
        })
        .collect::<Vec<_>>();
    ensemble_card(
        &lenses,
        &labels,
        None,
        &EnsembleConfig {
            source: format!("issue1479-synthetic-target-{target}"),
            ..EnsembleConfig::default()
        },
    )
    .unwrap()
}
