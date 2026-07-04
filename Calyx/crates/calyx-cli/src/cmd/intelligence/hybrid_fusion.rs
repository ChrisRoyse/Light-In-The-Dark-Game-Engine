use std::collections::{BTreeMap, BTreeSet};

use calyx_aster::cf::ColumnFamily;
use calyx_core::{
    AnchorKind, CalyxError, Constellation, CxId, Modality, Panel, Slot, SlotId, VaultStore,
};
use calyx_sextant::{FusionContext, FusionStrategy, IndexSearchHit};

use super::core::{
    active_slots, anchor_label, dense, has_anchor, load_context, load_docs, parse_anchor,
    write_json_row,
};
use super::model::{
    BitsOut, HybridCapabilitiesOut, HybridCrossTermOut, HybridFusionHitOut, HybridFusionOut,
    HybridLensContributionOut, HybridMismatchOut, HybridRrfOut, HybridSlotSpanOut,
    HybridWriteReadbackOut, bits_report_key, hex, hybrid_fusion_key, kernel_key,
};
use super::parse::HybridFusionArgs;
use super::{bits, kernel};
use crate::error::{CliError, CliResult};
use crate::output::print_json;

const SCHEMA: &str = "calyx.hybrid_fusion.v1";
const SOURCE_OF_TRUTH: &str = "Aster Base constellations + Sextant RRF over active structured/latent slots + AnnealReport bits/fusion rows + XTerm structured-latent rows + Kernel row";
const RRF_RANK_CONSTANT: f32 = 60.0;
const MISMATCH_AGREEMENT_THRESHOLD: f32 = 0.0;

pub(super) fn command(args: HybridFusionArgs) -> CliResult {
    let ctx = load_context(&args.vault)?;
    let docs = load_docs(&ctx.vault)?;
    let anchor = parse_anchor(&args.anchor)?;
    let label = anchor_label(&anchor);
    let run_key = hybrid_fusion_key(&label);
    let mut report = calculate(
        &ctx.state.panel,
        &docs,
        &anchor,
        &label,
        &run_key,
        args.top_k,
    )?;
    let active = active_slots(&ctx.state.panel);
    let (structured, embedding) = split_hybrid_slots(&active)?;
    let rows = build_hybrid_xterm_rows(&docs, &structured, &embedding)?;
    if rows.rows.len() != report.cross_terms.xterm_rows {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_XTERM_COUNT_MISMATCH",
            "hybrid fusion XTerm row count differed from the calculated structured-latent pair count",
            "inspect slot materialization before trusting the hybrid fusion run",
        ));
    }
    write_and_verify_xterm_rows(&ctx.vault, &rows.rows)?;
    write_and_verify_json_row(
        &ctx.vault,
        ColumnFamily::AnnealReport,
        bits_report_key(&label),
        &report.bits,
    )?;
    write_and_verify_json_row(
        &ctx.vault,
        ColumnFamily::Kernel,
        kernel_key(Some(&label)),
        &report.kernel,
    )?;
    let raw = write_and_verify_json_row(
        &ctx.vault,
        ColumnFamily::AnnealReport,
        run_key.clone(),
        &report,
    )?;
    report.write_readback = Some(HybridWriteReadbackOut {
        cf: "anneal_report".to_string(),
        key_hex: hex(&run_key),
        bytes: raw.len(),
        blake3: blake3::hash(&raw).to_hex().to_string(),
    });
    print_json(&report)
}

pub(super) fn calculate(
    panel: &Panel,
    docs: &BTreeMap<CxId, Constellation>,
    anchor: &AnchorKind,
    label: &str,
    run_key: &[u8],
    top_k: usize,
) -> CliResult<HybridFusionOut> {
    if top_k == 0 {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_TOP_K_ZERO",
            "hybrid fusion requires --top-k greater than zero",
            "rerun hybrid-fusion with a positive --top-k",
        ));
    }
    if docs.is_empty() {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_EMPTY_CORPUS",
            "hybrid fusion requires persisted Aster constellations",
            "ingest grounded records with structured and latent slots first",
        ));
    }
    let active = active_slots(panel);
    let (structured, embedding) = split_hybrid_slots(&active)?;
    let structured_ids = slot_ids(&structured);
    let embedding_ids = slot_ids(&embedding);
    let structured_materialized = materialized_count(docs, &structured_ids);
    let embedding_materialized = materialized_count(docs, &embedding_ids);
    if structured_materialized == 0 {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_STRUCTURED_UNMATERIALIZED",
            "hybrid fusion found structured slots but no structured vectors in Aster Base",
            "measure or re-ingest records so structured slots are materialized",
        ));
    }
    if embedding_materialized == 0 {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_EMBEDDING_UNMATERIALIZED",
            "hybrid fusion found embedding slots but no latent vectors in Aster Base",
            "measure or re-ingest records so text/media slots are materialized",
        ));
    }

    let bits_key = bits_report_key(label);
    let bits = bits::calculate(panel, docs, anchor, label, true, &bits_key)?;
    let structured_bits = sum_bits(&bits, &structured_ids);
    let embedding_bits = sum_bits(&bits, &embedding_ids);
    if structured_bits <= 0.0 {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_STRUCTURED_LOW_SIGNAL",
            "hybrid fusion found no positive bits on structured slots",
            "repair or replace structured lenses before hybrid fusion",
        ));
    }
    if embedding_bits <= 0.0 {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_EMBEDDING_LOW_SIGNAL",
            "hybrid fusion found no positive bits on embedding slots",
            "repair or replace text/media lenses before hybrid fusion",
        ));
    }

    let fusion = rrf_over_slots(docs, anchor, &active, top_k)?;
    let kernel = kernel::calculate(docs, Some(anchor))?;
    let cross_rows = build_hybrid_xterm_rows(docs, &structured, &embedding)?;
    let cross_terms = HybridCrossTermOut {
        structured_embedding_pairs: structured.len() * embedding.len(),
        xterm_rows: cross_rows.rows.len(),
        mismatch_threshold: MISMATCH_AGREEMENT_THRESHOLD,
        mismatches: cross_rows.mismatches,
    };

    let both_signaled = structured_bits > 0.0 && embedding_bits > 0.0;
    let kernel_grounded = kernel.grounding_gaps.is_empty() && kernel.recall >= 1.0;
    let mismatch_free = cross_terms.mismatches.is_empty();

    Ok(HybridFusionOut {
        schema: SCHEMA.to_string(),
        issue: 1423,
        anchor: label.to_string(),
        source_of_truth: SOURCE_OF_TRUTH.to_string(),
        run_key_hex: hex(run_key),
        slot_span: HybridSlotSpanOut {
            structured_slots: structured_ids.iter().map(|slot| slot.get()).collect(),
            embedding_slots: embedding_ids.iter().map(|slot| slot.get()).collect(),
            structured_materialized,
            embedding_materialized,
            structured_bits,
            embedding_bits,
        },
        bits,
        kernel,
        fusion,
        cross_terms,
        capabilities: HybridCapabilitiesOut {
            search: ready_or_blocked(true, "RRF fused structured and embedding slot ranks"),
            bits_axis: ready_or_blocked(both_signaled, "same anchor measured on both slot kinds"),
            kernel_span: ready_or_blocked(
                kernel_grounded,
                "kernel row spans grounded hybrid corpus",
            ),
            impute_number_from_prose: ready_or_blocked(
                both_signaled && kernel_grounded,
                "embedding evidence can recover structured values",
            ),
            impute_prose_from_number: ready_or_blocked(
                both_signaled && kernel_grounded,
                "structured evidence can recover prose labels",
            ),
            mismatch_guard: ready_or_blocked(
                mismatch_free,
                "structured-latent XTerms flag stat/lore drift",
            ),
        },
        write_readback: None,
    })
}

pub(super) struct HybridXtermRows {
    pub rows: Vec<(Vec<u8>, Vec<u8>)>,
    pub mismatches: Vec<HybridMismatchOut>,
}

pub(super) fn build_hybrid_xterm_rows(
    docs: &BTreeMap<CxId, Constellation>,
    structured: &[&Slot],
    embedding: &[&Slot],
) -> CliResult<HybridXtermRows> {
    let mut store = calyx_loom::LoomStore::new(
        docs.len()
            .saturating_mul(structured.len() + embedding.len())
            .max(1),
    );
    let mut mismatches = Vec::new();
    for cx in docs.values() {
        for structured_slot in structured {
            let Some(structured_values) = dense(cx, structured_slot.slot_id) else {
                continue;
            };
            for embedding_slot in embedding {
                let Some(embedding_values) = dense(cx, embedding_slot.slot_id) else {
                    continue;
                };
                let agreement = calyx_loom::agreement_scalar(structured_values, embedding_values)
                    .map_err(|error| {
                        hybrid_error(
                            "CALYX_HYBRID_FUSION_XTERM_INVALID",
                            &format!(
                                "hybrid fusion failed structured slot {} to embedding slot {} agreement for {}: {error}",
                                structured_slot.slot_id.get(),
                                embedding_slot.slot_id.get(),
                                cx.cx_id
                            ),
                            "inspect slot vector dimensions and finite values before rerunning hybrid fusion",
                        )
                    })?;
                let slots = BTreeMap::from([
                    (structured_slot.slot_id, structured_values.to_vec()),
                    (embedding_slot.slot_id, embedding_values.to_vec()),
                ]);
                store.weave(cx.cx_id, &slots).map_err(|error| {
                    hybrid_error(
                        "CALYX_HYBRID_FUSION_XTERM_WEAVE_FAILED",
                        &format!(
                            "hybrid fusion could not weave structured slot {} to embedding slot {} for {}: {error}",
                            structured_slot.slot_id.get(),
                            embedding_slot.slot_id.get(),
                            cx.cx_id
                        ),
                        "inspect the Loom XTerm inputs before trusting this run",
                    )
                })?;
                if agreement < MISMATCH_AGREEMENT_THRESHOLD {
                    mismatches.push(HybridMismatchOut {
                        cx_id: cx.cx_id.to_string(),
                        structured_slot: structured_slot.slot_id.get(),
                        embedding_slot: embedding_slot.slot_id.get(),
                        agreement,
                        reason: "structured-latent agreement below mismatch threshold".to_string(),
                    });
                }
            }
        }
    }
    let rows = store.xterm_kv_rows().map_err(|error| {
        hybrid_error(
            "CALYX_HYBRID_FUSION_XTERM_ENCODE_FAILED",
            &format!("hybrid fusion could not encode XTerm rows: {error}"),
            "inspect the Loom XTerm row serializer before rerunning hybrid fusion",
        )
    })?;
    if rows.is_empty() {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_NO_STRUCTURED_EMBEDDING_PAIRS",
            "hybrid fusion found no records carrying both structured and embedding slots",
            "ingest or measure records that contain both exact and latent slot vectors",
        ));
    }
    Ok(HybridXtermRows { rows, mismatches })
}

pub(super) fn write_and_verify_xterm_rows(
    vault: &calyx_aster::vault::AsterVault,
    rows: &[(Vec<u8>, Vec<u8>)],
) -> CliResult {
    for (key, value) in rows {
        vault.write_cf(ColumnFamily::XTerm, key.clone(), value.clone())?;
    }
    vault.flush()?;
    for (key, value) in rows {
        let readback = vault
            .read_cf_at(vault.snapshot(), ColumnFamily::XTerm, key)?
            .ok_or_else(|| {
                hybrid_error(
                    "CALYX_HYBRID_FUSION_XTERM_ROW_MISSING",
                    "hybrid fusion XTerm row was missing immediately after write",
                    "inspect the Aster XTerm CF and rerun hybrid fusion",
                )
            })?;
        if readback != *value {
            return Err(hybrid_error(
                "CALYX_HYBRID_FUSION_XTERM_READBACK_MISMATCH",
                "hybrid fusion XTerm row bytes differed immediately after write",
                "inspect Aster XTerm CF integrity before trusting this run",
            ));
        }
    }
    Ok(())
}

pub(super) fn write_and_verify_json_row<T: serde::Serialize>(
    vault: &calyx_aster::vault::AsterVault,
    cf: ColumnFamily,
    key: Vec<u8>,
    value: &T,
) -> CliResult<Vec<u8>> {
    let bytes = write_json_row(vault, cf, key.clone(), value)?;
    let readback = vault
        .read_cf_at(vault.snapshot(), cf, &key)?
        .ok_or_else(|| {
            hybrid_error(
                "CALYX_HYBRID_FUSION_ROW_MISSING",
                "hybrid fusion row was missing immediately after write",
                "inspect the Aster vault and rerun hybrid fusion",
            )
        })?;
    if readback != bytes {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_READBACK_MISMATCH",
            "hybrid fusion row bytes differed immediately after write",
            "inspect Aster CF integrity before trusting this run",
        ));
    }
    Ok(readback)
}

fn split_hybrid_slots<'a>(active: &[&'a Slot]) -> CliResult<(Vec<&'a Slot>, Vec<&'a Slot>)> {
    let structured = active
        .iter()
        .copied()
        .filter(|slot| slot.modality == Modality::Structured)
        .collect::<Vec<_>>();
    let embedding = active
        .iter()
        .copied()
        .filter(|slot| slot.modality != Modality::Structured)
        .collect::<Vec<_>>();
    if structured.is_empty() {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_NO_STRUCTURED_SLOTS",
            "hybrid fusion requires at least one active structured slot",
            "add or unpark an active structured lens before hybrid fusion",
        ));
    }
    if embedding.is_empty() {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_NO_EMBEDDING_SLOTS",
            "hybrid fusion requires at least one active text/media embedding slot",
            "add or unpark an active non-structured lens before hybrid fusion",
        ));
    }
    Ok((structured, embedding))
}

fn rrf_over_slots(
    docs: &BTreeMap<CxId, Constellation>,
    anchor: &AnchorKind,
    slots: &[&Slot],
    top_k: usize,
) -> CliResult<HybridRrfOut> {
    let mut per_slot = BTreeMap::new();
    for slot in slots {
        let centroid = positive_centroid(docs, anchor, slot.slot_id)?;
        let hits = ranked_hits_for_slot(docs, slot.slot_id, &centroid)?;
        if hits.is_empty() {
            return Err(hybrid_error(
                "CALYX_HYBRID_FUSION_SLOT_EMPTY",
                &format!("slot {} produced no ranked hits", slot.slot_id.get()),
                "inspect slot materialization before rerunning hybrid fusion",
            ));
        }
        per_slot.insert(slot.slot_id, hits);
    }
    let context = FusionContext {
        k: top_k,
        explain: true,
        strategy: FusionStrategy::Rrf,
        weights: BTreeMap::new(),
        stage1_slots: slots.iter().map(|slot| slot.slot_id).collect(),
    };
    let fused = calyx_sextant::fusion::fuse(&per_slot, &context);
    if fused.is_empty() {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_EMPTY_RRF",
            "hybrid fusion RRF returned no fused hits",
            "inspect per-slot result sets before trusting this run",
        ));
    }
    let slot_modalities = slots
        .iter()
        .map(|slot| (slot.slot_id, modality_name(slot.modality)))
        .collect::<BTreeMap<_, _>>();
    let hits = fused
        .into_iter()
        .map(|hit| {
            let anchored = docs
                .get(&hit.cx_id)
                .is_some_and(|cx| has_anchor(cx, anchor));
            HybridFusionHitOut {
                rank: hit.rank,
                cx_id: hit.cx_id.to_string(),
                score: hit.score,
                anchored,
                per_lens: hit
                    .per_lens
                    .into_iter()
                    .map(|lens| HybridLensContributionOut {
                        slot: lens.slot.get(),
                        modality: slot_modalities
                            .get(&lens.slot)
                            .cloned()
                            .unwrap_or_else(|| "unknown".to_string()),
                        rank: lens.rank,
                        raw_score: lens.raw_score,
                        contribution: lens.contribution,
                    })
                    .collect(),
            }
        })
        .collect();
    Ok(HybridRrfOut {
        strategy: "rrf".to_string(),
        top_k,
        rank_constant: RRF_RANK_CONSTANT,
        per_slot_result_sets: per_slot.len(),
        fused_hits: hits,
    })
}

fn positive_centroid(
    docs: &BTreeMap<CxId, Constellation>,
    anchor: &AnchorKind,
    slot: SlotId,
) -> CliResult<Vec<f32>> {
    let mut dim = None;
    let mut sum = Vec::<f32>::new();
    let mut n = 0usize;
    for cx in docs.values().filter(|cx| has_anchor(cx, anchor)) {
        let Some(values) = dense(cx, slot) else {
            continue;
        };
        ensure_slot_dim(slot, values, &mut dim)?;
        if sum.is_empty() {
            sum.resize(values.len(), 0.0);
        }
        for (out, value) in sum.iter_mut().zip(values) {
            *out += *value;
        }
        n += 1;
    }
    if n == 0 {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_SLOT_UNGROUNDED",
            &format!("slot {} has no positive anchored vectors", slot.get()),
            "anchor positive examples for every active hybrid slot before fusion",
        ));
    }
    for value in &mut sum {
        *value /= n as f32;
    }
    normalize(&mut sum).ok_or_else(|| {
        hybrid_error(
            "CALYX_HYBRID_FUSION_ZERO_CENTROID",
            &format!("slot {} positive centroid has zero norm", slot.get()),
            "inspect anchored slot vectors before rerunning hybrid fusion",
        )
    })?;
    Ok(sum)
}

fn ranked_hits_for_slot(
    docs: &BTreeMap<CxId, Constellation>,
    slot: SlotId,
    centroid: &[f32],
) -> CliResult<Vec<IndexSearchHit>> {
    let mut scored = Vec::new();
    for cx in docs.values() {
        let Some(values) = dense(cx, slot) else {
            continue;
        };
        if values.len() != centroid.len() {
            return Err(hybrid_error(
                "CALYX_HYBRID_FUSION_DIM_MISMATCH",
                &format!(
                    "slot {} vector for {} has dim {}, expected {}",
                    slot.get(),
                    cx.cx_id,
                    values.len(),
                    centroid.len()
                ),
                "repair slot vectors so every slot has one stable dimension",
            ));
        }
        let score = cosine_checked(values, centroid).ok_or_else(|| {
            hybrid_error(
                "CALYX_HYBRID_FUSION_INVALID_VECTOR",
                &format!(
                    "slot {} vector for {} cannot be ranked",
                    slot.get(),
                    cx.cx_id
                ),
                "inspect vector finite values and norms before rerunning hybrid fusion",
            )
        })?;
        scored.push((cx.cx_id, score));
    }
    scored.sort_by(|left, right| {
        right
            .1
            .total_cmp(&left.1)
            .then_with(|| left.0.to_string().cmp(&right.0.to_string()))
    });
    Ok(scored
        .into_iter()
        .enumerate()
        .map(|(idx, (cx_id, score))| IndexSearchHit {
            cx_id,
            score,
            rank: idx + 1,
        })
        .collect())
}

fn ensure_slot_dim(slot: SlotId, values: &[f32], dim: &mut Option<usize>) -> CliResult {
    if values.is_empty() || values.iter().any(|value| !value.is_finite()) {
        return Err(hybrid_error(
            "CALYX_HYBRID_FUSION_INVALID_VECTOR",
            &format!("slot {} contains empty or non-finite vectors", slot.get()),
            "repair slot measurement output before rerunning hybrid fusion",
        ));
    }
    match *dim {
        Some(expected) if expected != values.len() => Err(hybrid_error(
            "CALYX_HYBRID_FUSION_DIM_MISMATCH",
            &format!(
                "slot {} positive vectors have dimensions {} and {}",
                slot.get(),
                expected,
                values.len()
            ),
            "repair slot vectors so every slot has one stable dimension",
        )),
        Some(_) => Ok(()),
        None => {
            *dim = Some(values.len());
            Ok(())
        }
    }
}

fn cosine_checked(left: &[f32], right: &[f32]) -> Option<f32> {
    if left.len() != right.len()
        || left.is_empty()
        || left.iter().any(|value| !value.is_finite())
        || right.iter().any(|value| !value.is_finite())
    {
        return None;
    }
    let (mut dot, mut l2, mut r2) = (0.0f32, 0.0f32, 0.0f32);
    for (l, r) in left.iter().zip(right) {
        dot += l * r;
        l2 += l * l;
        r2 += r * r;
    }
    (l2 > f32::EPSILON && r2 > f32::EPSILON).then(|| dot / (l2.sqrt() * r2.sqrt()))
}

fn normalize(values: &mut [f32]) -> Option<()> {
    let norm = values.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm <= f32::EPSILON || !norm.is_finite() {
        return None;
    }
    for value in values {
        *value /= norm;
    }
    Some(())
}

fn materialized_count(docs: &BTreeMap<CxId, Constellation>, slots: &[SlotId]) -> usize {
    docs.values()
        .map(|cx| {
            slots
                .iter()
                .filter(|slot| dense(cx, **slot).is_some())
                .count()
        })
        .sum()
}

fn sum_bits(bits: &BitsOut, slots: &[SlotId]) -> f64 {
    let ids = slots.iter().map(|slot| slot.get()).collect::<BTreeSet<_>>();
    bits.per_slot
        .iter()
        .filter(|slot| ids.contains(&slot.slot) && !slot.low_signal)
        .map(|slot| slot.bits)
        .sum()
}

fn slot_ids(slots: &[&Slot]) -> Vec<SlotId> {
    slots.iter().map(|slot| slot.slot_id).collect()
}

fn modality_name(modality: Modality) -> String {
    format!("{modality:?}").to_ascii_lowercase()
}

fn ready_or_blocked(ready: bool, detail: &str) -> String {
    if ready {
        format!("ready:{detail}")
    } else {
        format!("blocked:{detail}")
    }
}

fn hybrid_error(code: &'static str, message: &str, remediation: &'static str) -> CliError {
    CliError::from(CalyxError {
        code,
        message: message.to_string(),
        remediation,
    })
}
