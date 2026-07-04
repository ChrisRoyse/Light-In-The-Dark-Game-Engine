//! Loom-local fail-closed error helpers.

use calyx_core::CalyxError;

pub const CALYX_LOOM_ZERO_NORM_VECTOR: &str = "CALYX_LOOM_ZERO_NORM_VECTOR";
pub const CALYX_LOOM_DIM_MISMATCH: &str = "CALYX_LOOM_DIM_MISMATCH";
pub const CALYX_LOOM_NON_FINITE_VECTOR: &str = "CALYX_LOOM_NON_FINITE_VECTOR";
pub const CALYX_LOOM_SLOT_MISSING: &str = "CALYX_LOOM_SLOT_MISSING";
pub const CALYX_LOOM_FORGE_UNAVAILABLE: &str = "CALYX_LOOM_FORGE_UNAVAILABLE";
pub const CALYX_LOOM_SERIES_READ_ERROR: &str = "CALYX_LOOM_SERIES_READ_ERROR";
pub const CALYX_LOOM_TEMPORAL_XTERM_CORRUPT: &str = "CALYX_LOOM_TEMPORAL_XTERM_CORRUPT";
pub const CALYX_LOOM_TEMPORAL_BATCH_INVALID_CONFIG: &str =
    "CALYX_LOOM_TEMPORAL_BATCH_INVALID_CONFIG";
pub const CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR: &str = "CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR";
pub const CALYX_LOOM_TEMPORAL_BATCH_EMPTY: &str = "CALYX_LOOM_TEMPORAL_BATCH_EMPTY";
pub const CALYX_LOOM_TEMPORAL_BATCH_VERIFY_FAILED: &str = "CALYX_LOOM_TEMPORAL_BATCH_VERIFY_FAILED";
pub const CALYX_LOOM_DOMAIN_INVALID: &str = "CALYX_LOOM_DOMAIN_INVALID";
pub const CALYX_LOOM_UNSUPPORTED_VECTOR_SHAPE: &str = "CALYX_LOOM_UNSUPPORTED_VECTOR_SHAPE";
pub const CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH: &str = "CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH";
pub const CALYX_LOOM_AGREEMENT_GRAPH_EMPTY: &str = "CALYX_LOOM_AGREEMENT_GRAPH_EMPTY";
pub const CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG: &str = "CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG";
pub const CALYX_LOOM_BLIND_SPOT_INVALID_OBSERVATION: &str =
    "CALYX_LOOM_BLIND_SPOT_INVALID_OBSERVATION";
pub const CALYX_LOOM_BLIND_SPOT_EMPTY: &str = "CALYX_LOOM_BLIND_SPOT_EMPTY";
pub const CALYX_LOOM_BLIND_SPOT_VERIFY_FAILED: &str = "CALYX_LOOM_BLIND_SPOT_VERIFY_FAILED";
pub const CALYX_LOOM_ENTITY_ASSOC_INVALID_CONFIG: &str = "CALYX_LOOM_ENTITY_ASSOC_INVALID_CONFIG";
pub const CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN: &str = "CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN";
pub const CALYX_LOOM_ENTITY_ASSOC_GRAPH_EMPTY: &str = "CALYX_LOOM_ENTITY_ASSOC_GRAPH_EMPTY";
pub const CALYX_LOOM_ENTITY_ASSOC_VERIFY_FAILED: &str = "CALYX_LOOM_ENTITY_ASSOC_VERIFY_FAILED";
pub const CALYX_LOOM_CONTENT_GRAPH_INVALID_CONFIG: &str = "CALYX_LOOM_CONTENT_GRAPH_INVALID_CONFIG";
pub const CALYX_LOOM_CONTENT_GRAPH_INVALID_ITEM: &str = "CALYX_LOOM_CONTENT_GRAPH_INVALID_ITEM";
pub const CALYX_LOOM_CONTENT_GRAPH_ITEM_EXISTS: &str = "CALYX_LOOM_CONTENT_GRAPH_ITEM_EXISTS";
pub const CALYX_LOOM_CONTENT_GRAPH_ITEM_MISSING: &str = "CALYX_LOOM_CONTENT_GRAPH_ITEM_MISSING";
pub const CALYX_LOOM_CONTENT_GRAPH_ROW_CORRUPT: &str = "CALYX_LOOM_CONTENT_GRAPH_ROW_CORRUPT";
pub const CALYX_LOOM_CONTENT_GRAPH_VERIFY_FAILED: &str = "CALYX_LOOM_CONTENT_GRAPH_VERIFY_FAILED";
pub const CALYX_RECURRENCE_CONTEXT_TOO_LARGE: &str = "CALYX_RECURRENCE_CONTEXT_TOO_LARGE";
pub const CALYX_RECURRENCE_INVALID_RETENTION: &str = "CALYX_RECURRENCE_INVALID_RETENTION";
/// The reactive trigger registry is at `max_triggers`; no new trigger admitted.
pub const CALYX_REACTIVE_REGISTRY_FULL: &str = "CALYX_REACTIVE_REGISTRY_FULL";
/// The reactive fired-event queue is at `max_queue_depth`; the oldest undelivered
/// event was discarded to make room (bounded by construction, A26).
pub const CALYX_REACTIVE_QUEUE_FULL: &str = "CALYX_REACTIVE_QUEUE_FULL";
/// A per-subscription drain buffer overflowed; retained events are still
/// available through the subscription report API.
pub const CALYX_REACTIVE_DRAIN_OVERFLOW: &str = "CALYX_REACTIVE_DRAIN_OVERFLOW";
/// The requested public subscription id is not registered.
pub const CALYX_REACTIVE_SUBSCRIPTION_NOT_FOUND: &str = "CALYX_REACTIVE_SUBSCRIPTION_NOT_FOUND";
/// A signal source cannot evaluate the requested trigger condition (e.g. a
/// recurrence-only source asked for a novelty/drift verdict). Fail closed rather
/// than silently treat the condition as not-firing.
pub const CALYX_REACTIVE_SIGNAL_UNAVAILABLE: &str = "CALYX_REACTIVE_SIGNAL_UNAVAILABLE";
/// A durable reactive CF row could not be encoded/decoded or its key was not
/// one of the canonical trigger audit/fired shapes.
pub const CALYX_REACTIVE_ROW_CORRUPT: &str = "CALYX_REACTIVE_ROW_CORRUPT";
/// A caller asked the durable reactive notification helper to evaluate an
/// invalid post-ingest batch, such as an empty cx set or an engine with no
/// registered triggers.
pub const CALYX_REACTIVE_NOTIFICATION_INVALID_INPUT: &str =
    "CALYX_REACTIVE_NOTIFICATION_INVALID_INPUT";
/// A reactive evaluation would re-enter the same causation chain or has
/// exhausted its hop budget.
pub const CALYX_REACTIVE_CYCLE_GUARDED: &str = "CALYX_REACTIVE_CYCLE_GUARDED";

pub fn loom_error(code: &'static str, message: impl Into<String>) -> CalyxError {
    let remediation = match code {
        CALYX_LOOM_ZERO_NORM_VECTOR => "supply non-zero slot vectors before weaving agreements",
        CALYX_LOOM_DIM_MISMATCH => "use slot vectors with matching dimensions for this xterm",
        CALYX_LOOM_NON_FINITE_VECTOR => "remove NaN or infinite values from slot vectors",
        CALYX_LOOM_SLOT_MISSING => "load the requested cx/slot vectors before computing xterms",
        CALYX_LOOM_FORGE_UNAVAILABLE => "enable Loom's cuda feature and verify Forge CUDA first",
        CALYX_LOOM_SERIES_READ_ERROR => "repair the recurrence series before temporal xterm reads",
        CALYX_LOOM_TEMPORAL_XTERM_CORRUPT => {
            "rewrite the temporal_xterm row from recurrence series"
        }
        CALYX_LOOM_TEMPORAL_BATCH_INVALID_CONFIG => {
            "use a non-empty report id and positive lead-lag window"
        }
        CALYX_LOOM_TEMPORAL_BATCH_INVALID_PAIR => {
            "provide unique non-self temporal event-series pairs with stable labels"
        }
        CALYX_LOOM_TEMPORAL_BATCH_EMPTY => {
            "increase the proximity window or provide at least three co-occurring events per pair"
        }
        CALYX_LOOM_TEMPORAL_BATCH_VERIFY_FAILED => {
            "inspect TemporalXTerm and Graph CF rows before rerunning lead-lag materialization"
        }
        CALYX_LOOM_DOMAIN_INVALID => {
            "provide a non-empty structured domain with at least two active slots and unique cx ids"
        }
        CALYX_LOOM_UNSUPPORTED_VECTOR_SHAPE => {
            "materialize supported dense, sparse, or multi slot vectors before domain weaving"
        }
        CALYX_LOOM_SOURCE_OF_TRUTH_MISMATCH => {
            "inspect and repair the Aster XTerm/Graph rows before re-running Loom materialization"
        }
        CALYX_LOOM_AGREEMENT_GRAPH_EMPTY => {
            "lower the agreement threshold or inspect the source slot vectors"
        }
        CALYX_LOOM_BLIND_SPOT_INVALID_CONFIG => {
            "use a non-empty report id, positive max_alerts, and a valid severity threshold"
        }
        CALYX_LOOM_BLIND_SPOT_INVALID_OBSERVATION => {
            "provide finite [0,1] lens metrics with unique non-empty observation labels"
        }
        CALYX_LOOM_BLIND_SPOT_EMPTY => {
            "lower the severity threshold or inspect cross-lens observation deltas"
        }
        CALYX_LOOM_BLIND_SPOT_VERIFY_FAILED => {
            "inspect Graph CF blind-spot alert/report rows before rerunning materialization"
        }
        CALYX_LOOM_ENTITY_ASSOC_INVALID_CONFIG => {
            "use a non-empty graph id, positive k, valid sketch dims, and a finite threshold"
        }
        CALYX_LOOM_ENTITY_ASSOC_INVALID_DOMAIN => {
            "provide at least two unique structured constellations with active slots"
        }
        CALYX_LOOM_ENTITY_ASSOC_GRAPH_EMPTY => {
            "lower the kNN threshold or inspect the entity embeddings"
        }
        CALYX_LOOM_ENTITY_ASSOC_VERIFY_FAILED => {
            "inspect Graph CF node/edge/report rows and rerun entity association materialization"
        }
        CALYX_LOOM_CONTENT_GRAPH_INVALID_CONFIG => {
            "use finite ordered duplicate/similar thresholds and a positive neighbor limit"
        }
        CALYX_LOOM_CONTENT_GRAPH_INVALID_ITEM => {
            "provide a content graph item with id, title, and at least one dense slot"
        }
        CALYX_LOOM_CONTENT_GRAPH_ITEM_EXISTS => {
            "load the existing content graph item or choose a distinct cx id"
        }
        CALYX_LOOM_CONTENT_GRAPH_ITEM_MISSING => {
            "import the content graph item before requesting neighbors"
        }
        CALYX_LOOM_CONTENT_GRAPH_ROW_CORRUPT => {
            "rebuild content graph Graph CF rows from source constellations"
        }
        CALYX_LOOM_CONTENT_GRAPH_VERIFY_FAILED => {
            "inspect Graph CF node/edge writeback and reverse indexes"
        }
        CALYX_RECURRENCE_CONTEXT_TOO_LARGE => "store only a bounded recurrence context blob",
        CALYX_RECURRENCE_INVALID_RETENTION => "use a positive recurrence max_occurrences value",
        CALYX_REACTIVE_REGISTRY_FULL => "deregister a trigger or raise max_triggers",
        CALYX_REACTIVE_QUEUE_FULL => "drain TriggerFired events or raise max_queue_depth",
        CALYX_REACTIVE_DRAIN_OVERFLOW => "drain the subscription more often or raise max_drain_buf",
        CALYX_REACTIVE_SUBSCRIPTION_NOT_FOUND => "use a registered subscription id",
        CALYX_REACTIVE_SIGNAL_UNAVAILABLE => "wire a signal source that evaluates this condition",
        CALYX_REACTIVE_ROW_CORRUPT => "rebuild the reactive CF rows from the ledger/audit source",
        CALYX_REACTIVE_NOTIFICATION_INVALID_INPUT => {
            "provide a fresh ingest ledger ref, at least one cx id, and at least one trigger"
        }
        CALYX_REACTIVE_CYCLE_GUARDED => {
            "break the reactive causation loop or increase the hop budget"
        }
        _ => "inspect Loom xterm inputs",
    };
    CalyxError {
        code,
        message: message.into(),
        remediation,
    }
}
