//! #797 FSV: real Ashen Reach corpus -> Lodestar graph kernel -> grounded answer.

use std::{fs, path::Path};

use calyx_core::{Anchor, AnchorKind, AnchorValue};
use litd_engine::{
    calyx_content::{
        EngineCalyxContentStore, EngineContentKind, EngineContentRecord, EngineContentSource,
    },
    calyx_editor_intelligence::{
        EngineEditorIntelligenceError, EngineEditorKernelAnswer, EngineEditorKernelAnswerRequest,
        answer_editor_lodestar,
    },
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    calyx_semantic::{build_engine_calyx_semantic_index, store_engine_calyx_semantic_index},
    fsv_artifacts::begin_issue_run,
};
use serde_json::json;

const CORPUS: &[(&str, &str)] = &[
    ("world-bible", "docs/lore/ashen-reach-world-bible.md"),
    ("cosmology", "docs/lore/ashen-reach-cosmology.md"),
    ("ages-gazetteer", "docs/lore/ashen-reach-ages-gazetteer.md"),
    (
        "pantheon-factions",
        "docs/lore/ashen-reach-pantheon-factions.md",
    ),
    (
        "peoples-legends",
        "docs/lore/ashen-reach-peoples-mourning-legends.md",
    ),
    ("cartography", "docs/lore/ashen-reach-cartography.md"),
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let run = begin_issue_run("issue797_lodestar_world_kernel")?;
    let vault_dir = run.run_dir().join("aster-vault");
    let database = EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir))?;
    let store = EngineCalyxContentStore::new(database.clone());
    let readbacks = CORPUS
        .iter()
        .map(|(id, path)| ingest_document(&store, id, Path::new(path)))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    let corpus_record_count = readbacks.len();
    let index_id = "issue797-ashen-reach-world-corpus";
    let index = build_engine_calyx_semantic_index(index_id, &readbacks)?;
    let stored_index = store_engine_calyx_semantic_index(&database, &index)?;

    let grounded = answer_editor_lodestar(
        &database,
        request(
            "issue797-grounded",
            index_id,
            "What is the Ashen Reach and how did the Sundering shape it?",
            6,
            2,
        ),
    )?;
    let answer: EngineEditorKernelAnswer = serde_json::from_value(grounded.ledger.payload.clone())?;
    let no_match = answer_editor_lodestar(
        &database,
        request(
            "issue797-no-match",
            index_id,
            "orbital spaceship quantum reactor",
            3,
            1,
        ),
    )?;
    let no_match_answer: EngineEditorKernelAnswer =
        serde_json::from_value(no_match.ledger.payload.clone())?;
    let insufficient = answer_editor_lodestar(
        &database,
        request("issue797-insufficient", index_id, "Sundering", 6, 6),
    )?;
    let insufficient_answer: EngineEditorKernelAnswer =
        serde_json::from_value(insufficient.ledger.payload.clone())?;
    let bad_bounds = answer_editor_lodestar(
        &database,
        request("issue797-bad-bounds", index_id, "Ashen Reach", 0, 1),
    );

    ensure(!answer.refused, "grounded world query refused")?;
    ensure(!answer.answer.is_empty(), "grounded answer is empty")?;
    ensure(
        !answer.provenance_refs.is_empty(),
        "source provenance missing",
    )?;
    ensure(
        !answer.association_path.is_empty(),
        "association path missing",
    )?;
    ensure(
        !answer.lodestar_ledger_refs.is_empty(),
        "Lodestar ledger refs missing",
    )?;
    ensure(answer.kernel_member_count > 0, "kernel has no members")?;
    ensure(
        answer.corpus_record_count == corpus_record_count,
        "corpus count mismatch",
    )?;
    ensure(no_match_answer.refused, "no-match query did not refuse")?;
    ensure(
        insufficient_answer.refused,
        "insufficient-grounding query did not refuse",
    )?;
    ensure(
        matches!(
            bad_bounds,
            Err(EngineEditorIntelligenceError::InvalidInput { .. })
        ),
        "invalid kernel bounds did not fail loud",
    )?;

    let report = json!({
        "schema": "litd.engine.issue797.lodestar_world_kernel_fsv.v1",
        "issue": 797,
        "source_of_truth": {
            "corpus_paths": CORPUS.iter().map(|(_, path)| *path).collect::<Vec<_>>(),
            "semantic_index_database_sha256": stored_index.database.sha256,
            "semantic_index_fingerprint": index.index_fingerprint,
            "vault_dir": vault_dir.display().to_string(),
            "manual_gate": "read back this report, corpus files, vault rows, kernel path, provenance, and ledger refs through Synapse"
        },
        "grounded": { "database": grounded.database, "ledger": grounded.ledger, "answer": answer },
        "edges": {
            "no_match_refused": no_match_answer.refused,
            "no_match_code": no_match_answer.refusal_code,
            "insufficient_hits_refused": insufficient_answer.refused,
            "insufficient_hits_code": insufficient_answer.refusal_code,
            "invalid_bounds_failed_loud": bad_bounds.is_err()
        },
        "acceptance": {
            "grounded": true,
            "provenance_backed": true,
            "real_lodestar_ledger": true,
            "edge_count": 3
        }
    });
    let readback = run.write_report(&report)?;
    println!(
        "ISSUE797_LODESTAR_WORLD_KERNEL_FSV report={} sha256={} corpus={} kernel_members={} path_nodes={} ledger_refs={} edges=3",
        readback.path.display(),
        readback.sha256,
        corpus_record_count,
        answer.kernel_member_count,
        answer.association_path.len(),
        answer.lodestar_ledger_refs.len()
    );
    Ok(())
}

fn ingest_document(
    store: &EngineCalyxContentStore,
    id: &str,
    path: &Path,
) -> Result<
    Vec<litd_engine::calyx_content::EngineContentConstellationReadback>,
    Box<dyn std::error::Error>,
> {
    // Resolve corpus docs from the workspace root regardless of the CWD the example gate
    // launches from (`cargo test --example` runs with the package root as CWD, #1515); keep
    // the clean repo-relative `path` as the stored provenance identifier.
    let text = fs::read_to_string(litd_engine::fsv_artifacts::workspace_path(path))?;
    let hash = litd_hash::sha256_hex(text.as_bytes());
    markdown_sections(&text)
        .into_iter()
        .take(2)
        .enumerate()
        .map(|(chunk, section)| {
            Ok(store.put_content(&EngineContentRecord {
                kind: EngineContentKind::Lore,
                id: format!("{id}-{chunk:03}"),
                display_name: first_heading(section).to_string(),
                payload: json!({ "document_section": section, "canonical": true }),
                source: EngineContentSource {
                    path: format!("{}#section-{chunk:03}", path.display()),
                    author: "tracked-ashen-reach-canon".to_string(),
                    source_hash: hash.clone(),
                },
                anchors: vec![Anchor {
                    kind: AnchorKind::Label("canonical-world-corpus".to_string()),
                    value: AnchorValue::Text("canonical-world-corpus".to_string()),
                    source: path.display().to_string(),
                    observed_at: 1_786_000_000,
                    confidence: 1.0,
                }],
            })?)
        })
        .collect()
}

fn markdown_sections(text: &str) -> Vec<&str> {
    let mut starts = text
        .match_indices("\n## ")
        .map(|(offset, _)| offset + 1)
        .collect::<Vec<_>>();
    starts.insert(0, 0);
    starts
        .iter()
        .enumerate()
        .map(|(index, start)| {
            let end = starts.get(index + 1).copied().unwrap_or(text.len());
            text[*start..end].trim()
        })
        .filter(|section| !section.is_empty())
        .collect()
}

fn request(
    action_id: &str,
    index_id: &str,
    query: &str,
    max_kernel_hits: usize,
    min_grounding_hits: usize,
) -> EngineEditorKernelAnswerRequest {
    EngineEditorKernelAnswerRequest {
        action_id: action_id.to_string(),
        semantic_index_id: index_id.to_string(),
        query: query.to_string(),
        max_kernel_hits,
        min_grounding_hits,
    }
}

fn first_heading(text: &str) -> &str {
    text.lines()
        .find_map(|line| line.strip_prefix("# ").or_else(|| line.strip_prefix("## ")))
        .unwrap_or("Untitled canon")
}

fn ensure(condition: bool, message: &str) -> Result<(), Box<dyn std::error::Error>> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}
