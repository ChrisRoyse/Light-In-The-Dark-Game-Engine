//! Registry runtimes for frozen Calyx lenses.

pub mod asset_understanding;
pub mod backfill;
pub mod commission;
pub mod compression;
pub mod drift;
pub mod explain;
pub mod frozen;
pub mod ingest_microbatch;
pub mod lens;
pub mod measure;
pub mod panel_ops;
pub mod panels;
pub mod persistence;
mod persistence_contracts;
pub mod placement;
pub mod profile;
pub mod runtime;
pub mod spec;
pub(crate) mod structured_anchor;
pub mod structured_assay;
pub mod structured_hot_reload;
pub mod structured_ingest;
pub mod structured_lens_maximizer;
pub mod structured_panel;
pub(crate) mod structured_panel_metadata;
pub mod structured_world_ingest;
pub mod swap;
pub mod temporal;

pub use asset_understanding::{
    AssetUnderstandingReport, CALYX_ASSET_BYTES_INVALID, CALYX_ASSET_MODALITY_UNSUPPORTED,
    ImportedAsset, understand_imported_asset, understand_imported_asset_with_options,
};
pub use backfill::{
    BackfillBatch, BackfillConfig, BackfillPriority, BackfillRequest, BackfillScheduler,
    BackfillWatermark,
};
pub use calyx_core::{Input, Lens};
pub use commission::{
    CommissionRequest, CommissionedEntityEmbeddingArtifact, CommissionedEntityEmbeddingLens,
    CommissionedEntityEmbeddingRequest, CommissionedEntityRecord, CommissionedLens,
    CommissionedLensArtifact, LensForgeFile, LensForgeManifest, LensForgeShape,
    commission_entity_embedding_lens, commission_lens, lens_spec_from_manifest,
    lens_spec_from_manifest_path, lens_spec_from_manifest_with_license_override,
    lens_spec_metadata_from_manifest, lens_spec_metadata_from_manifest_path, register_commissioned,
    register_commissioned_entity_embedding,
};
pub use compression::{
    CALYX_VECTOR_COMPRESSION_EMPTY, CALYX_VECTOR_COMPRESSION_INVALID, COMPRESSED_SLOT_TAG,
    MxFp4AssayEvidence, SlotCompressionReport, SlotCompressionRow, StoredSlotCodec,
    StoredSlotEnvelope, compress_slot_batch, compress_slot_batch_with_assay_evidence,
    decode_stored_slot_envelope, matryoshka_truncate_renormalize, write_compressed_slot_batch,
    write_compressed_slot_batch_with_assay_evidence,
};
pub use drift::{DriftDecision, RuntimeGolden};
pub use explain::{LensExplanation, explain_lens, explain_lens_from_card};
pub use frozen::{FrozenLensContract, LensDType, NormPolicy};
pub use ingest_microbatch::{
    DEFAULT_INGEST_MICROBATCH_CAP_BYTES, INGEST_MICROBATCH_INPUT_OVERHEAD_BYTES, IngestLensOutcome,
    IngestLensOutcomeStatus, IngestMicrobatchConfig, IngestMicrobatchController,
    IngestMicrobatchPermit, IngestMicrobatchStats, IngestPanelReadout, estimate_microbatch_bytes,
};
pub use lens::{
    DeterminismProof, DualMeasurement, FrozenLensSnapshot, Registry, RegistryLensSnapshot,
    ensure_input_modality, ensure_vector_shape,
};
pub use panel_ops::{
    AppliedPanelTemplate, CALYX_PANEL_LENS_MISSING, PanelCapabilityGateDecisionCounts,
    PanelCapabilityGateModalityProbes, PanelCapabilityGateOutcome, PanelCapabilityGateProbeSet,
    PanelCapabilityGateRun, PanelCapabilityGateSlotProbes, PanelDiff, PanelSlotListing,
    ResolvedPanelLens, apply_capability_gate, apply_panel_capability_gates,
    apply_panel_capability_gates_with_probe_set, apply_panel_template, list_panel,
    list_panel_with_assay, swap_panel, swap_panel_to_target,
};
pub use panels::{
    AlgorithmicPanelLens, InstantiatedPanel, MaterializedPanelTemplate, PanelLensRuntime,
    PanelSlotSpec, PanelTemplate, bio_default, civic_default, code_default, game_ability_default,
    game_economy_default, game_event_default, game_item_default, game_quest_default,
    game_terrain_default, game_unit_default, instantiate_panel, legal_default,
    materialize_panel_template, materialize_panel_template_with_registry_lenses, media_default,
    medical_default, text_default,
};
pub use persistence::{
    LoadedRegistrySnapshotLens, RegistryBatchLimitChange, RegistryBatchLimitUpdate,
    RegistrySnapshotMeasureStats, VaultPanelState, VaultPanelWrite, VaultRegistryBatchLimitWrite,
    VaultRegistrySnapshot, apply_registry_snapshot_batch_limits, load_vault_panel_state,
    measure_registry_snapshot_lens_batch, measure_registry_snapshot_lens_batch_with_stats,
    persist_vault_panel_state, set_vault_registry_batch_limits,
};
pub use persistence_contracts::{
    RegistryContractAudit, RegistryContractDiff, RegistryContractFieldDiff,
    RegistryContractRepairChange, VaultRegistryContractRepairAllWrite,
    VaultRegistryContractRepairWrite, audit_registry_snapshot_contracts,
    audit_vault_registry_contracts, repair_vault_registry_contracts_from_specs,
    repair_vault_registry_slot_from_spec, require_vault_registry_contracts,
};
pub use placement::{
    CALYX_RAM_BUDGET_EXCEEDED, CALYX_VRAM_BUDGET_EXCEEDED, CpuLensPool, CpuPoolAdmission,
    LENS_RAM_REMEDIATION, LENS_VRAM_REMEDIATION, PlacementBudget, PlacementPlan, choose_placement,
};
pub use profile::{
    CAPABILITY_MAX_PAIRWISE_CORR_ENV, CAPABILITY_MIN_SIGNAL_BITS_ENV, CapabilityCard,
    CapabilityGateDecision, CapabilityGateEvaluation, CapabilityGatePolicy,
    CapabilityGateThresholds, CapabilitySignalKind, CapabilitySignalReliability, CostMetrics,
    CoverageMetrics, MetricSource, ProfileOptions, ProfileProbe, Profiler, SeparationMetrics,
    SpreadMetrics, append_capability_gate_ledger, apply_assay_metrics, capability_gate_json,
    evaluate_capability_gate, evaluate_capability_gate_with_policy, max_panel_pairwise_correlation,
    profile_lens, profile_slot_with_assay, signal_kind_from_spec,
};
pub use runtime::adapters::{
    CALYX_ALLOW_NONCOMMERCIAL_LENSES_ENV, CALYX_LICENSE_DENIED, MultimodalAdapterLens,
    MultimodalAdapterProvider, MultimodalAdapterSpec, MultimodalAxis, MultimodalLensPackEntry,
    allow_noncommercial_from_env, default_multimodal_lens_specs, ensure_license_allowed,
    is_non_commercial_license, register_multimodal_lens_pack, shutdown_multimodal_gpu_workers,
};
pub use runtime::algorithmic::{AlgorithmicEncoder, AlgorithmicLens};
pub use runtime::candle::{
    CandleDevicePolicy, CandleFileSpec, CandleLens, CandleModelFiles, CandlePoolingPolicy,
    CandlePrecision, DEFAULT_CANDLE_MODEL,
};
pub use runtime::external_cmd::ExternalCmdLens;
pub use runtime::onnx::{
    DEFAULT_ANSWERAI_COLBERT_MODEL, FastembedBgem3Lens, FastembedRerankerLens, FastembedSparseLens,
    OnnxColbertFileSpec, OnnxColbertLens, OnnxFileSpec, OnnxLens, OnnxModelFiles,
    OnnxProviderPolicy, PoolingPolicy,
};
pub use runtime::qwen3::{
    DEFAULT_QWEN3_MAX_TOKENS, DEFAULT_QWEN3_MODEL, FastembedQwen3Lens, Qwen3FileSpec,
    Qwen3ModelFiles,
};
pub use runtime::static_lookup::{
    StaticLookupDType, StaticLookupFileSpec, StaticLookupFiles, StaticLookupLens,
};
pub use runtime::structured_boolean::BooleanLens;
pub use runtime::structured_categorical::CategoricalOneHotLens;
pub use runtime::structured_derived_feature::{
    DerivedFeatureFormula, DerivedFeatureLens, DerivedFeatureTerm,
};
pub use runtime::structured_hashed_feature::HashedFeatureLens;
pub use runtime::structured_ordinal::OrdinalLens;
pub use runtime::structured_record_vector::{RecordVectorField, RecordVectorLens};
pub use runtime::structured_reference_graph::{ReferenceGraphEdge, ReferenceGraphLens};
pub use runtime::structured_scalar::{ScalarFieldLens, ScalarFieldNormalization};
pub use runtime::structured_set_bag::SetBagLens;
pub use runtime::tei_http::{DEFAULT_TEI_ENDPOINT, TeiHttpLens};
pub use spec::{FastembedBgem3Output, LensHealth, LensRuntime, LensSpec};
pub use structured_assay::{
    CALYX_STRUCTURED_ASSAY_INVALID_METRIC, STRUCTURED_ASSAY_PROVENANCE,
    STRUCTURED_ASSAY_SCHEMA_VERSION, STRUCTURED_PANEL_REDUNDANCY_PROVENANCE,
    STRUCTURED_PANEL_REDUNDANCY_SCHEMA_VERSION, STRUCTURED_PANEL_SUFFICIENCY_PROVENANCE,
    STRUCTURED_PANEL_SUFFICIENCY_SCHEMA_VERSION, StructuredDeficitRoute, StructuredLensAssayRow,
    StructuredOutcomeSummary, StructuredOutcomeType, StructuredPanelAssayConfig,
    StructuredPanelAssayGateRun, StructuredPanelRedundancyConfig, StructuredPanelRedundancyRun,
    StructuredPanelSufficiencyRun, StructuredRedundancyPair, StructuredRedundancySlotDecision,
    apply_structured_panel_assay_gates, measure_structured_panel_redundancy,
    measure_structured_panel_sufficiency,
};
pub use structured_hot_reload::{StructuredEditReingestReport, reingest_structured_record_edit};
pub use structured_ingest::{
    STRUCTURED_INGEST_ACTOR, StructuredIngestCommit, StructuredMeasureReadout,
    ingest_structured_records, measure_structured_records,
};
pub use structured_lens_maximizer::{
    LensCountCandidateReport, LensCountDdaReport, LensCountMaximizerConfig,
    LensCountMaximizerOutput, maximize_materialized_lens_count, maximize_structured_lens_count,
};
pub use structured_panel::{
    STRUCTURED_TEXT_EMBEDDING_LENS, StructuredFieldLensDecision, StructuredFieldRoute,
    StructuredFieldRouteDecision, StructuredPanelLensKind, StructuredPanelPlan,
    classify_structured_field_tag, classify_structured_field_tag_name,
    construct_structured_catalog_panel, construct_structured_domain_panel,
};
pub use structured_world_ingest::{
    StructuredWorldDomainBatch, StructuredWorldDomainReport, StructuredWorldIngestConfig,
    StructuredWorldIngestReport, ingest_structured_world_batches,
};
pub use swap::{BackfillCandidate, BackfillQueue, SlotSpec, SwapController};
pub use temporal::{
    DecayFunction, E2RecencyConfig, E2RecencyLens, E3PeriodicConfig, E3PeriodicLens,
    E4PositionalConfig, E4PositionalLens, MultiAnchorMode, PeriodicOptions, SequenceDirection,
    SequenceOptions, TEMPORAL_FLAGS, TemporalLensFlags,
};
