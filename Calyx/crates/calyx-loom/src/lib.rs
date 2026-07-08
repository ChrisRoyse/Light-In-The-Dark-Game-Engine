//! Loom DDA cross-term and agreement-graph engine.

pub mod abundance;
pub mod agreement_graph;
pub mod blind_spot;
mod blind_spot_support;
pub mod content_graph;
pub mod cross_term;
pub mod error;
pub mod lru_cache;
pub mod materialization;
pub mod reactive;
pub mod recurrence;
pub mod structured_agreement;
mod structured_agreement_report;
pub mod structured_assoc;
mod structured_assoc_report;
mod structured_assoc_support;
pub mod structured_domain;
mod structured_report;
mod structured_sketch;

pub use abundance::{
    AbundanceReport, CeilingEstimate, NeffEstimate, cross_term_upper_bound, dda_signal_yield,
    meaning_compression_yield,
};
pub use agreement_graph::{AgreementEdge, LoomStore};
pub use blind_spot::{
    BlindSpotAlert, BlindSpotAlertRow, BlindSpotMaterializationCommit,
    BlindSpotMaterializationConfig, BlindSpotObservation, BlindSpotReport, Severity,
    blind_spot_alert_key, blind_spot_report_key, decode_blind_spot_alert, decode_blind_spot_report,
    detect_blind_spot, materialize_blind_spot_alerts,
};
pub use content_graph::{
    CONTENT_GRAPH_COLLECTION, CONTENT_GRAPH_DUPLICATE_EDGE, CONTENT_GRAPH_SIMILAR_EDGE,
    ContentGraphConfig, ContentGraphImportReport, ContentGraphItem, ContentRelationshipEdge,
    ContentRelationshipKind, SlotAgreement, content_item_from_constellation,
    import_content_graph_item, more_like_this,
};
pub use cross_term::{
    CrossTermKey, CrossTermKind, CrossTermValue, SignalProvenanceTag, agreement_batch_cpu,
    agreement_batch_gpu, agreement_scalar, agreement_weight, concat_vec, delta_vec,
    interaction_vec,
};
pub use error::{
    CALYX_LOOM_AGREEMENT_GRAPH_EMPTY, CALYX_LOOM_BLIND_SPOT_EMPTY,
    CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG, CALYX_LOOM_BLIND_SPOT_INVALID_OBSERVATION,
    CALYX_LOOM_BLIND_SPOT_VERIFY_FAILED, CALYX_LOOM_CONTENT_GRAPH_INVALID_CONFIG,
    CALYX_LOOM_CONTENT_GRAPH_INVALID_ITEM, CALYX_LOOM_CONTENT_GRAPH_ITEM_EXISTS,
    CALYX_LOOM_CONTENT_GRAPH_ITEM_MISSING, CALYX_LOOM_CONTENT_GRAPH_ROW_CORRUPT,
    CALYX_LOOM_CONTENT_GRAPH_VERIFY_FAILED, CALYX_LOOM_DIM_MISMATCH, CALYX_LOOM_DOMAIN_INVALID,
    CALYX_LOOM_ENTITY_ASSOC_GRAPH_EMPTY, CALYX_LOOM_ENTITY_ASSOC_INVALID_CONFIG,
    CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN, CALYX_LOOM_ENTITY_ASSOC_VERIFY_FAILED,
    CALYX_LOOM_FORGE_UNAVAILABLE, CALYX_LOOM_NON_FINITE_VECTOR, CALYX_LOOM_SERIES_READ_ERROR,
    CALYX_LOOM_SLOT_MISSING, CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH, CALYX_LOOM_TEMPORAL_BATCH_EMPTY,
    CALYX_LOOM_TEMPORAL_BATCH_INVALID_CONFIG, CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR,
    CALYX_LOOM_TEMPORAL_BATCH_VERIFY_FAILED, CALYX_LOOM_TEMPORAL_XTERM_CORRUPT,
    CALYX_LOOM_UNSUPPORTED_VECTOR_SHAPE, CALYX_LOOM_ZERO_NORM_VECTOR, CALYX_REACTIVE_CYCLE_GUARDED,
    CALYX_REACTIVE_DRAIN_OVERFLOW, CALYX_REACTIVE_NOTIFICATION_INVALID_INPUT,
    CALYX_REACTIVE_QUEUE_FULL, CALYX_REACTIVE_REGISTRY_FULL, CALYX_REACTIVE_ROW_CORRUPT,
    CALYX_REACTIVE_SIGNAL_UNAVAILABLE, CALYX_REACTIVE_SUBSCRIPTION_NOT_FOUND,
    CALYX_RECURRENCE_CONTEXT_TOO_LARGE, CALYX_RECURRENCE_INVALID_RETENTION, loom_error,
};
pub use lru_cache::LruCache;
pub use materialization::{
    MaterializationAction, MaterializationPlan, PairGainGate, StaticPairGainGate, plan_cross_terms,
    plan_cross_terms_checked,
};
pub use reactive::{
    AgreementDriftSignals, AgreementDriftTracker, AuditEntry, AuditLog, BoundedQueue,
    DEFAULT_MAX_DRAIN_BUF, DEFAULT_MAX_SUBSCRIPTIONS, NoveltyVerdict, ReactiveEngine,
    ReactiveIngestNotificationReport, ReactiveRowKey, ReactiveRowKind, ReactiveSignalSet,
    ReactiveSignals, RecurrenceSignals, SubscriptionDelta, SubscriptionHandle, SubscriptionId,
    SubscriptionStore, TriggerCondition, TriggerDef, TriggerFired, TriggerId, TriggerRegistry,
    WardNoveltySignals, decode_audit_entry, decode_trigger_fired,
    evaluate_post_ingest_notifications, reactive_audit_key, reactive_audit_prefix,
    reactive_fired_key, reactive_row_key,
};
pub use recurrence::{
    LeadLagResult, Occurrence, OccurrenceContext, PeriodicFit, PeriodicRecallHit,
    PeriodicRecallQuery, PeriodicRecallReadback, PeriodicRecallStats, RecurrenceRead,
    RecurrenceReadStats, RecurrenceSeries, RecurrenceSeriesReadback, RetentionPolicy,
    RollupSummary, SeriesStore, SignatureResult, StoredRecurrenceRow, TemporalLeadLagCommit,
    TemporalLeadLagConfig, TemporalLeadLagPair, TemporalLeadLagPairReport, TemporalLeadLagReport,
    co_occurrence_pairs, decode_lead_lag_result, decode_recurrence_row,
    decode_temporal_lead_lag_report, detect_recurrence_signature, encode_lead_lag_result,
    encode_recurrence_row, lead_lag_secs, materialize_temporal_lead_lag_xterms, periodic_fit,
    periodic_fit_with_tz_offset, periodic_recall, periodic_recall_readback, periodic_time_bucket,
    recurrence_series, recurrence_series_with_tz_offset, recurrence_summary_key,
    temporal_cross_term, temporal_lead_lag_report_key, temporal_slot_ids_for_panel,
};
pub use structured_agreement::materialize_structured_agreement_graph;
pub use structured_agreement_report::{
    StructuredAgreementGraphCommit, StructuredAgreementGraphConfig, StructuredAgreementGraphEdge,
    StructuredAgreementGraphReport, decode_structured_agreement_graph_edge,
    decode_structured_agreement_graph_report, structured_agreement_graph_edge_key,
    structured_agreement_graph_report_key,
};
pub use structured_assoc::{
    StructuredEntityAssocDomain, materialize_structured_entity_assoc_graph,
};
pub use structured_assoc_report::{
    STRUCTURED_ENTITY_ASSOC_EDGE_TYPE, STRUCTURED_ENTITY_ASSOC_GRAPH_COLLECTION_PREFIX,
    StructuredEntityAssocDomainReport, StructuredEntityAssocGraphCommit,
    StructuredEntityAssocGraphConfig, StructuredEntityAssocGraphReport, StructuredEntityAssocNode,
    StructuredEntityAssocReportEdge, decode_structured_entity_assoc_edge,
    decode_structured_entity_assoc_node, decode_structured_entity_assoc_report,
    structured_entity_assoc_report_key,
};
pub use structured_domain::{StructuredDomainLoomConfig, materialize_structured_domain_loom};
pub use structured_report::{
    StructuredDomainLoomCommit, StructuredDomainLoomReport, decode_structured_domain_loom_report,
    structured_loom_report_key,
};
pub use structured_sketch::SlotSketchInputShape;

#[cfg(test)]
mod tests {
    #[test]
    fn crate_metadata_is_present() {
        assert_eq!(env!("CARGO_PKG_NAME"), "calyx-loom");
    }
}
