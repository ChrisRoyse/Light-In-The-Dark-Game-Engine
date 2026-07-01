//! Sextant-local fail-closed error helpers.

use calyx_core::CalyxError;
pub use calyx_core::{
    CALYX_TEMPORAL_AP60_VIOLATION, CALYX_TEMPORAL_INVALID_BOOST_CONFIG,
    CALYX_TEMPORAL_INVALID_PERIOD, CALYX_TEMPORAL_INVALID_WINDOW, CALYX_TEMPORAL_WEIGHT_SUM,
};

pub const CALYX_SEXTANT_PLAN_UNBOUNDED: &str = "CALYX_SEXTANT_PLAN_UNBOUNDED";
pub const CALYX_SEXTANT_PLAN_COST_EXCEEDED: &str = "CALYX_SEXTANT_PLAN_COST_EXCEEDED";
pub const CALYX_PLANNER_COST_CAP: &str = "CALYX_PLANNER_COST_CAP";
pub const CALYX_SEXTANT_RERANKER_TIMEOUT: &str = "CALYX_SEXTANT_RERANKER_TIMEOUT";
pub const CALYX_SEXTANT_RERANKER_ENDPOINT: &str = "CALYX_SEXTANT_RERANKER_ENDPOINT";
pub const CALYX_SEXTANT_RERANKER_PROTOCOL: &str = "CALYX_SEXTANT_RERANKER_PROTOCOL";
pub const CALYX_SEXTANT_RERANKER_NO_CANDIDATES: &str = "CALYX_SEXTANT_RERANKER_NO_CANDIDATES";
pub const CALYX_SEXTANT_NO_LENSES: &str = "CALYX_SEXTANT_NO_LENSES";
pub const CALYX_SEXTANT_SLOT_ALREADY_REGISTERED: &str = "CALYX_SEXTANT_SLOT_ALREADY_REGISTERED";
pub const CALYX_SEXTANT_SLOT_MISSING: &str = "CALYX_SEXTANT_SLOT_MISSING";
pub const CALYX_SEXTANT_SLOT_INACTIVE: &str = "CALYX_SEXTANT_SLOT_INACTIVE";
pub const CALYX_SEXTANT_INDEX_EMPTY: &str = "CALYX_SEXTANT_INDEX_EMPTY";
pub const CALYX_SEXTANT_EF_TOO_SMALL: &str = "CALYX_SEXTANT_EF_TOO_SMALL";
pub const CALYX_SEXTANT_DIM_MISMATCH: &str = "CALYX_SEXTANT_DIM_MISMATCH";
pub const CALYX_SEXTANT_VECTOR_SHAPE: &str = "CALYX_SEXTANT_VECTOR_SHAPE";
pub const CALYX_SEXTANT_QUERY_SHAPE: &str = "CALYX_SEXTANT_QUERY_SHAPE";
pub const CALYX_INVALID_ARGUMENT: &str = "CALYX_INVALID_ARGUMENT";
pub const CALYX_ANSWER_UNGROUNDED: &str = "CALYX_ANSWER_UNGROUNDED";
pub const CALYX_ANSWER_SYNTHESIS_UNAVAILABLE: &str = "CALYX_ANSWER_SYNTHESIS_UNAVAILABLE";
pub const CALYX_LENS_NOT_FOUND: &str = "CALYX_LENS_NOT_FOUND";
pub const CALYX_SEXTANT_CUVS_UNAVAILABLE: &str = "CALYX_SEXTANT_CUVS_UNAVAILABLE";
pub const CALYX_SEXTANT_GPU_PARITY_UNAVAILABLE: &str = "CALYX_SEXTANT_GPU_PARITY_UNAVAILABLE";
pub const CALYX_SEXTANT_POSTINGS_CORRUPT: &str = "CALYX_SEXTANT_POSTINGS_CORRUPT";
pub const CALYX_SEXTANT_POSTINGS_NOT_SORTED: &str = "CALYX_SEXTANT_POSTINGS_NOT_SORTED";
pub const CALYX_SEXTANT_PROVENANCE_MISSING: &str = "CALYX_SEXTANT_PROVENANCE_MISSING";
pub const CALYX_SEXTANT_GLOBAL_SEARCH_INVALID: &str = "CALYX_SEXTANT_GLOBAL_SEARCH_INVALID";
pub const CALYX_SEXTANT_GLOBAL_SEARCH_EMPTY_CORPUS: &str =
    "CALYX_SEXTANT_GLOBAL_SEARCH_EMPTY_CORPUS";
pub const CALYX_SEXTANT_GLOBAL_SEARCH_LEDGER_MISMATCH: &str =
    "CALYX_SEXTANT_GLOBAL_SEARCH_LEDGER_MISMATCH";
pub const CALYX_SEXTANT_GLOBAL_SEARCH_NO_RELEVANT_HITS: &str =
    "CALYX_SEXTANT_GLOBAL_SEARCH_NO_RELEVANT_HITS";
pub const CALYX_SEXTANT_GLOBAL_SEARCH_LIMIT: &str = "CALYX_SEXTANT_GLOBAL_SEARCH_LIMIT";
pub const CALYX_SEXTANT_RECURRENCE_READ_ERROR: &str = "CALYX_SEXTANT_RECURRENCE_READ_ERROR";
pub const CALYX_SEXTANT_CX_MISSING: &str = "CALYX_SEXTANT_CX_MISSING";
pub const CALYX_SEXTANT_CONSENSUS_INSUFFICIENT_LENSES: &str =
    "CALYX_SEXTANT_CONSENSUS_INSUFFICIENT_LENSES";
pub const CALYX_SEXTANT_ASSOC_GRAPH_MISSING: &str = "CALYX_SEXTANT_ASSOC_GRAPH_MISSING";
pub const CALYX_SEXTANT_TRAVERSE_HOPS: &str = "CALYX_SEXTANT_TRAVERSE_HOPS";
pub const CALYX_SEXTANT_SKILL_UNKNOWN: &str = "CALYX_SEXTANT_SKILL_UNKNOWN";
pub const CALYX_SEXTANT_SKILL_PARAMS: &str = "CALYX_SEXTANT_SKILL_PARAMS";
pub const CALYX_SEXTANT_SKILL_BUDGET_EXCEEDED: &str = "CALYX_SEXTANT_SKILL_BUDGET_EXCEEDED";
pub const CALYX_SEXTANT_SKILL_PAIR_NO_OVERLAP: &str = "CALYX_SEXTANT_SKILL_PAIR_NO_OVERLAP";
pub const CALYX_TEMPORAL_WINDOW_BUDGET_EXHAUSTED: &str = "CALYX_TEMPORAL_WINDOW_BUDGET_EXHAUSTED";
pub const CALYX_INDEX_CORRUPT: &str = "CALYX_INDEX_CORRUPT";
pub const CALYX_INDEX_IO: &str = "CALYX_INDEX_IO";
pub const CALYX_INDEX_DIM_MISMATCH: &str = "CALYX_INDEX_DIM_MISMATCH";
pub const CALYX_INDEX_INVALID_PARAMS: &str = "CALYX_INDEX_INVALID_PARAMS";
pub const CALYX_INDEX_DIRECTION_UNAVAILABLE: &str = "CALYX_INDEX_DIRECTION_UNAVAILABLE";
pub const CALYX_INDEX_FUNNEL_VAULT_TOO_SMALL: &str = "CALYX_INDEX_FUNNEL_VAULT_TOO_SMALL";
pub const CALYX_INDEX_KERNEL_UNAVAILABLE: &str = "CALYX_INDEX_KERNEL_UNAVAILABLE";
pub const CALYX_ANNEAL_UNAVAILABLE: &str = "CALYX_ANNEAL_UNAVAILABLE";

pub(crate) fn cuvs_unavailable(capability: &str) -> CalyxError {
    let detail = if cfg!(target_os = "windows") {
        "native Windows is not an upstream-supported cuVS C/C++ package target; use a Linux/WSL2 environment with libcuvs/libcuvs_c for this cuVS path"
    } else if !cfg!(feature = "cuda") {
        "calyx-sextant was built without --features cuda"
    } else if !cfg!(target_os = "linux") {
        "this target OS does not have an upstream-supported cuVS C/C++ package"
    } else {
        "install a compatible libcuvs/libcuvs_c package and expose its CMake config to cuvs-sys"
    };
    sextant_error(
        CALYX_SEXTANT_CUVS_UNAVAILABLE,
        format!("{capability} unavailable: {detail}"),
    )
}

pub fn sextant_error(code: &'static str, message: impl Into<String>) -> CalyxError {
    let remediation = match code {
        CALYX_SEXTANT_PLAN_UNBOUNDED => "tighten k/ef/slot limits or raise operator cap",
        CALYX_SEXTANT_PLAN_COST_EXCEEDED => "reduce k, ef, participating slots, or index scope",
        CALYX_PLANNER_COST_CAP => {
            "reduce the cross-model query scope, add a selective index, or raise cost_cap_ms"
        }
        CALYX_SEXTANT_RERANKER_TIMEOUT => "retry after reranker health is restored",
        CALYX_SEXTANT_RERANKER_ENDPOINT => {
            "configure a resolvable http:// reranker endpoint (resident TEI :8089)"
        }
        CALYX_SEXTANT_RERANKER_PROTOCOL => {
            "inspect the reranker response; the server must return one finite score per candidate"
        }
        CALYX_SEXTANT_RERANKER_NO_CANDIDATES => {
            "supply at least one request-scoped candidate text to rerank"
        }
        CALYX_SEXTANT_NO_LENSES => "register at least one slot index before planning or searching",
        CALYX_SEXTANT_SLOT_ALREADY_REGISTERED => {
            "use a distinct SlotId or rebuild the existing slot"
        }
        CALYX_SEXTANT_SLOT_MISSING => "register or rebuild the requested slot index",
        CALYX_SEXTANT_SLOT_INACTIVE => "unpark the slot before measuring or searching it",
        CALYX_SEXTANT_INDEX_EMPTY => "insert or rebuild at least one vector before searching",
        CALYX_SEXTANT_EF_TOO_SMALL => "set ef greater than or equal to requested result count",
        CALYX_SEXTANT_DIM_MISMATCH => "submit a query vector matching the slot dimension",
        CALYX_SEXTANT_VECTOR_SHAPE => "submit a vector matching the slot index shape",
        CALYX_SEXTANT_QUERY_SHAPE => {
            "submit a query with finite vectors, valid limits, and non-conflicting predicates"
        }
        CALYX_INVALID_ARGUMENT => "submit a non-empty ASK question and valid query arguments",
        CALYX_ANSWER_UNGROUNDED => {
            "seed ASK with at least one visible grounded constellation candidate"
        }
        CALYX_ANSWER_SYNTHESIS_UNAVAILABLE => {
            "wire a real answer synthesis/oracle implementation before enabling ASK answers"
        }
        CALYX_LENS_NOT_FOUND => "register or load a visible lens slot for ASK retrieval",
        CALYX_SEXTANT_CUVS_UNAVAILABLE => {
            "install supported Linux/WSL2 cuVS C/C++ libraries and rebuild with --features cuda; do not substitute a CPU backend for requested cuVS execution"
        }
        CALYX_SEXTANT_GPU_PARITY_UNAVAILABLE => {
            "wire a real Forge GPU path before claiming Sextant CPU/GPU parity"
        }
        CALYX_SEXTANT_POSTINGS_CORRUPT => "discard/rebuild the sparse postings block",
        CALYX_SEXTANT_POSTINGS_NOT_SORTED => "sort postings by increasing document id",
        CALYX_SEXTANT_PROVENANCE_MISSING => {
            "attach the stored constellation before requiring provenance"
        }
        CALYX_SEXTANT_GLOBAL_SEARCH_INVALID => {
            "fix the global-search corpus, slot specs, query vectors, or document ids"
        }
        CALYX_SEXTANT_GLOBAL_SEARCH_EMPTY_CORPUS => {
            "ingest at least one real global-search document before building the corpus"
        }
        CALYX_SEXTANT_GLOBAL_SEARCH_LEDGER_MISMATCH => {
            "inspect Aster Graph CF persistence; rebuild the corpus ledger only from verified rows"
        }
        CALYX_SEXTANT_GLOBAL_SEARCH_NO_RELEVANT_HITS => {
            "lower the relevance threshold or submit a query vector from the same embedding space"
        }
        CALYX_SEXTANT_GLOBAL_SEARCH_LIMIT => {
            "keep global-search k and Graph CF readback bounds within configured limits"
        }
        CALYX_SEXTANT_RECURRENCE_READ_ERROR => {
            "repair the recurrence frequency scalar or recurrence CF rows"
        }
        CALYX_SEXTANT_CX_MISSING => {
            "ingest and index the constellation before navigating from or to it"
        }
        CALYX_SEXTANT_CONSENSUS_INSUFFICIENT_LENSES => {
            "expose at least two active dense lenses on the anchor for cross-lens consensus"
        }
        CALYX_SEXTANT_ASSOC_GRAPH_MISSING => {
            "set the vault association graph on the engine before traversing"
        }
        CALYX_SEXTANT_TRAVERSE_HOPS => "set traverse hops within 1..=10",
        CALYX_SEXTANT_SKILL_UNKNOWN => "call skills() and use one of the returned skill names",
        CALYX_SEXTANT_SKILL_PARAMS => "set min_cluster_size >= 2 and min_samples >= 1",
        CALYX_SEXTANT_SKILL_BUDGET_EXCEEDED => {
            "reduce the constellation count or raise max_constellations"
        }
        CALYX_SEXTANT_SKILL_PAIR_NO_OVERLAP => {
            "ensure every clustered constellation shares at least one dense lens with the others"
        }
        CALYX_TEMPORAL_WINDOW_BUDGET_EXHAUSTED => {
            "raise max_candidates or use the exhaustive window recall policy"
        }
        CALYX_INDEX_CORRUPT => {
            "rebuild the on-disk index from the vault; do not trust partial reads"
        }
        CALYX_INDEX_IO => "inspect disk/permissions on the index path, then rebuild",
        CALYX_INDEX_DIM_MISMATCH => "submit a query vector matching the DiskANN graph dimension",
        CALYX_INDEX_INVALID_PARAMS => {
            "supply non-empty vectors with dense ids and dim/m_max/ef/alpha within bounds"
        }
        CALYX_INDEX_DIRECTION_UNAVAILABLE => {
            "rebuild both asymmetric graph directions before serving directional search"
        }
        CALYX_INDEX_FUNNEL_VAULT_TOO_SMALL => {
            "route small vaults through direct HNSW/DiskANN instead of the kernel-first funnel"
        }
        CALYX_INDEX_KERNEL_UNAVAILABLE => {
            "build or load the Lodestar kernel index before using KernelFirst search"
        }
        CALYX_ANNEAL_UNAVAILABLE => {
            "run the tuner in standalone mode and reconnect the Anneal observer when available"
        }
        CALYX_TEMPORAL_AP60_VIOLATION => {
            "keep temporal signals post-retrieval only and never dominant"
        }
        CALYX_TEMPORAL_INVALID_BOOST_CONFIG => {
            "set post-retrieval alpha and causal multipliers within their valid ranges"
        }
        CALYX_TEMPORAL_INVALID_PERIOD => "set target_hour 0..=23 and day_of_week 0..=6",
        CALYX_TEMPORAL_INVALID_WINDOW => "set a non-empty temporal window within i64 bounds",
        CALYX_TEMPORAL_WEIGHT_SUM => "normalize recency + sequence + periodic to exactly 1.0",
        _ => "inspect Sextant query/index state",
    };
    CalyxError {
        code,
        message: message.into(),
        remediation,
    }
}
