//! ONE help path (#900): a context-aware "How do I...?" assistant grounded in
//! Calyx semantic search over the current project + docs corpus.
//!
//! This module is the engine-side help engine. It reuses the existing engine
//! Calyx keyword semantic surfaces (`calyx_semantic`) -- the same grounded,
//! provenance-carrying retrieval the content browser uses -- over the authored
//! help corpus (`calyx_help_corpus`). There is NO cloud LLM here (#1717): the
//! answer is a deterministic, grounded summary that CITES the real docs/entities
//! it came from. When the Calyx substrate is unavailable the engine fails LOUD
//! with a `CALYX_HELP_SUBSTRATE_UNAVAILABLE` reason (#1866) -- never a stub.

use litd_hash::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub use crate::calyx_help_corpus::{
    HELP_GUIDE_ADD_UNIT_ABILITY, HELP_GUIDE_SOURCE_PREFIX, help_corpus,
};
use crate::{
    calyx_content::{EngineCalyxContentError, EngineCalyxContentStore, EngineContentRecord},
    calyx_persistence::EngineCalyxDatabase,
    calyx_semantic::{
        EngineCalyxSemanticError, EngineCalyxSemanticHit, EngineCalyxSemanticIndex,
        EngineCalyxSemanticIndexReadback, build_engine_calyx_semantic_index,
        query_engine_calyx_semantic_index, store_engine_calyx_semantic_index,
    },
};

pub const ENGINE_CALYX_HELP_ANSWER_SCHEMA: &str = "litd.engine.calyx_help_answer.v1";
pub const ENGINE_CALYX_HELP_INDEX_ID: &str = "litd-editor-help-corpus";
/// A help answer is grounded only if the retrieval returns at least this many
/// real, cited hits. Below it the assistant refuses (never a stub answer).
pub const ENGINE_CALYX_HELP_MIN_GROUNDING_HITS: usize = 1;
pub const ENGINE_CALYX_HELP_DEFAULT_LIMIT: usize = 5;
pub const ENGINE_CALYX_HELP_UNGROUNDED_CODE: &str = "CALYX_HELP_UNGROUNDED";
pub const ENGINE_CALYX_HELP_SUBSTRATE_UNAVAILABLE_CODE: &str = "CALYX_HELP_SUBSTRATE_UNAVAILABLE";

/// The editor context that makes the query context-aware: the active panel and
/// the current selection are folded into the retrieval query so the same
/// "How do I...?" phrasing surfaces the guide relevant to what the user is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelpContext {
    pub question: String,
    pub active_panel: String,
    pub selection: Option<String>,
}

impl HelpContext {
    pub fn new(
        question: impl Into<String>,
        active_panel: impl Into<String>,
        selection: Option<String>,
    ) -> Self {
        Self {
            question: question.into(),
            active_panel: active_panel.into(),
            selection: selection.filter(|value| !value.trim().is_empty()),
        }
    }

    /// The retrieval query: the question augmented with the active panel and the
    /// selection so context steers the grounded search.
    pub fn augmented_query(&self) -> String {
        let mut query = self.question.trim().to_string();
        if !self.active_panel.trim().is_empty() {
            query.push(' ');
            query.push_str(self.active_panel.trim());
        }
        if let Some(selection) = &self.selection {
            query.push(' ');
            query.push_str(selection.trim());
        }
        query
    }

    fn validate(&self) -> Result<(), EngineHelpError> {
        if self.question.trim().is_empty() {
            return Err(EngineHelpError::InvalidInput {
                field: "question".to_string(),
                reason: "help question must be non-empty".to_string(),
            });
        }
        Ok(())
    }
}

/// One cited source behind an answer: the real doc/entity a hit came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelpCitation {
    pub title: String,
    pub kind: String,
    pub content_id: String,
    pub source_path: String,
    pub input_sha256: String,
    pub score: u32,
    pub matched_terms: Vec<String>,
    pub is_guide: bool,
}

/// The grounded answer surfaced to the editor help panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelpAnswer {
    pub schema: String,
    pub question: String,
    pub augmented_query: String,
    pub active_panel: String,
    pub selection: Option<String>,
    pub grounded: bool,
    pub refused: bool,
    pub refusal_code: Option<String>,
    pub primary_title: String,
    pub primary_source_path: String,
    pub summary: String,
    pub citation_count: usize,
    pub citations: Vec<HelpCitation>,
    pub index_fingerprint: String,
    pub fused_result_fingerprint: String,
    pub answer_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EngineHelpError {
    #[error("help invalid input: field {field}: {reason}")]
    InvalidInput { field: String, reason: String },
    #[error("help unavailable: {reason}")]
    Unavailable { code: String, reason: String },
    #[error("help content error: {0}")]
    Content(String),
    #[error("help semantic error: {0}")]
    Semantic(String),
}

impl EngineHelpError {
    /// The exact human reason to render in the "help unavailable: <reason>"
    /// state, regardless of which failure produced it.
    pub fn unavailable_reason(&self) -> String {
        match self {
            Self::Unavailable { reason, .. } => reason.clone(),
            other => other.to_string(),
        }
    }
}

/// Build (and persist into the Calyx Aster vault) the help semantic index from a
/// corpus. Every record is measured + lowered through the real content pipeline
/// (`put_content`), so hits carry real provenance. If the substrate cannot
/// measure/persist, this fails LOUD as [`EngineHelpError::Unavailable`] (#1866).
pub fn build_help_index(
    store: &EngineCalyxContentStore,
    database: &EngineCalyxDatabase,
    corpus: &[EngineContentRecord],
    index_id: &str,
) -> Result<EngineCalyxSemanticIndexReadback, EngineHelpError> {
    if corpus.is_empty() {
        return Err(EngineHelpError::InvalidInput {
            field: "corpus".to_string(),
            reason: "help corpus must contain at least one document".to_string(),
        });
    }
    let mut readbacks = Vec::with_capacity(corpus.len());
    for record in corpus {
        readbacks.push(store.put_content(record).map_err(map_content_error)?);
    }
    let index =
        build_engine_calyx_semantic_index(index_id, &readbacks).map_err(map_semantic_error)?;
    store_engine_calyx_semantic_index(database, &index).map_err(map_semantic_error)
}

/// Answer a context-aware help question against a built help index. Returns a
/// grounded, cited [`HelpAnswer`]; if retrieval cannot ground the question the
/// answer is a loud refusal (`refused = true`, `CALYX_HELP_UNGROUNDED`), never a
/// stub. Callers MUST treat `refused`/`grounded` as load-bearing.
pub fn answer_help_question(
    index: &EngineCalyxSemanticIndex,
    context: &HelpContext,
    limit: usize,
    min_grounding_hits: usize,
) -> Result<HelpAnswer, EngineHelpError> {
    context.validate()?;
    if limit == 0 {
        return Err(EngineHelpError::InvalidInput {
            field: "limit".to_string(),
            reason: "help retrieval limit must be > 0".to_string(),
        });
    }
    if min_grounding_hits == 0 {
        return Err(EngineHelpError::InvalidInput {
            field: "min_grounding_hits".to_string(),
            reason: "help grounding threshold must be > 0".to_string(),
        });
    }
    let augmented_query = context.augmented_query();
    let query = query_engine_calyx_semantic_index(index, &augmented_query, limit)
        .map_err(map_query_error)?;
    let grounded = query.hits.len() >= min_grounding_hits
        && query.hits.first().map(|hit| hit.score > 0).unwrap_or(false);
    let answer = if grounded {
        grounded_answer(
            context,
            &augmented_query,
            index,
            &query.hits,
            &query.fused_result_fingerprint,
        )
    } else {
        refused_answer(
            context,
            &augmented_query,
            index,
            &query.fused_result_fingerprint,
        )
    };
    Ok(answer)
}

fn grounded_answer(
    context: &HelpContext,
    augmented_query: &str,
    index: &EngineCalyxSemanticIndex,
    hits: &[EngineCalyxSemanticHit],
    fused_result_fingerprint: &str,
) -> HelpAnswer {
    let citations = hits.iter().map(citation_from_hit).collect::<Vec<_>>();
    // Prefer the highest-scored guide as the primary answer so "How do I...?"
    // surfaces the how-to doc, not a raw entity; fall back to the top hit.
    let primary = citations
        .iter()
        .filter(|citation| citation.is_guide)
        .max_by_key(|citation| citation.score)
        .or_else(|| citations.first())
        .cloned()
        .unwrap_or_else(HelpCitation::empty);
    let summary = format!(
        "Grounded help for \"{}\": start with \"{}\" ({}). {} cited source(s) from the project help corpus.",
        context.question.trim(),
        primary.title,
        primary.source_path,
        citations.len()
    );
    finalize(HelpAnswer {
        schema: ENGINE_CALYX_HELP_ANSWER_SCHEMA.to_string(),
        question: context.question.trim().to_string(),
        augmented_query: augmented_query.to_string(),
        active_panel: context.active_panel.trim().to_string(),
        selection: context.selection.clone(),
        grounded: true,
        refused: false,
        refusal_code: None,
        primary_title: primary.title.clone(),
        primary_source_path: primary.source_path.clone(),
        summary,
        citation_count: citations.len(),
        citations,
        index_fingerprint: index.index_fingerprint.clone(),
        fused_result_fingerprint: fused_result_fingerprint.to_string(),
        answer_fingerprint: String::new(),
    })
}

fn refused_answer(
    context: &HelpContext,
    augmented_query: &str,
    index: &EngineCalyxSemanticIndex,
    fused_result_fingerprint: &str,
) -> HelpAnswer {
    finalize(HelpAnswer {
        schema: ENGINE_CALYX_HELP_ANSWER_SCHEMA.to_string(),
        question: context.question.trim().to_string(),
        augmented_query: augmented_query.to_string(),
        active_panel: context.active_panel.trim().to_string(),
        selection: context.selection.clone(),
        grounded: false,
        refused: true,
        refusal_code: Some(ENGINE_CALYX_HELP_UNGROUNDED_CODE.to_string()),
        primary_title: String::new(),
        primary_source_path: String::new(),
        summary: format!(
            "No grounded help matched \"{}\". Nothing in the project help corpus covers it yet -- rephrase or add a how-to guide.",
            context.question.trim()
        ),
        citation_count: 0,
        citations: Vec::new(),
        index_fingerprint: index.index_fingerprint.clone(),
        fused_result_fingerprint: fused_result_fingerprint.to_string(),
        answer_fingerprint: String::new(),
    })
}

fn citation_from_hit(hit: &EngineCalyxSemanticHit) -> HelpCitation {
    let reference = hit.provenance_refs.first();
    let source_path = reference
        .map(|reference| reference.source_path.clone())
        .unwrap_or_default();
    // A how-to guide is recognized by its canonical help source prefix, so a
    // citation can label it "guide" without a dedicated content-kind variant.
    let is_guide = source_path.starts_with(HELP_GUIDE_SOURCE_PREFIX);
    HelpCitation {
        title: hit.display_name.clone(),
        kind: if is_guide {
            "guide".to_string()
        } else {
            hit.kind.as_str().to_string()
        },
        content_id: hit.id.clone(),
        source_path,
        input_sha256: reference
            .map(|reference| reference.input_sha256.clone())
            .unwrap_or_else(|| hit.source_fingerprint.clone()),
        score: hit.score,
        matched_terms: hit.matched_terms.clone(),
        is_guide,
    }
}

impl HelpCitation {
    fn empty() -> Self {
        Self {
            title: String::new(),
            kind: String::new(),
            content_id: String::new(),
            source_path: String::new(),
            input_sha256: String::new(),
            score: 0,
            matched_terms: Vec::new(),
            is_guide: false,
        }
    }
}

fn finalize(mut answer: HelpAnswer) -> HelpAnswer {
    answer.answer_fingerprint = answer_fingerprint(&answer);
    answer
}

fn answer_fingerprint(answer: &HelpAnswer) -> String {
    let bytes = serde_json::to_vec(&json!({
        "schema": answer.schema,
        "question": answer.question,
        "augmented_query": answer.augmented_query,
        "grounded": answer.grounded,
        "refused": answer.refused,
        "refusal_code": answer.refusal_code,
        "primary_source_path": answer.primary_source_path,
        "citations": answer.citations,
        "index_fingerprint": answer.index_fingerprint,
    }))
    .unwrap_or_default();
    sha256_hex(&bytes)
}

fn map_content_error(error: EngineCalyxContentError) -> EngineHelpError {
    match error {
        EngineCalyxContentError::InvalidContent { field, reason } => {
            EngineHelpError::InvalidInput { field, reason }
        }
        substrate @ (EngineCalyxContentError::Measurement { .. }
        | EngineCalyxContentError::Persistence(_)) => EngineHelpError::Unavailable {
            code: ENGINE_CALYX_HELP_SUBSTRATE_UNAVAILABLE_CODE.to_string(),
            reason: substrate.to_string(),
        },
        other => EngineHelpError::Content(other.to_string()),
    }
}

fn map_semantic_error(error: EngineCalyxSemanticError) -> EngineHelpError {
    match error {
        EngineCalyxSemanticError::InvalidInput { field, reason } => {
            EngineHelpError::InvalidInput { field, reason }
        }
        EngineCalyxSemanticError::Persistence(inner) => EngineHelpError::Unavailable {
            code: ENGINE_CALYX_HELP_SUBSTRATE_UNAVAILABLE_CODE.to_string(),
            reason: inner.to_string(),
        },
        other => EngineHelpError::Semantic(other.to_string()),
    }
}

fn map_query_error(error: EngineCalyxSemanticError) -> EngineHelpError {
    match error {
        EngineCalyxSemanticError::InvalidInput { field, reason } => {
            EngineHelpError::InvalidInput { field, reason }
        }
        other => EngineHelpError::Semantic(other.to_string()),
    }
}

#[cfg(test)]
#[path = "calyx_help_tests.rs"]
mod tests;
