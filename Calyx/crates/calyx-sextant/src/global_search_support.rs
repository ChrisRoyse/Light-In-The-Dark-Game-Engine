use std::collections::{BTreeMap, BTreeSet};

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{
    Anchor, AnchorKind, AnchorValue, Clock, Constellation, CxFlags, CxId, InputRef, LedgerRef,
    Result, SlotId, SlotVector,
};
use serde::Serialize;

use crate::error::{
    CALYX_SEXTANT_GLOBAL_SEARCH_INVALID, CALYX_SEXTANT_GLOBAL_SEARCH_LIMIT, sextant_error,
};
use crate::global_search_types::{
    GlobalSearchConfig, GlobalSearchDocument, GlobalSearchHitDocument, GlobalSearchQuery,
    GlobalSearchReport, GlobalSearchSlotSpec, GlobalSearchStoredDocument,
};
use crate::index::IndexSearchHit;

pub(crate) const METADATA_CORPUS_ID: &str = "global_search_corpus_id";
pub(crate) const METADATA_DOCUMENT_ID: &str = "global_search_document_id";
const METADATA_ENTITY_KIND: &str = "global_search_entity_kind";
const METADATA_INDEXED_SLOTS: &str = "global_search_indexed_slots";

pub(crate) fn validate_config(
    config: &GlobalSearchConfig,
) -> Result<BTreeMap<SlotId, GlobalSearchSlotSpec>> {
    validate_single_line("corpus_id", &config.corpus_id)?;
    if config.panel_version == 0 {
        return Err(invalid(
            "global-search panel_version must be greater than zero",
        ));
    }
    if config.slots.is_empty() {
        return Err(invalid("global-search requires at least one slot spec"));
    }
    if config.max_k == 0 {
        return Err(invalid("global-search max_k must be greater than zero"));
    }
    let mut specs = BTreeMap::new();
    for spec in &config.slots {
        if let Some(dim) = spec.dense_dim()
            && dim == 0
        {
            return Err(invalid(format!(
                "global-search dense slot {} dim must be greater than zero",
                spec.slot()
            )));
        }
        if specs.insert(spec.slot(), spec.clone()).is_some() {
            return Err(invalid(format!(
                "duplicate global-search slot {}",
                spec.slot()
            )));
        }
    }
    for (slot, weight) in &config.slot_weights {
        if !specs.contains_key(slot) {
            return Err(invalid(format!(
                "global-search weight configured for unknown slot {slot}"
            )));
        }
        if !weight.is_finite() || *weight <= 0.0 {
            return Err(invalid(format!(
                "global-search weight for slot {slot} must be positive and finite"
            )));
        }
    }
    Ok(specs)
}

pub(crate) fn validate_document(
    document: &GlobalSearchDocument,
    specs: &BTreeMap<SlotId, GlobalSearchSlotSpec>,
) -> Result<()> {
    validate_single_line("document_id", &document.document_id)?;
    validate_non_empty("title", &document.title)?;
    validate_non_empty("body", &document.body)?;
    for tag in &document.tags {
        validate_single_line("tag", tag)?;
    }
    let mut indexed = specs.values().any(GlobalSearchSlotSpec::is_text);
    for (slot, vector) in &document.slots {
        match specs.get(slot) {
            Some(GlobalSearchSlotSpec::Dense { dim, .. }) => {
                validate_dense_vector(*slot, *dim, vector)?;
                indexed = true;
            }
            Some(GlobalSearchSlotSpec::Text { .. }) => {
                return Err(invalid(format!(
                    "text slot {slot} must be populated from document text, not a vector"
                )));
            }
            None => return Err(invalid(format!("document references unknown slot {slot}"))),
        }
    }
    if !indexed {
        return Err(invalid(format!(
            "document {:?} has no searchable text or dense slot",
            document.document_id
        )));
    }
    Ok(())
}

pub(crate) fn validate_dense_vector(slot: SlotId, dim: u32, vector: &SlotVector) -> Result<()> {
    let SlotVector::Dense { dim: got_dim, data } = vector else {
        return Err(invalid(format!(
            "global-search slot {slot} requires a dense vector"
        )));
    };
    if *got_dim != dim || data.len() != dim as usize {
        return Err(invalid(format!(
            "global-search slot {slot} expected dim {dim}, got dim {got_dim} with {} values",
            data.len()
        )));
    }
    if data.iter().any(|value| !value.is_finite()) {
        return Err(invalid(format!(
            "global-search slot {slot} vector contains NaN or Inf"
        )));
    }
    Ok(())
}

pub(crate) fn validate_query_identity(query: &GlobalSearchQuery) -> Result<()> {
    validate_single_line("query_id", &query.query_id)
}

pub(crate) fn validate_query_limits(query: &GlobalSearchQuery, max_k: usize) -> Result<()> {
    if query.k == 0 {
        return Err(invalid("global-search query k must be greater than zero"));
    }
    if query.k > max_k {
        return Err(sextant_error(
            CALYX_SEXTANT_GLOBAL_SEARCH_LIMIT,
            format!(
                "global-search k {} exceeds configured max_k {max_k}",
                query.k
            ),
        ));
    }
    if !query.min_score.is_finite() {
        return Err(invalid("global-search min_score must be finite"));
    }
    Ok(())
}

pub(crate) fn validate_single_line(field: &str, value: &str) -> Result<()> {
    validate_non_empty(field, value)?;
    if value.contains(['\n', '\r', '\t']) {
        return Err(invalid(format!("{field} must be single-line")));
    }
    Ok(())
}

pub(crate) fn indexed_slots(
    specs: &BTreeMap<SlotId, GlobalSearchSlotSpec>,
    document: &GlobalSearchDocument,
) -> Vec<SlotId> {
    specs
        .values()
        .filter_map(|spec| match spec {
            GlobalSearchSlotSpec::Text { slot } => Some(*slot),
            GlobalSearchSlotSpec::Dense { slot, .. } if document.slots.contains_key(slot) => {
                Some(*slot)
            }
            GlobalSearchSlotSpec::Dense { .. } => None,
        })
        .collect()
}

pub(crate) fn search_text(document: &GlobalSearchDocument) -> String {
    let tags = document.tags.join(" ");
    format!("{} {} {}", document.title, document.body, tags)
}

pub(crate) fn constellation_for<C>(
    vault: &AsterVault<C>,
    config: &GlobalSearchConfig,
    document: &GlobalSearchDocument,
    cx_id: CxId,
    input_bytes: &[u8],
) -> Result<Constellation>
where
    C: Clock,
{
    let mut metadata = BTreeMap::new();
    metadata.insert(METADATA_CORPUS_ID.to_string(), config.corpus_id.clone());
    metadata.insert(
        METADATA_DOCUMENT_ID.to_string(),
        document.document_id.clone(),
    );
    metadata.insert(
        METADATA_ENTITY_KIND.to_string(),
        document.entity_kind.as_str().to_string(),
    );
    metadata.insert(
        METADATA_INDEXED_SLOTS.to_string(),
        document
            .slots
            .keys()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(","),
    );
    if let Some(source_uri) = &document.source_uri {
        metadata.insert("source_uri".to_string(), source_uri.clone());
    }
    let mut hash = [0_u8; 32];
    hash.copy_from_slice(blake3::hash(input_bytes).as_bytes());
    Ok(Constellation {
        cx_id,
        vault_id: vault.vault_id(),
        panel_version: config.panel_version,
        created_at: vault.latest_seq() + 1,
        input_ref: InputRef {
            hash,
            pointer: document.source_uri.clone(),
            redacted: false,
        },
        modality: document.modality,
        slots: document.slots.clone(),
        scalars: BTreeMap::new(),
        metadata,
        anchors: vec![Anchor {
            kind: AnchorKind::Label("global_search_entity".to_string()),
            value: AnchorValue::Enum(document.entity_kind.as_str().to_string()),
            source: "calyx-sextant-global-search".to_string(),
            observed_at: vault.latest_seq() + 1,
            confidence: 1.0,
        }],
        provenance: LedgerRef {
            seq: 0,
            hash: [0_u8; 32],
        },
        flags: CxFlags::default(),
    })
}

pub(crate) fn invalid(message: impl Into<String>) -> calyx_core::CalyxError {
    sextant_error(CALYX_SEXTANT_GLOBAL_SEARCH_INVALID, message)
}

pub(crate) fn missing_example(cx_id: CxId) -> calyx_core::CalyxError {
    invalid(format!(
        "global-search example {cx_id} is missing from the configured corpus slot"
    ))
}

pub(crate) fn validate_resolved_slots(slots: &[SlotId]) -> Result<()> {
    let mut seen = BTreeSet::new();
    for slot in slots {
        if !seen.insert(*slot) {
            return Err(invalid(format!(
                "duplicate global-search query slot {slot}"
            )));
        }
    }
    Ok(())
}

fn validate_non_empty(field: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(invalid(format!("{field} must not be empty")));
    }
    Ok(())
}

#[derive(Serialize)]
pub(crate) struct CorpusLedger {
    source_of_truth: &'static str,
    corpus_id: String,
    panel_version: u32,
    slots: Vec<GlobalSearchSlotSpec>,
    document_count: usize,
    documents: Vec<GlobalSearchStoredDocument>,
    indexed_slot_counts: BTreeMap<SlotId, usize>,
    base_rows_after_ingest: usize,
    graph_rows_before_ledger: usize,
}

impl CorpusLedger {
    pub(crate) fn new<C>(
        vault: &AsterVault<C>,
        config: &GlobalSearchConfig,
        documents: &BTreeMap<CxId, GlobalSearchStoredDocument>,
        indexed_slot_counts: &BTreeMap<SlotId, usize>,
    ) -> Result<Self>
    where
        C: Clock,
    {
        let seq = vault.latest_seq();
        Ok(Self {
            source_of_truth: "Aster Base CF constellation rows plus Graph CF global-search corpus ledger",
            corpus_id: config.corpus_id.clone(),
            panel_version: config.panel_version,
            slots: config.slots.clone(),
            document_count: documents.len(),
            documents: documents.values().cloned().collect(),
            indexed_slot_counts: indexed_slot_counts.clone(),
            base_rows_after_ingest: vault.scan_cf_at(seq, ColumnFamily::Base)?.len(),
            graph_rows_before_ledger: vault.scan_cf_at(seq, ColumnFamily::Graph)?.len(),
        })
    }
}

#[derive(Serialize)]
pub(crate) struct QueryLedger {
    source_of_truth: &'static str,
    status: &'static str,
    corpus_id: String,
    query_id: String,
    query: GlobalSearchQuery,
    resolved_slots: Vec<SlotId>,
    per_slot_hits: BTreeMap<SlotId, Vec<IndexSearchHit>>,
    hit_documents: Vec<GlobalSearchHitDocument>,
    error: Option<ErrorLedger>,
}

impl QueryLedger {
    pub(crate) fn success(
        corpus_id: &str,
        query: &GlobalSearchQuery,
        report: &GlobalSearchReport,
    ) -> Self {
        Self {
            source_of_truth: "Aster Graph CF global-search query ledger",
            status: "success",
            corpus_id: corpus_id.to_string(),
            query_id: query.query_id.clone(),
            query: query.clone(),
            resolved_slots: report.resolved_slots.clone(),
            per_slot_hits: report.per_slot_hits.clone(),
            hit_documents: report.hit_documents.clone(),
            error: None,
        }
    }

    pub(crate) fn failure(
        corpus_id: &str,
        query: &GlobalSearchQuery,
        error: &calyx_core::CalyxError,
    ) -> Self {
        Self {
            source_of_truth: "Aster Graph CF global-search query ledger",
            status: "failure",
            corpus_id: corpus_id.to_string(),
            query_id: query.query_id.clone(),
            query: query.clone(),
            resolved_slots: Vec::new(),
            per_slot_hits: BTreeMap::new(),
            hit_documents: Vec::new(),
            error: Some(ErrorLedger {
                code: error.code.to_string(),
                message: error.message.clone(),
                remediation: error.remediation.to_string(),
            }),
        }
    }
}

#[derive(Serialize)]
struct ErrorLedger {
    code: String,
    message: String,
    remediation: String,
}
