//! Editor-wide semantic and cross-modal global search.

use std::collections::{BTreeMap, BTreeSet};

use calyx_aster::cf::{ColumnFamily, base_key};
use calyx_aster::vault::AsterVault;
use calyx_core::{Clock, CxId, Result, SlotId, SlotVector, VaultStore};

use crate::error::{
    CALYX_SEXTANT_GLOBAL_SEARCH_EMPTY_CORPUS, CALYX_SEXTANT_GLOBAL_SEARCH_NO_RELEVANT_HITS,
    sextant_error,
};
use crate::fusion::profiles;
use crate::fusion::{FusionContext, FusionStrategy};
use crate::global_search_store::{
    CORPUS_LEDGER_COLUMN, GlobalSearchLedgerReadback, QUERY_LEDGER_COLUMN, corpus_row, query_row,
    write_json_ledger,
};
use crate::global_search_support::{
    CorpusLedger, METADATA_DOCUMENT_ID, QueryLedger, constellation_for, indexed_slots, invalid,
    missing_example, search_text, validate_config, validate_dense_vector, validate_document,
    validate_query_identity, validate_query_limits, validate_resolved_slots,
};
use crate::global_search_types::{
    GlobalSearchConfig, GlobalSearchDocument, GlobalSearchHitDocument, GlobalSearchQuery,
    GlobalSearchReport, GlobalSearchSlotSpec, GlobalSearchStoredDocument,
};
use crate::hit::{FreshnessTag, Hit, ProvenanceSource};
use crate::index::{HnswIndex, InvertedIndex};
use crate::search::SearchEngine;
use crate::slot_index_map::SlotIndexMap;
use crate::util::{event_time_secs_from_ts, hex32};

pub use crate::global_search_types::{
    GlobalSearchEntityKind, GlobalSearchSlotSpec as GlobalSearchSlot,
};

#[derive(Clone)]
pub struct GlobalSearchIndex {
    config: GlobalSearchConfig,
    engine: SearchEngine,
    documents: BTreeMap<CxId, GlobalSearchStoredDocument>,
    corpus_readback: GlobalSearchLedgerReadback,
}

impl GlobalSearchIndex {
    pub fn build<C>(
        vault: &AsterVault<C>,
        config: GlobalSearchConfig,
        documents: Vec<GlobalSearchDocument>,
    ) -> Result<Self>
    where
        C: Clock,
    {
        let slot_specs = validate_config(&config)?;
        if documents.is_empty() {
            return Err(sextant_error(
                CALYX_SEXTANT_GLOBAL_SEARCH_EMPTY_CORPUS,
                "global-search corpus is empty",
            ));
        }
        let indexes = register_indexes(&config)?;
        let mut engine = SearchEngine::new(indexes);
        let mut seen_document_ids = BTreeSet::new();
        let mut stored_docs = BTreeMap::new();
        let mut indexed_slot_counts = BTreeMap::<SlotId, usize>::new();
        for document in documents {
            validate_document(&document, &slot_specs)?;
            if !seen_document_ids.insert(document.document_id.clone()) {
                return Err(invalid(format!(
                    "duplicate global-search document_id {:?}",
                    document.document_id
                )));
            }
            let indexed = ingest_document(
                vault,
                &config,
                &slot_specs,
                &mut engine,
                &document,
                &mut indexed_slot_counts,
            )?;
            if stored_docs.insert(indexed.cx_id, indexed).is_some() {
                return Err(invalid("duplicate global-search CxId after ingest"));
            }
        }
        for spec in &config.slots {
            let count = indexed_slot_counts.get(&spec.slot()).copied().unwrap_or(0);
            if count == 0 {
                return Err(invalid(format!(
                    "global-search slot {} indexed zero documents",
                    spec.slot()
                )));
            }
        }
        let ledger = CorpusLedger::new(vault, &config, &stored_docs, &indexed_slot_counts)?;
        let corpus_readback = write_json_ledger(
            vault,
            &corpus_row(&config.corpus_id),
            CORPUS_LEDGER_COLUMN,
            &ledger,
        )?;
        Ok(Self {
            config,
            engine,
            documents: stored_docs,
            corpus_readback,
        })
    }

    pub fn corpus_readback(&self) -> &GlobalSearchLedgerReadback {
        &self.corpus_readback
    }

    pub fn documents(&self) -> &BTreeMap<CxId, GlobalSearchStoredDocument> {
        &self.documents
    }

    pub fn search<C>(
        &self,
        vault: &AsterVault<C>,
        query: GlobalSearchQuery,
    ) -> Result<GlobalSearchReport>
    where
        C: Clock,
    {
        validate_query_identity(&query)?;
        match self.execute_query(&query) {
            Ok(mut report) => {
                let ledger = QueryLedger::success(&self.config.corpus_id, &query, &report);
                report.ledger_readback = write_json_ledger(
                    vault,
                    &query_row(&self.config.corpus_id, &query.query_id),
                    QUERY_LEDGER_COLUMN,
                    &ledger,
                )?;
                Ok(report)
            }
            Err(error) => {
                let ledger = QueryLedger::failure(&self.config.corpus_id, &query, &error);
                write_json_ledger(
                    vault,
                    &query_row(&self.config.corpus_id, &query.query_id),
                    QUERY_LEDGER_COLUMN,
                    &ledger,
                )?;
                Err(error)
            }
        }
    }

    fn execute_query(&self, query: &GlobalSearchQuery) -> Result<GlobalSearchReport> {
        validate_query_limits(query, self.config.max_k)?;
        let resolved_slots = self.resolve_query_slots(query)?;
        let effective_text = self.effective_query_text(query)?;
        let mut per_slot_hits = BTreeMap::new();
        for slot in &resolved_slots {
            let spec = self.slot_spec(*slot)?;
            let hits = match spec {
                GlobalSearchSlotSpec::Text { .. } => {
                    if effective_text.trim().is_empty() {
                        return Err(invalid(format!(
                            "text query is required for global-search text slot {slot}"
                        )));
                    }
                    self.engine
                        .indexes
                        .search_text(*slot, &effective_text, query.k)?
                }
                GlobalSearchSlotSpec::Dense { dim, .. } => {
                    let vector = self.query_vector_for_slot(query, *slot, *dim)?;
                    self.engine.indexes.search(*slot, &vector, query.k, None)?
                }
            };
            per_slot_hits.insert(*slot, hits);
        }
        let context = FusionContext {
            k: query.k,
            explain: query.explain,
            strategy: self.config.fusion.clone(),
            weights: self.weights_for_slots(&resolved_slots)?,
            stage1_slots: resolved_slots
                .iter()
                .filter(|slot| {
                    self.slot_spec(**slot)
                        .is_ok_and(GlobalSearchSlotSpec::is_text)
                })
                .copied()
                .collect(),
        };
        let mut hits = crate::fusion::fuse(&per_slot_hits, &context);
        self.attach_stored_state(&mut hits)?;
        hits.retain(|hit| hit_meets_min_score(hit, query.min_score));
        if hits.is_empty() {
            let max_score = per_slot_hits
                .values()
                .flat_map(|hits| hits.iter().map(|hit| hit.score))
                .fold(f32::NEG_INFINITY, f32::max);
            return Err(sextant_error(
                CALYX_SEXTANT_GLOBAL_SEARCH_NO_RELEVANT_HITS,
                format!(
                    "global-search query {:?} produced no hit at min_score {}; max raw slot score was {}",
                    query.query_id, query.min_score, max_score
                ),
            ));
        }
        for (rank, hit) in hits.iter_mut().enumerate() {
            hit.rank = rank + 1;
        }
        let hit_documents = hits
            .iter()
            .map(|hit| self.hit_document(hit.cx_id))
            .collect::<Result<Vec<_>>>()?;
        Ok(GlobalSearchReport {
            corpus_id: self.config.corpus_id.clone(),
            query_id: query.query_id.clone(),
            resolved_slots,
            per_slot_hits,
            hits,
            hit_documents,
            ledger_readback: empty_readback(),
        })
    }

    fn resolve_query_slots(&self, query: &GlobalSearchQuery) -> Result<Vec<SlotId>> {
        let slots = if query.slots.is_empty() {
            self.config
                .slots
                .iter()
                .map(GlobalSearchSlotSpec::slot)
                .collect()
        } else {
            query.slots.clone()
        };
        validate_resolved_slots(&slots)?;
        for slot in &slots {
            self.slot_spec(*slot)?;
        }
        Ok(slots)
    }

    fn effective_query_text(&self, query: &GlobalSearchQuery) -> Result<String> {
        if !query.text.trim().is_empty() {
            return Ok(query.text.clone());
        }
        let Some(cx_id) = query.example_cx_id else {
            return Ok(String::new());
        };
        Ok(self
            .documents
            .get(&cx_id)
            .ok_or_else(|| missing_example(cx_id))?
            .search_text
            .clone())
    }

    fn query_vector_for_slot(
        &self,
        query: &GlobalSearchQuery,
        slot: SlotId,
        dim: u32,
    ) -> Result<SlotVector> {
        if let Some(vector) = query.vectors.get(&slot) {
            validate_dense_vector(slot, dim, vector)?;
            return Ok(vector.clone());
        }
        let Some(example) = query.example_cx_id else {
            return Err(invalid(format!(
                "dense global-search slot {slot} requires a slot-aware query vector or example"
            )));
        };
        let vector = self
            .engine
            .indexes
            .vector(slot, example)?
            .ok_or_else(|| missing_example(example))?;
        validate_dense_vector(slot, dim, &vector)?;
        Ok(vector)
    }

    fn weights_for_slots(&self, slots: &[SlotId]) -> Result<BTreeMap<SlotId, f32>> {
        let weights = if self.config.slot_weights.is_empty() {
            match &self.config.fusion {
                FusionStrategy::WeightedRrf { profile } => profiles::lookup(*profile)
                    .map(|profile| profile.weights)
                    .ok_or_else(|| invalid(format!("unknown RRF profile {profile:?}")))?,
                _ => BTreeMap::new(),
            }
        } else {
            self.config.slot_weights.clone()
        };
        if matches!(self.config.fusion, FusionStrategy::WeightedRrf { .. }) {
            for slot in slots {
                let weight = weights.get(slot).copied().unwrap_or(0.0);
                if !weight.is_finite() || weight <= 0.0 {
                    return Err(invalid(format!(
                        "weighted global search requires a positive finite weight for slot {slot}"
                    )));
                }
            }
        }
        Ok(weights)
    }

    fn slot_spec(&self, slot: SlotId) -> Result<&GlobalSearchSlotSpec> {
        self.config
            .slots
            .iter()
            .find(|spec| spec.slot() == slot)
            .ok_or_else(|| invalid(format!("global-search slot {slot} is not configured")))
    }

    fn attach_stored_state(&self, hits: &mut [Hit]) -> Result<()> {
        let stats = self.engine.indexes.stats();
        let built_at = stats
            .iter()
            .map(|stats| stats.built_at_seq)
            .min()
            .unwrap_or_default();
        let base_seq = stats
            .iter()
            .map(|stats| stats.base_seq)
            .max()
            .unwrap_or_default();
        for hit in hits {
            let cx = self.engine.constellation(hit.cx_id).ok_or_else(|| {
                sextant_error(
                    crate::error::CALYX_SEXTANT_PROVENANCE_MISSING,
                    format!(
                        "stored constellation missing for global-search hit {}",
                        hit.cx_id
                    ),
                )
            })?;
            hit.provenance = cx.provenance.clone();
            hit.provenance_source = ProvenanceSource::Stored;
            hit.freshness = FreshnessTag::stale_ok(built_at, base_seq);
            hit.event_time_secs = event_time_secs_from_ts(cx.created_at);
            if let Some(explain) = &mut hit.explain {
                explain.provenance_hex = hex32(&hit.provenance.hash);
                explain.per_lens_count = hit.per_lens.len();
            }
        }
        Ok(())
    }

    fn hit_document(&self, cx_id: CxId) -> Result<GlobalSearchHitDocument> {
        let doc = self.documents.get(&cx_id).ok_or_else(|| {
            sextant_error(
                crate::error::CALYX_SEXTANT_PROVENANCE_MISSING,
                format!("global-search document metadata missing for hit {cx_id}"),
            )
        })?;
        Ok(GlobalSearchHitDocument {
            cx_id,
            document_id: doc.document_id.clone(),
            title: doc.title.clone(),
            entity_kind: doc.entity_kind,
            modality: doc.modality,
        })
    }
}

fn ingest_document<C>(
    vault: &AsterVault<C>,
    config: &GlobalSearchConfig,
    slot_specs: &BTreeMap<SlotId, GlobalSearchSlotSpec>,
    engine: &mut SearchEngine,
    document: &GlobalSearchDocument,
    indexed_slot_counts: &mut BTreeMap<SlotId, usize>,
) -> Result<GlobalSearchStoredDocument>
where
    C: Clock,
{
    let input_bytes = serde_json::to_vec(document).map_err(|error| {
        invalid(format!(
            "serialize global-search document {:?}: {error}",
            document.document_id
        ))
    })?;
    let cx_id = vault.cx_id_for_input(&input_bytes, config.panel_version);
    let text = search_text(document);
    let indexed = indexed_slots(slot_specs, document);
    let constellation = constellation_for(vault, config, document, cx_id, &input_bytes)?;
    let stored_id = vault.put(constellation)?;
    if stored_id != cx_id {
        return Err(invalid("vault returned an unexpected global-search CxId"));
    }
    let seq = vault.snapshot();
    let stored = vault.get(cx_id, seq)?;
    let base_present = vault
        .read_cf_at(seq, ColumnFamily::Base, &base_key(cx_id))?
        .is_some();
    if !base_present {
        return Err(invalid(format!(
            "Base CF row missing after global-search ingest for {cx_id}"
        )));
    }
    if stored.metadata_value(METADATA_DOCUMENT_ID) != Some(document.document_id.as_str()) {
        return Err(invalid(format!(
            "stored global-search metadata mismatch for {cx_id}"
        )));
    }
    for spec in slot_specs.values() {
        match spec {
            GlobalSearchSlotSpec::Text { slot } => {
                engine.indexes.insert_text(*slot, cx_id, &text, seq)?;
                *indexed_slot_counts.entry(*slot).or_default() += 1;
            }
            GlobalSearchSlotSpec::Dense { slot, .. } => {
                if let Some(vector) = stored.slots.get(slot) {
                    engine.indexes.insert(*slot, cx_id, vector.clone(), seq)?;
                    *indexed_slot_counts.entry(*slot).or_default() += 1;
                }
            }
        }
    }
    engine.put_constellation(stored);
    Ok(GlobalSearchStoredDocument {
        cx_id,
        document_id: document.document_id.clone(),
        title: document.title.clone(),
        entity_kind: document.entity_kind,
        modality: document.modality,
        indexed_slots: indexed,
        search_text: text,
        tags: document.tags.clone(),
        source_uri: document.source_uri.clone(),
    })
}

fn register_indexes(config: &GlobalSearchConfig) -> Result<SlotIndexMap> {
    let indexes = SlotIndexMap::new();
    for spec in &config.slots {
        match spec {
            GlobalSearchSlotSpec::Text { slot } => indexes.register(InvertedIndex::new(*slot))?,
            GlobalSearchSlotSpec::Dense { slot, dim } => indexes.register(HnswIndex::new(
                *slot,
                *dim,
                config.seed ^ u64::from(slot.get()),
            ))?,
        }
    }
    Ok(indexes)
}

fn empty_readback() -> GlobalSearchLedgerReadback {
    GlobalSearchLedgerReadback {
        seq: 0,
        graph_rows: 0,
        cell_key_hex: String::new(),
        index_key_hex: String::new(),
        blake3: String::new(),
        bytes_len: 0,
    }
}

fn hit_meets_min_score(hit: &Hit, min_score: f32) -> bool {
    min_score <= 0.0 || hit.per_lens.iter().any(|lens| lens.raw_score >= min_score)
}
