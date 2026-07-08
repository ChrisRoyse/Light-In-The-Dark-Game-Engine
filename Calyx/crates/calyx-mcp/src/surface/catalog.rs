use crate::protocol::ToolDef;
use serde_json::json;

use super::support::{
    array_schema, boolean_schema, consensus_def, def, enum_string, integer_range, integer_schema,
    lifecycle_def, modality_schema, number_schema, object_schema, string_schema, value_schema,
};

const MAX_SEARCH_K: usize = 1000;
const MAX_TRAVERSE_HOPS: usize = 10;

pub const BUILTIN_TOOL_NAMES: [&str; 44] = [
    "calyx.abundance",
    "calyx.add_lens",
    "calyx.agree",
    "calyx.anchor",
    "calyx.anneal.status",
    "calyx.answer_trace",
    "calyx.bits",
    "calyx.create_vault",
    "calyx.define",
    "calyx.disagree",
    "calyx.guard.calibrate",
    "calyx.guard.check",
    "calyx.guard_generate",
    "calyx.history.diff",
    "calyx.history.restore",
    "calyx.history.state",
    "calyx.history.timeline",
    "calyx.ingest",
    "calyx.ingest_media",
    "calyx.ingest_structured",
    "calyx.kernel",
    "calyx.kernel_answer",
    "calyx.list_panel",
    "calyx.measure",
    "calyx.measure_structured",
    "calyx.neighbors",
    "calyx.park_lens",
    "calyx.profile_lens",
    "calyx.propose_lens",
    "calyx.provenance",
    "calyx.reactive.drain",
    "calyx.reactive.evaluate",
    "calyx.reactive.state",
    "calyx.reactive.subscribe",
    "calyx.reactive.unsubscribe",
    "calyx.reproduce",
    "calyx.retire_lens",
    "calyx.search",
    "calyx.search_skill",
    "calyx.skills",
    "calyx.transaction.apply",
    "calyx.transaction.state",
    "calyx.traverse",
    "calyx.verify_chain",
];

pub const MUTATING_TOOL_NAMES: [&str; 20] = [
    "calyx.add_lens",
    "calyx.agree",
    "calyx.anchor",
    "calyx.bits",
    "calyx.create_vault",
    "calyx.disagree",
    "calyx.guard.calibrate",
    "calyx.ingest",
    "calyx.ingest_media",
    "calyx.ingest_structured",
    "calyx.kernel",
    "calyx.park_lens",
    "calyx.propose_lens",
    "calyx.retire_lens",
    "calyx.history.restore",
    "calyx.reactive.subscribe",
    "calyx.reactive.evaluate",
    "calyx.reactive.drain",
    "calyx.reactive.unsubscribe",
    "calyx.transaction.apply",
];

pub fn builtin_tool_defs() -> Vec<ToolDef> {
    BUILTIN_TOOL_NAMES
        .iter()
        .map(|name| {
            builtin_tool_def(name)
                .expect("BUILTIN_TOOL_NAMES must only contain descriptor-backed names")
        })
        .collect()
}

pub fn builtin_tool_def(name: &str) -> Option<ToolDef> {
    Some(match name {
        "calyx.abundance" => def(
            name,
            "DDA abundance report",
            "DDA report: N, C(N,2), materialized, n_eff, DPI ceiling",
            object_schema(&[("vault", string_schema(), true)]),
        ),
        "calyx.add_lens" => def(
            name,
            "add one frozen lens to a vault panel",
            "add a measurement axis - the one call that replaces a whole pipeline",
            object_schema(&[
                ("vault", string_schema(), true),
                ("name", string_schema(), true),
                (
                    "runtime",
                    enum_string(&["tei-http", "onnx", "candle", "algorithmic"]),
                    true,
                ),
                ("endpoint", string_schema(), false),
                ("weights", string_schema(), false),
                ("shape", string_schema(), false),
                ("modality", modality_schema(), false),
            ]),
        ),
        "calyx.agree" => consensus_def(
            name,
            "find constellations consistent with a stored constellation",
            "find constellations consistent with this one on a given lens",
        ),
        "calyx.anchor" => def(
            name,
            "attach a grounded outcome",
            "attach a grounded outcome (test pass, thumbs, label)",
            object_schema(&[
                ("vault", string_schema(), true),
                ("cx_id", string_schema(), true),
                (
                    "kind",
                    enum_string(&[
                        "test_pass",
                        "thumbs_up",
                        "thumbs_down",
                        "speaker_match",
                        "style_hold",
                        "label",
                    ]),
                    true,
                ),
                ("label", string_schema(), false),
                ("value", value_schema(), true),
                ("confidence", number_schema(), false),
                ("source", string_schema(), false),
            ]),
        ),
        "calyx.anneal.status" => def(
            name,
            "inspect self-optimization state",
            "self-optimization state, tripwires, proposals",
            object_schema(&[("vault", string_schema(), true)]),
        ),
        "calyx.answer_trace" => def(
            name,
            "full lineage of a kernel answer or search result",
            "full lineage of a kernel answer or search result",
            object_schema(&[("answer_id", string_schema(), true)]),
        ),
        "calyx.bits" => def(
            name,
            "per-lens signal and panel sufficiency",
            "per-lens signal + panel sufficiency + deficit attribution",
            object_schema(&[
                ("vault", string_schema(), true),
                ("anchor", string_schema(), true),
                ("explain", boolean_schema(), false),
            ]),
        ),
        "calyx.create_vault" => def(
            name,
            "create a durable Calyx vault",
            "start a new database; picks text/code/civic/media-default panel",
            object_schema(&[
                ("name", string_schema(), true),
                (
                    "panel_template",
                    enum_string(&[
                        "text-default",
                        "code-default",
                        "civic-default",
                        "media-default",
                    ]),
                    false,
                ),
            ]),
        ),
        "calyx.define" => def(
            name,
            "return the cross-lens definition for a lens coordinate",
            "get a term's grounded definition across the other lenses",
            object_schema(&[
                ("vault", string_schema(), true),
                ("lens", integer_schema(), true),
                ("index", integer_schema(), true),
            ]),
        ),
        "calyx.disagree" => consensus_def(
            name,
            "find constellations anomalous relative to a stored constellation",
            "find constellations that are anomalous relative to this one",
        ),
        "calyx.guard.calibrate" => def(
            name,
            "calibrate a Gtau boundary",
            "calibrate the Gτ boundary for a domain",
            object_schema(&[
                ("vault", string_schema(), true),
                ("domain", string_schema(), true),
                ("set", string_schema(), true),
                ("target_far", number_schema(), true),
            ]),
        ),
        "calyx.guard.check" => def(
            name,
            "apply a calibrated Gtau boundary",
            "apply the Gτ boundary to a constellation or text",
            object_schema(&[
                ("vault", string_schema(), true),
                ("cx_id", string_schema(), false),
                ("text", string_schema(), false),
            ]),
        ),
        "calyx.guard_generate" => def(
            name,
            "identity-locked generation gate",
            "accept generated text only if it stays inside calibrated Gtau slots",
            object_schema(&[
                ("vault", string_schema(), true),
                ("candidate_text", string_schema(), true),
                ("identity_cx", string_schema(), false),
            ]),
        ),
        "calyx.ingest" => def(
            name,
            "ingest text into a Calyx vault",
            "store data -> constellation (auto multi-lens, idempotent)",
            object_schema(&[
                ("vault", string_schema(), true),
                ("input", string_schema(), false),
                ("batch", array_schema(string_schema()), false),
            ]),
        ),
        "calyx.ingest_media" => def(
            name,
            "ingest retained image/audio/video bytes into a Calyx vault",
            "store raw media bytes -> derived text -> linked constellations",
            object_schema(&[
                ("vault", string_schema(), true),
                ("file", string_schema(), true),
                ("modality", enum_string(&["image", "audio", "video"]), true),
            ]),
        ),
        "calyx.ingest_structured" => def(
            name,
            "ingest structured records into a Calyx vault",
            "store typed structured records through the active structured panel",
            object_schema(&[
                ("vault", string_schema(), true),
                ("record", structured_record_schema(), false),
                ("batch", array_schema(structured_record_schema()), false),
            ]),
        ),
        "calyx.kernel" => def(
            name,
            "build or read the grounding kernel",
            "build/get the grounding kernel + recall + grounding gaps",
            object_schema(&[
                ("vault", string_schema(), true),
                ("anchor", string_schema(), false),
                ("rebuild", boolean_schema(), false),
            ]),
        ),
        "calyx.kernel_answer" => def(
            name,
            "answer via the grounded kernel skeleton",
            "answer via the grounded kernel skeleton",
            object_schema(&[
                ("vault", string_schema(), true),
                ("query", string_schema(), true),
                ("anchor", string_schema(), false),
                ("explain", boolean_schema(), false),
            ]),
        ),
        "calyx.list_panel" => def(
            name,
            "list panel slots",
            "see lenses, their bits signal, and state",
            object_schema(&[("vault", string_schema(), true)]),
        ),
        "calyx.measure" => def(
            name,
            "measure text without storing it",
            "get the constellation without storing (for guarding a candidate)",
            object_schema(&[
                ("vault", string_schema(), true),
                ("input", string_schema(), true),
            ]),
        ),
        "calyx.measure_structured" => def(
            name,
            "measure a structured record without storing it",
            "preview typed structured-record slots before durable ingest",
            object_schema(&[
                ("vault", string_schema(), true),
                ("record", structured_record_schema(), true),
            ]),
        ),
        "calyx.neighbors" => def(
            name,
            "return per-lens neighbors of a stored constellation",
            "per-lens neighborhood of a known constellation",
            object_schema(&[
                ("vault", string_schema(), true),
                ("cx_id", string_schema(), true),
                ("slot", integer_schema(), false),
                ("k", integer_range(1, MAX_SEARCH_K), false),
            ]),
        ),
        "calyx.park_lens" => lifecycle_def(
            name,
            "park a panel slot",
            "sideline a lens without deleting its data",
        ),
        "calyx.profile_lens" => def(
            name,
            "profile a candidate lens",
            "get a capability card before committing to a lens",
            object_schema(&[
                (
                    "runtime",
                    enum_string(&["tei-http", "onnx", "candle", "algorithmic"]),
                    true,
                ),
                ("endpoint", string_schema(), false),
                ("weights", string_schema(), false),
                ("probe", string_schema(), false),
                ("modality", modality_schema(), false),
            ]),
        ),
        "calyx.propose_lens" => def(
            name,
            "propose a lens to close an intelligence gap",
            "ask Calyx what lens would close a sufficiency gap",
            object_schema(&[
                ("vault", string_schema(), true),
                ("anchor", string_schema(), true),
                ("max_vram_mb", number_schema(), false),
                ("max_ram_mb", number_schema(), false),
                ("max_ms_per_input", number_schema(), false),
            ]),
        ),
        "calyx.provenance" => def(
            name,
            "full lineage of a constellation",
            "full lineage of a constellation",
            object_schema(&[
                ("vault", string_schema(), true),
                ("cx_id", string_schema(), true),
            ]),
        ),
        "calyx.reproduce" => def(
            name,
            "replay a claim to verify bit-parity",
            "replay a claim to verify bit-parity",
            object_schema(&[
                ("vault", string_schema(), true),
                ("answer_id", string_schema(), true),
            ]),
        ),
        "calyx.retire_lens" => lifecycle_def(
            name,
            "retire a panel slot",
            "drop a low-signal lens permanently",
        ),
        "calyx.search" => def(
            name,
            "search a Calyx vault",
            "the everyday multi-lens search (RRF default, provenance attached)",
            object_schema(&[
                ("vault", string_schema(), true),
                ("query", string_schema(), true),
                ("k", integer_range(1, MAX_SEARCH_K), false),
                (
                    "fusion",
                    enum_string(&[
                        "rrf",
                        "weighted_rrf",
                        "single_lens",
                        "kernel_first",
                        "pipeline",
                    ]),
                    false,
                ),
                ("guard", enum_string(&["off", "in_region"]), false),
                ("explain", boolean_schema(), false),
                ("fresh", boolean_schema(), false),
                ("filter", json!({ "type": "object" }), false),
            ]),
        ),
        "calyx.search_skill" => def(
            name,
            "search inside a named skill scope",
            "search within a specific skill scope",
            object_schema(&[
                ("vault", string_schema(), true),
                ("skill", string_schema(), true),
                ("query", string_schema(), true),
            ]),
        ),
        "calyx.skills" => def(
            name,
            "return the hierarchical skill tree for a vault",
            "hierarchical-skill navigation",
            object_schema(&[("vault", string_schema(), true)]),
        ),
        "calyx.traverse" => def(
            name,
            "walk the vault association graph from a constellation",
            "causal/asymmetric walk from a constellation",
            object_schema(&[
                ("vault", string_schema(), true),
                ("cx_id", string_schema(), true),
                (
                    "direction",
                    enum_string(&["forward", "backward", "both"]),
                    true,
                ),
                ("hops", integer_range(1, MAX_TRAVERSE_HOPS), true),
            ]),
        ),
        "calyx.verify_chain" => def(
            name,
            "verify the ledger hash-chain",
            "tamper check: verify the Ledger hash-chain over a range",
            object_schema(&[
                ("vault", string_schema(), true),
                ("from_seq", integer_schema(), false),
                ("to_seq", integer_schema(), false),
            ]),
        ),
        _ => return super::authoring::builtin_tool_def(name),
    })
}

fn structured_record_schema() -> serde_json::Value {
    json!({
        "type": "object",
        "required": ["entity_type", "fields"],
        "properties": {
            "entity_type": string_schema(),
            "fields": {
                "type": "object",
                "additionalProperties": {
                    "oneOf": [
                        { "type": "object", "required": ["null"] },
                        { "type": "object", "required": ["bool"] },
                        { "type": "object", "required": ["i64"] },
                        { "type": "object", "required": ["u64"] },
                        { "type": "object", "required": ["f64"] },
                        { "type": "object", "required": ["text"] },
                        { "type": "object", "required": ["bytes"] }
                    ]
                }
            }
        }
    })
}

pub fn requires_authn(name: &str) -> Option<bool> {
    if MUTATING_TOOL_NAMES.contains(&name) {
        Some(true)
    } else if BUILTIN_TOOL_NAMES.contains(&name) {
        Some(false)
    } else {
        None
    }
}
