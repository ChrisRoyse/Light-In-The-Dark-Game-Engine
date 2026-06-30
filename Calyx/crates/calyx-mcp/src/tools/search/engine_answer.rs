use std::collections::{BTreeMap, BTreeSet};

use calyx_aster::vault::AsterVault;
use calyx_core::{AnchorKind, CalyxError, Constellation, CxId};
use calyx_ledger::{ActorId, EntryKind, RedactionPolicy, SubjectId};
use calyx_sextant::Hit;
use serde_json::{Value, json};

use super::engine::{SearchOutcome, open_vault, resolve_requested_vault};
use super::output::{KernelAnswerOut, KernelCitationOut};
use crate::server::ToolResult;

const MAX_KERNEL_CITATIONS: usize = 5;

pub(super) fn kernel_answer_report(
    vault_name: &str,
    query: &str,
    outcome: &SearchOutcome,
    anchor: Option<&AnchorKind>,
) -> ToolResult<KernelAnswerOut> {
    if outcome.docs.is_empty() {
        return Err(CalyxError::kernel_ungrounded("kernel-answer has empty corpus").into());
    }
    let grounded = grounded_cx_ids(&outcome.docs, anchor);
    let grounded_set = grounded.iter().copied().collect::<BTreeSet<_>>();
    let anchored = !grounded.is_empty();
    let citations = citations_for(&outcome.hits, &grounded_set, anchored);
    if citations.is_empty() {
        return Err(CalyxError::kernel_ungrounded(
            "kernel-answer has no citable search hits; reingest or rebuild search indexes",
        )
        .into());
    }
    let mut report = KernelAnswerOut {
        answer: answer_text(anchored, grounded.len(), citations.len()),
        answer_id: String::new(),
        trust: if anchored { "anchored" } else { "provisional" },
        trace_ledger_seq: 0,
        kernel_cx_ids: citations.iter().map(|hit| hit.cx_id.clone()).collect(),
        citations,
        recall: if anchored {
            grounded.len() as f32 / outcome.docs.len().max(1) as f32
        } else {
            0.0
        },
        gaps: gaps(outcome.docs.len(), grounded.len(), anchored),
    };
    let resolved = resolve_requested_vault(vault_name)?;
    let vault = open_vault(&resolved)?;
    let (answer_id, seq) = append_answer_trace(&vault, vault_name, query, &report)?;
    report.answer_id = answer_id;
    report.trace_ledger_seq = seq;
    Ok(report)
}

fn grounded_cx_ids(docs: &BTreeMap<CxId, Constellation>, anchor: Option<&AnchorKind>) -> Vec<CxId> {
    docs.values()
        .filter(|cx| has_grounding(cx, anchor))
        .map(|cx| cx.cx_id)
        .collect()
}

fn citations_for(
    hits: &[Hit],
    grounded: &BTreeSet<CxId>,
    anchored: bool,
) -> Vec<KernelCitationOut> {
    hits.iter()
        .filter(|hit| !anchored || grounded.contains(&hit.cx_id))
        .take(MAX_KERNEL_CITATIONS)
        .map(|hit| KernelCitationOut {
            cx_id: hit.cx_id.to_string(),
            score: hit.score,
            grounded: grounded.contains(&hit.cx_id),
            ledger_seq: hit.provenance.seq,
            chain_hash: hex(&hit.provenance.hash),
        })
        .collect()
}

fn has_grounding(cx: &Constellation, anchor: Option<&AnchorKind>) -> bool {
    cx.anchors
        .iter()
        .any(|item| anchor.is_none_or(|kind| &item.kind == kind))
}

fn answer_text(anchored: bool, grounded_count: usize, citation_count: usize) -> String {
    if anchored {
        format!("grounded design answer over {grounded_count} anchored constellations")
    } else {
        format!("provisional design answer over {citation_count} ungrounded constellations")
    }
}

fn gaps(total: usize, grounded: usize, anchored: bool) -> Vec<String> {
    if anchored {
        let gap_count = total.saturating_sub(grounded);
        (gap_count > 0)
            .then(|| format!("grounding_gaps:{gap_count}"))
            .into_iter()
            .collect()
    } else {
        vec![
            "provisional:no grounded anchors matched; add anchors to trust this answer".to_string(),
        ]
    }
}

fn append_answer_trace(
    vault: &AsterVault,
    vault_name: &str,
    query: &str,
    report: &KernelAnswerOut,
) -> ToolResult<(String, u64)> {
    let answer_id = answer_id(vault_name, query, report);
    let payload = answer_payload(query, report)?;
    RedactionPolicy::check_payload(&payload)?;
    let ledger_ref = vault.append_ledger_entry(
        EntryKind::Answer,
        SubjectId::Query(answer_id.to_vec()),
        payload,
        ActorId::Service("calyx-mcp".to_string()),
    )?;
    vault.flush()?;
    Ok((hex(&answer_id), ledger_ref.seq))
}

fn answer_id(vault_name: &str, query: &str, report: &KernelAnswerOut) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"calyx-mcp-design-answer-v1");
    hasher.update(vault_name.as_bytes());
    hasher.update(query.as_bytes());
    hasher.update(report.trust.as_bytes());
    for citation in &report.citations {
        hasher.update(citation.cx_id.as_bytes());
        hasher.update(&citation.ledger_seq.to_be_bytes());
        hasher.update(citation.chain_hash.as_bytes());
    }
    *hasher.finalize().as_bytes()
}

fn answer_payload(query: &str, report: &KernelAnswerOut) -> ToolResult<Vec<u8>> {
    let path = report
        .citations
        .iter()
        .enumerate()
        .map(|(idx, citation)| {
            json!({
                "hop": idx,
                "cx_id": citation.cx_id,
                "score": citation.score,
                "ledger_ref": {
                    "seq": citation.ledger_seq,
                    "hash": citation.chain_hash,
                },
                "grounded": citation.grounded,
            })
        })
        .collect::<Vec<Value>>();
    let value = json!({
        "schema": "calyx-design-answer-v1",
        "complete": report.trust == "anchored",
        "expected_hops": path.len(),
        "query_hash": hex(blake3::hash(query.as_bytes()).as_bytes()),
        "trust": report.trust,
        "answer": report.answer,
        "recall": report.recall,
        "path": path,
        "grounding_gaps": report.gaps,
    });
    serde_json::to_vec(&value)
        .map_err(|error| CalyxError::ledger_corrupt(format!("encode answer trace: {error}")).into())
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}
