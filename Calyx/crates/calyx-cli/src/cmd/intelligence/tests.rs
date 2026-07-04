use std::collections::BTreeMap;
use std::fs;

use calyx_core::{
    Anchor, AnchorKind, AnchorValue, Asymmetry, CxFlags, CxId, InputRef, LedgerRef, LensId,
    Modality, Panel, QuantPolicy, Slot, SlotId, SlotKey, SlotShape, SlotState, SlotVector, VaultId,
};

use super::*;

#[test]
fn bits_insufficient_samples_has_exact_remediation() {
    let docs = docs_with_signal(30, true, false);
    let err = bits::calculate(
        &panel_two_active(),
        &docs,
        &AnchorKind::TestPass,
        "test_pass",
        false,
        b"bits\0test_pass",
    )
    .unwrap_err();

    assert_eq!(err.code(), "CALYX_ASSAY_INSUFFICIENT_SAMPLES");
    assert_eq!(err.remediation(), "anchor ≥50 outcomes first");
}

#[test]
fn bits_planted_signal_reports_high_and_low_slots() {
    let docs = docs_with_signal(100, true, false);
    let report = bits::calculate(
        &panel_two_active(),
        &docs,
        &AnchorKind::TestPass,
        "test_pass",
        true,
        b"bits\0test_pass",
    )
    .unwrap();

    assert_eq!(report.n, 100);
    let high = report.per_slot.iter().find(|slot| slot.slot == 0).unwrap();
    let low = report.per_slot.iter().find(|slot| slot.slot == 1).unwrap();
    assert!(high.bits >= 0.05, "{high:?}");
    assert!(low.bits < 0.05, "{low:?}");
    assert!(low.low_signal);
}

#[test]
fn bits_all_low_signal_fails_closed_with_exact_remediation() {
    let docs = docs_with_signal(100, false, false);
    let err = bits::calculate(
        &panel_two_active(),
        &docs,
        &AnchorKind::TestPass,
        "test_pass",
        false,
        b"bits\0test_pass",
    )
    .unwrap_err();

    assert_eq!(err.code(), "CALYX_ASSAY_LOW_SIGNAL");
    assert_eq!(err.remediation(), "park/retire lens");
}

#[test]
fn bits_no_active_slots_is_structured_error() {
    let docs = docs_with_signal(100, true, false);
    let err = bits::calculate(
        &Panel {
            slots: Vec::new(),
            ..panel_two_active()
        },
        &docs,
        &AnchorKind::TestPass,
        "test_pass",
        false,
        b"bits\0test_pass",
    )
    .unwrap_err();

    assert_eq!(err.code(), "CALYX_ASSAY_LOW_SIGNAL");
}

#[test]
fn abundance_on_100_constellations_and_two_slots_matches_card() {
    let docs = docs_with_signal(100, true, false);
    let report = abundance::calculate(&docs, &[SlotId::new(0), SlotId::new(1)]);

    assert_eq!(report.n, 100);
    assert_eq!(report.pairs, 4950);
    assert_eq!(report.panel_size, 2);
}

#[test]
fn kernel_without_anchors_is_ungrounded() {
    let docs = docs_without_anchors(5);
    let err = kernel::calculate(&docs, Some(&AnchorKind::TestPass)).unwrap_err();

    assert_eq!(err.code(), "CALYX_KERNEL_UNGROUNDED");
    assert_eq!(err.remediation(), "add anchors (grounding_gaps)");
}

#[test]
fn guard_calibration_jsonl_blocks_99_percent_injections() {
    let root = temp_root("guard-calibrate");
    fs::create_dir_all(&root).unwrap();
    let path = root.join("calibrate.jsonl");
    let mut jsonl = String::new();
    for _ in 0..100 {
        jsonl.push_str(r#"{"slot":0,"score":0.99,"class":"good"}"#);
        jsonl.push('\n');
        jsonl.push_str(r#"{"slot":0,"score":0.10,"class":"injection"}"#);
        jsonl.push('\n');
    }
    fs::write(&path, jsonl).unwrap();
    let scores = guard::read_calibration_set(&path).unwrap();
    let inputs = scores
        .into_iter()
        .map(|(slot, scores)| calyx_ward::CalibrationInput {
            slot,
            good_scores: scores.good,
            bad_scores: scores.bad,
            slot_kind: calyx_ward::SlotKind::Identity,
            target_far: 0.01,
        })
        .collect::<Vec<_>>();
    let profile = calyx_ward::GuardProfile {
        guard_id: "018f48a4-9a79-74d2-8a5c-9ad7f6b8c101".parse().unwrap(),
        panel_version: 1,
        domain: "unit".to_string(),
        tau: BTreeMap::new(),
        required_slots: Vec::new(),
        policy: calyx_ward::GuardPolicy::AllRequired,
        calibration: None,
        novelty_action: calyx_ward::NoveltyAction::RejectClosed,
    };
    let calibrated =
        calyx_ward::calibrate(profile, inputs, 0.01, &calyx_core::FixedClock::new(1)).unwrap();
    let meta = calibrated.calibration.as_ref().unwrap();

    assert!(1.0 - meta.far >= 0.99, "{meta:?}");
    fs::remove_dir_all(root).ok();
}

#[test]
fn kernel_first_calculates_full_loop_from_ten_lens_corpus() {
    let docs = docs_with_ten_slot_signal(100, true);
    let panel = panel_ten_active();
    let report = kernel_first::calculate(
        &panel,
        &docs,
        &AnchorKind::TestPass,
        "test_pass",
        b"kernel-first\0test_pass",
    )
    .unwrap();

    assert_eq!(report.schema, "calyx.kernel_first.orchestrator.v1");
    assert_eq!(report.issue, 1424);
    assert_eq!(report.stages.decompose.total_records, 100);
    assert_eq!(report.stages.decompose.active_lenses, 10);
    assert_eq!(report.stages.decompose.anchored_records, 100);
    assert_eq!(report.stages.associate.within_record_slot_pairs, 4500);
    assert_eq!(report.stages.associate.between_record_pairs, 4950);
    assert_eq!(report.stages.associate.temporal_lead_lag_pairs, 99);
    assert_eq!(report.stages.associate.xterm_rows, 4500);
    assert_eq!(report.stages.associate.temporal_xterm_rows, 99);
    assert_eq!(report.bits.n, 100);
    assert_eq!(report.bits.per_slot.len(), 10);
    assert_eq!(report.stages.differentiate.low_signal_slots, 0);
    assert_close_f64(report.bits.panel_sufficiency, 1.0);
    assert_close_f32(report.kernel.recall, 1.0);
    assert!(report.kernel.grounding_gaps.is_empty());
    assert_eq!(report.stages.derive_kernel.grounding_gap_count, 0);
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
    assert_close_f64(report.growth.deficit, 0.0);
}

#[test]
fn kernel_first_empty_corpus_fails_closed() {
    let err = kernel_first::calculate(
        &panel_ten_active(),
        &BTreeMap::new(),
        &AnchorKind::TestPass,
        "test_pass",
        b"kernel-first\0empty",
    )
    .unwrap_err();

    assert_eq!(err.code(), "CALYX_KERNEL_FIRST_EMPTY_CORPUS");
    assert_eq!(
        err.remediation(),
        "ingest grounded structured records into the Aster vault first"
    );
}

#[test]
fn kernel_first_requires_ten_active_lenses() {
    let docs = docs_with_ten_slot_signal(100, true);
    let err = kernel_first::calculate(
        &panel_two_active(),
        &docs,
        &AnchorKind::TestPass,
        "test_pass",
        b"kernel-first\0two-lenses",
    )
    .unwrap_err();

    assert_eq!(err.code(), "CALYX_KERNEL_FIRST_INSUFFICIENT_LENSES");
    assert_eq!(
        err.remediation(),
        "add or unpark a diverse >=10 lens panel before orchestration"
    );
}

#[test]
fn kernel_first_low_signal_panel_fails_closed() {
    let docs = docs_with_ten_slot_signal(100, false);
    let err = kernel_first::calculate(
        &panel_ten_active(),
        &docs,
        &AnchorKind::TestPass,
        "test_pass",
        b"kernel-first\0low-signal",
    )
    .unwrap_err();

    assert_eq!(err.code(), "CALYX_ASSAY_LOW_SIGNAL");
}

#[test]
fn hybrid_fusion_calculates_rrf_bits_kernel_and_mismatch() {
    let docs = docs_with_hybrid_signal(100, Some(49));
    let report = hybrid_fusion::calculate(
        &panel_hybrid_active(),
        &docs,
        &AnchorKind::TestPass,
        "test_pass",
        b"hybrid-fusion\0test_pass",
        10,
    )
    .unwrap();

    assert_eq!(report.schema, "calyx.hybrid_fusion.v1");
    assert_eq!(report.issue, 1423);
    assert_eq!(report.slot_span.structured_slots, vec![0]);
    assert_eq!(report.slot_span.embedding_slots, vec![1]);
    assert_eq!(report.slot_span.structured_materialized, 100);
    assert_eq!(report.slot_span.embedding_materialized, 100);
    assert!(report.slot_span.structured_bits > 0.0);
    assert!(report.slot_span.embedding_bits > 0.0);
    assert_eq!(report.fusion.strategy, "rrf");
    assert_eq!(report.fusion.top_k, 10);
    assert_eq!(report.fusion.per_slot_result_sets, 2);
    assert_eq!(report.fusion.fused_hits.len(), 10);
    assert!(report.fusion.fused_hits[0].anchored);
    assert_eq!(report.fusion.fused_hits[0].per_lens.len(), 2);
    assert_eq!(report.cross_terms.structured_embedding_pairs, 1);
    assert_eq!(report.cross_terms.xterm_rows, 100);
    assert_eq!(report.cross_terms.mismatches.len(), 1);
    assert_eq!(
        report.cross_terms.mismatches[0].cx_id,
        CxId::from_bytes([49; 16]).to_string()
    );
    assert_eq!(report.cross_terms.mismatches[0].structured_slot, 0);
    assert_eq!(report.cross_terms.mismatches[0].embedding_slot, 1);
    assert!(report.capabilities.search.starts_with("ready:"));
    assert!(report.capabilities.bits_axis.starts_with("ready:"));
    assert!(report.capabilities.kernel_span.starts_with("ready:"));
    assert!(
        report
            .capabilities
            .impute_number_from_prose
            .starts_with("ready:")
    );
    assert!(report.capabilities.mismatch_guard.starts_with("blocked:"));
}

#[test]
fn hybrid_fusion_empty_corpus_fails_closed() {
    let err = hybrid_fusion::calculate(
        &panel_hybrid_active(),
        &BTreeMap::new(),
        &AnchorKind::TestPass,
        "test_pass",
        b"hybrid-fusion\0empty",
        10,
    )
    .unwrap_err();

    assert_eq!(err.code(), "CALYX_HYBRID_FUSION_EMPTY_CORPUS");
}

#[test]
fn hybrid_fusion_requires_structured_slot() {
    let docs = docs_with_hybrid_signal(100, None);
    let panel = Panel {
        slots: vec![slot_with_modality(1, Modality::Text)],
        ..panel_hybrid_active()
    };
    let err = hybrid_fusion::calculate(
        &panel,
        &docs,
        &AnchorKind::TestPass,
        "test_pass",
        b"hybrid-fusion\0no-structured",
        10,
    )
    .unwrap_err();

    assert_eq!(err.code(), "CALYX_HYBRID_FUSION_NO_STRUCTURED_SLOTS");
}

#[test]
fn hybrid_fusion_requires_embedding_slot() {
    let docs = docs_with_hybrid_signal(100, None);
    let panel = Panel {
        slots: vec![slot_with_modality(0, Modality::Structured)],
        ..panel_hybrid_active()
    };
    let err = hybrid_fusion::calculate(
        &panel,
        &docs,
        &AnchorKind::TestPass,
        "test_pass",
        b"hybrid-fusion\0no-embedding",
        10,
    )
    .unwrap_err();

    assert_eq!(err.code(), "CALYX_HYBRID_FUSION_NO_EMBEDDING_SLOTS");
}

#[test]
fn hybrid_fusion_rejects_zero_top_k() {
    let docs = docs_with_hybrid_signal(100, None);
    let err = hybrid_fusion::calculate(
        &panel_hybrid_active(),
        &docs,
        &AnchorKind::TestPass,
        "test_pass",
        b"hybrid-fusion\0top-k-zero",
        0,
    )
    .unwrap_err();

    assert_eq!(err.code(), "CALYX_HYBRID_FUSION_TOP_K_ZERO");
}

fn docs_with_signal(
    n: usize,
    slot0_separates: bool,
    slot1_separates: bool,
) -> BTreeMap<CxId, calyx_core::Constellation> {
    (0..n)
        .map(|idx| {
            let positive = idx < n / 2;
            let cx = constellation(
                idx as u8,
                Some(AnchorValue::Bool(positive)),
                vector_for(positive, slot0_separates),
                vector_for(positive, slot1_separates),
            );
            (cx.cx_id, cx)
        })
        .collect()
}

fn docs_with_ten_slot_signal(
    n: usize,
    all_slots_separate: bool,
) -> BTreeMap<CxId, calyx_core::Constellation> {
    (0..n)
        .map(|idx| {
            let positive = idx < n / 2;
            let slots = (0..10)
                .map(|slot| {
                    let separates = all_slots_separate;
                    let vector = if !separates {
                        vec![1.0, 0.0]
                    } else if positive {
                        vec![1.0, 0.0]
                    } else {
                        vec![-1.0, 0.0]
                    };
                    (SlotId::new(slot), vector)
                })
                .collect::<Vec<_>>();
            let cx = constellation_with_slot_vectors(
                idx as u8,
                Some(AnchorValue::Bool(positive)),
                slots,
            );
            (cx.cx_id, cx)
        })
        .collect()
}

fn docs_with_hybrid_signal(
    n: usize,
    mismatched_positive_idx: Option<usize>,
) -> BTreeMap<CxId, calyx_core::Constellation> {
    (0..n)
        .map(|idx| {
            let positive = idx < n / 2;
            let structured = if positive {
                vec![1.0, 0.0]
            } else {
                vec![-1.0, 0.0]
            };
            let text = if mismatched_positive_idx == Some(idx) || !positive {
                vec![-1.0, 0.0]
            } else {
                vec![1.0, 0.0]
            };
            let cx = constellation_with_slot_vectors(
                idx as u8,
                Some(AnchorValue::Bool(positive)),
                vec![(SlotId::new(0), structured), (SlotId::new(1), text)],
            );
            (cx.cx_id, cx)
        })
        .collect()
}

fn docs_without_anchors(n: usize) -> BTreeMap<CxId, calyx_core::Constellation> {
    (0..n)
        .map(|idx| {
            let cx = constellation(idx as u8, None, vec![1.0, 0.0], vec![1.0, 0.0]);
            (cx.cx_id, cx)
        })
        .collect()
}

fn vector_for(positive: bool, separates: bool) -> Vec<f32> {
    if !separates || positive {
        vec![1.0, 0.0]
    } else {
        vec![0.0, 1.0]
    }
}

fn panel_two_active() -> Panel {
    Panel {
        version: 1,
        slots: vec![slot(0), slot(1)],
        created_at: 1,
        kernel_ref: None,
        guard_ref: None,
    }
}

fn panel_ten_active() -> Panel {
    Panel {
        version: 1,
        slots: (0..10).map(slot).collect(),
        created_at: 1,
        kernel_ref: None,
        guard_ref: None,
    }
}

fn panel_hybrid_active() -> Panel {
    Panel {
        version: 1,
        slots: vec![
            slot_with_modality(0, Modality::Structured),
            slot_with_modality(1, Modality::Text),
        ],
        created_at: 1,
        kernel_ref: None,
        guard_ref: None,
    }
}

fn slot(id: u16) -> Slot {
    slot_with_modality(id, Modality::Text)
}

fn slot_with_modality(id: u16, modality: Modality) -> Slot {
    let slot_id = SlotId::new(id);
    Slot {
        slot_id,
        slot_key: SlotKey::new(slot_id, format!("slot-{id}")),
        lens_id: LensId::from_bytes([id as u8; 16]),
        shape: SlotShape::Dense(2),
        modality,
        asymmetry: Asymmetry::None,
        quant: QuantPolicy::None,
        resource: Default::default(),
        axis: Some("unit".to_string()),
        retrieval_only: false,
        excluded_from_dedup: false,
        bits_about: BTreeMap::new(),
        state: SlotState::Active,
        added_at_panel_version: 1,
    }
}

fn constellation(
    seed: u8,
    anchor_value: Option<AnchorValue>,
    slot0: Vec<f32>,
    slot1: Vec<f32>,
) -> calyx_core::Constellation {
    constellation_with_slot_vectors(
        seed,
        anchor_value,
        vec![(SlotId::new(0), slot0), (SlotId::new(1), slot1)],
    )
}

fn constellation_with_slot_vectors(
    seed: u8,
    anchor_value: Option<AnchorValue>,
    slot_vectors: Vec<(SlotId, Vec<f32>)>,
) -> calyx_core::Constellation {
    let mut slots = BTreeMap::new();
    for (slot, data) in slot_vectors {
        slots.insert(
            slot,
            SlotVector::Dense {
                dim: data.len() as u32,
                data,
            },
        );
    }
    calyx_core::Constellation {
        cx_id: CxId::from_bytes([seed; 16]),
        vault_id: "01ARZ3NDEKTSV4RRFFQ69G5FAV".parse::<VaultId>().unwrap(),
        panel_version: 1,
        created_at: u64::from(seed),
        input_ref: InputRef {
            hash: [seed; 32],
            pointer: None,
            redacted: false,
        },
        modality: Modality::Text,
        slots,
        scalars: BTreeMap::new(),
        metadata: BTreeMap::new(),
        anchors: anchor_value
            .map(|value| {
                vec![Anchor {
                    kind: AnchorKind::TestPass,
                    value,
                    source: "unit".to_string(),
                    observed_at: 1,
                    confidence: 1.0,
                }]
            })
            .unwrap_or_default(),
        provenance: LedgerRef {
            seq: u64::from(seed),
            hash: [seed; 32],
        },
        flags: CxFlags {
            ungrounded: false,
            degraded: false,
            novel_region: false,
            redacted_input: false,
        },
    }
}

fn temp_root(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "calyx-cli-intelligence-{name}-{}",
        std::process::id()
    ))
}

fn assert_close_f32(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() < 1.0e-6,
        "actual={actual} expected={expected}"
    );
}

fn assert_close_f64(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1.0e-9,
        "actual={actual} expected={expected}"
    );
}
