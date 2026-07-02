use crate::protocol::ToolDef;
use serde_json::{Value, json};

use super::support::{
    array_schema, def, enum_string, integer_schema, number_schema, object_schema, string_schema,
};

pub(super) fn builtin_tool_def(name: &str) -> Option<ToolDef> {
    Some(match name {
        "calyx.history.timeline" => def(
            name,
            "read the Aster MVCC project timeline",
            "list the time-index entries that map wall-clock commits to MVCC sequence numbers",
            object_schema(&[("vault", string_schema(), true)]),
        ),
        "calyx.history.state" => def(
            name,
            "read project KV state at one version",
            "time-travel to a snapshot/as-of timestamp and read committed authoring state",
            history_state_schema(),
        ),
        "calyx.history.diff" => def(
            name,
            "diff project KV state between two versions",
            "compare two MVCC snapshots and report added, removed, and modified authoring keys",
            history_diff_schema(),
        ),
        "calyx.history.restore" => def(
            name,
            "restore project KV state from one version",
            "perform deep undo/redo by making latest state match a prior MVCC snapshot after an expected-seq check",
            history_restore_schema(),
        ),
        "calyx.reactive.subscribe" => def(
            name,
            "subscribe to a Loom reactive trigger",
            "create a live push subscription backed by a durable subscription ledger row",
            reactive_condition_schema(&[("owner", string_schema(), false)]),
        ),
        "calyx.reactive.evaluate" => def(
            name,
            "evaluate reactive subscriptions after a source mutation",
            "after an ingest or recurrence mutation, push matching events to subscribers and persist Reactive CF rows",
            object_schema(&[
                ("vault", string_schema(), true),
                ("cx_id", string_schema(), true),
                ("ledger_seq", integer_schema(), true),
                ("causation_id", string_schema(), false),
                ("remaining_hops", integer_schema(), false),
            ]),
        ),
        "calyx.reactive.drain" => def(
            name,
            "drain pushed reactive events for one subscription",
            "read and clear live subscription deltas; fails closed if the drain buffer overflowed",
            object_schema(&[
                ("vault", string_schema(), true),
                ("subscription_id", string_schema(), true),
            ]),
        ),
        "calyx.reactive.unsubscribe" => def(
            name,
            "remove a Loom reactive subscription",
            "unsubscribe and append a durable subscription removal ledger row",
            object_schema(&[
                ("vault", string_schema(), true),
                ("subscription_id", string_schema(), true),
            ]),
        ),
        "calyx.reactive.state" => def(
            name,
            "read Loom reactive runtime and durable state",
            "inspect live subscription counts plus Aster Reactive CF and subscription ledger rows",
            object_schema(&[("vault", string_schema(), true)]),
        ),
        "calyx.transaction.apply" => def(
            name,
            "apply an atomic authoring transaction",
            "commit up to 100 KV object edits all-or-nothing after checking the caller's observed vault seq",
            object_schema(&[
                ("vault", string_schema(), true),
                ("collection", string_schema(), true),
                ("expected_seq", integer_schema(), true),
                ("namespace", integer_schema(), false),
                ("tenant", integer_schema(), false),
                ("cost_cap_ms", integer_schema(), false),
                ("timeout_ms", integer_schema(), false),
                (
                    "operations",
                    array_schema(transaction_operation_schema()),
                    true,
                ),
            ]),
        ),
        "calyx.transaction.state" => def(
            name,
            "read transactional authoring KV state",
            "inspect committed KV object rows by collection, namespace, and key at latest or a supplied snapshot",
            object_schema(&[
                ("vault", string_schema(), true),
                ("collection", string_schema(), true),
                ("keys", array_schema(string_schema()), true),
                ("namespace", integer_schema(), false),
                ("tenant", integer_schema(), false),
                ("snapshot_seq", integer_schema(), false),
            ]),
        ),
        _ => return None,
    })
}

fn history_state_schema() -> Value {
    let mut fields = vec![
        ("vault", string_schema(), true),
        ("collection", string_schema(), true),
        ("namespace", integer_schema(), false),
        ("tenant", integer_schema(), false),
        ("keys", array_schema(string_schema()), false),
        ("limit", integer_schema(), false),
    ];
    fields.extend(history_version_fields());
    object_schema(&fields)
}

fn history_diff_schema() -> Value {
    object_schema(&[
        ("vault", string_schema(), true),
        ("collection", string_schema(), true),
        ("namespace", integer_schema(), false),
        ("tenant", integer_schema(), false),
        ("base_snapshot_seq", integer_schema(), false),
        ("base_as_of_millis", integer_schema(), false),
        ("target_snapshot_seq", integer_schema(), false),
        ("target_as_of_millis", integer_schema(), false),
        ("keys", array_schema(string_schema()), false),
        ("limit", integer_schema(), false),
    ])
}

fn history_restore_schema() -> Value {
    object_schema(&[
        ("vault", string_schema(), true),
        ("collection", string_schema(), true),
        ("expected_seq", integer_schema(), true),
        ("namespace", integer_schema(), false),
        ("tenant", integer_schema(), false),
        ("source_snapshot_seq", integer_schema(), false),
        ("source_as_of_millis", integer_schema(), false),
        ("limit", integer_schema(), false),
    ])
}

fn history_version_fields() -> Vec<(&'static str, Value, bool)> {
    vec![
        ("snapshot_seq", integer_schema(), false),
        ("as_of_millis", integer_schema(), false),
    ]
}

fn reactive_condition_schema(extra: &[(&str, Value, bool)]) -> Value {
    let mut props = vec![
        ("vault", string_schema(), true),
        (
            "kind",
            enum_string(&["event_recurs", "new_region", "drift_detected"]),
            true,
        ),
        ("series", string_schema(), false),
        ("min_occurrences", integer_schema(), false),
        ("tau_override", number_schema(), false),
        ("slot", integer_schema(), false),
        ("drift_threshold", number_schema(), false),
    ];
    props.extend_from_slice(extra);
    object_schema(&props)
}

fn transaction_operation_schema() -> Value {
    json!({
        "oneOf": [
            object_schema(&[
                ("op", enum_string(&["put"]), true),
                ("key", string_schema(), true),
                ("value", json!({}), true),
            ]),
            object_schema(&[
                ("op", enum_string(&["delete"]), true),
                ("key", string_schema(), true),
            ]),
        ]
    })
}
