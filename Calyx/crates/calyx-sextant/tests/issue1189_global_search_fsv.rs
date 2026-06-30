use calyx_core::{Modality, VaultStore};
use calyx_sextant::{
    CALYX_SEXTANT_GLOBAL_SEARCH_EMPTY_CORPUS, CALYX_SEXTANT_GLOBAL_SEARCH_INVALID,
    CALYX_SEXTANT_GLOBAL_SEARCH_LIMIT, CALYX_SEXTANT_GLOBAL_SEARCH_NO_RELEVANT_HITS,
    GlobalSearchConfig, GlobalSearchIndex,
};
use serde_json::json;

#[path = "issue1189_global_search_fsv/support.rs"]
mod support;
use support::*;

#[test]
fn issue1189_global_search_source_of_truth_fsv() {
    let root = fsv_root();
    reset_dir(&root);
    let vault_dir = root.join("vault");
    let vault = durable_vault(&vault_dir);
    let mut config = GlobalSearchConfig::multimodal("issue1189-editor-global-search", 1189);
    config.max_k = 4;

    let empty_before = raw_state(&vault);
    let empty = match GlobalSearchIndex::build(&vault, config.clone(), Vec::new()) {
        Ok(_) => panic!("empty corpus unexpectedly built"),
        Err(error) => error,
    };
    let empty_after = raw_state(&vault);
    assert_eq!(empty.code, CALYX_SEXTANT_GLOBAL_SEARCH_EMPTY_CORPUS);
    assert_eq!(empty_before, empty_after);
    println!("ISSUE1189_EMPTY_BEFORE={}", compact(&empty_before));
    println!("ISSUE1189_EMPTY_AFTER={}", compact(&empty_after));

    let before_build = raw_state(&vault);
    let index =
        GlobalSearchIndex::build(&vault, config.clone(), known_corpus()).expect("build corpus");
    let after_build = raw_state(&vault);
    assert_eq!(after_build["base_rows"], json!(6));
    assert!(after_build["graph_rows"].as_u64().unwrap() >= 2);
    println!("ISSUE1189_BUILD_BEFORE={}", compact(&before_build));
    println!("ISSUE1189_BUILD_AFTER={}", compact(&after_build));

    let meaning_before = raw_state(&vault);
    let meaning = index
        .search(&vault, meaning_query())
        .expect("semantic meaning query");
    let meaning_after = raw_state(&vault);
    assert_eq!(
        meaning.hit_documents[0].document_id,
        "unit_ember_sunspire_mage"
    );
    assert!(meaning.hits.iter().all(|hit| {
        matches!(
            hit.provenance_source,
            calyx_sextant::ProvenanceSource::Stored
        )
    }));
    assert!(ledger_has_status(
        &vault,
        "meaning-sunspire-mage",
        "success"
    ));
    println!("ISSUE1189_MEANING_BEFORE={}", compact(&meaning_before));
    println!("ISSUE1189_MEANING_AFTER={}", compact(&meaning_after));

    let cross_before = raw_state(&vault);
    let cross_modal = index
        .search(&vault, cross_modal_query())
        .expect("text to image shared-space query");
    let cross_after = raw_state(&vault);
    assert_eq!(
        cross_modal.hit_documents[0].document_id,
        "asset_sunspire_gate_concept"
    );
    assert_eq!(cross_modal.hit_documents[0].modality, Modality::Image);
    assert!(ledger_has_status(
        &vault,
        "text-to-image-sunspire",
        "success"
    ));
    println!("ISSUE1189_CROSS_BEFORE={}", compact(&cross_before));
    println!("ISSUE1189_CROSS_AFTER={}", compact(&cross_after));

    let image_cx = cx_for_document(&index, "asset_sunspire_gate_concept");
    let by_example_before = raw_state(&vault);
    let by_example = index
        .search(&vault, by_example_query(image_cx))
        .expect("query by example");
    let by_example_after = raw_state(&vault);
    assert_eq!(
        by_example.hit_documents[0].document_id,
        "asset_sunspire_gate_concept"
    );
    assert!(ledger_has_status(&vault, "by-example-image", "success"));
    println!("ISSUE1189_EXAMPLE_BEFORE={}", compact(&by_example_before));
    println!("ISSUE1189_EXAMPLE_AFTER={}", compact(&by_example_after));

    let max_before = raw_state(&vault);
    let max_query = max_k_query(config.max_k);
    let max_report = index.search(&vault, max_query).expect("max-k boundary");
    let max_after = raw_state(&vault);
    assert!(max_report.hits.len() <= config.max_k);
    assert!(ledger_has_status(&vault, "max-k-boundary", "success"));
    println!("ISSUE1189_MAX_BEFORE={}", compact(&max_before));
    println!("ISSUE1189_MAX_AFTER={}", compact(&max_after));

    let ood_before = raw_state(&vault);
    let ood = index
        .search(&vault, ood_query())
        .expect_err("OOD query fails closed");
    let ood_after = raw_state(&vault);
    assert_eq!(ood.code, CALYX_SEXTANT_GLOBAL_SEARCH_NO_RELEVANT_HITS);
    assert!(ledger_has_status(&vault, "ood-image-query", "failure"));
    println!("ISSUE1189_OOD_BEFORE={}", compact(&ood_before));
    println!("ISSUE1189_OOD_AFTER={}", compact(&ood_after));

    let invalid_before = raw_state(&vault);
    let invalid = index
        .search(&vault, invalid_missing_vector_query())
        .expect_err("missing dense vector fails closed");
    let invalid_after = raw_state(&vault);
    assert_eq!(invalid.code, CALYX_SEXTANT_GLOBAL_SEARCH_INVALID);
    assert!(ledger_has_status(
        &vault,
        "invalid-missing-vector",
        "failure"
    ));
    println!("ISSUE1189_INVALID_BEFORE={}", compact(&invalid_before));
    println!("ISSUE1189_INVALID_AFTER={}", compact(&invalid_after));

    let over_limit_before = raw_state(&vault);
    let over_limit = index
        .search(&vault, over_limit_query(config.max_k + 1))
        .expect_err("over max-k fails closed");
    let over_limit_after = raw_state(&vault);
    assert_eq!(over_limit.code, CALYX_SEXTANT_GLOBAL_SEARCH_LIMIT);
    assert!(ledger_has_status(&vault, "over-limit-k", "failure"));
    println!(
        "ISSUE1189_OVER_LIMIT_BEFORE={}",
        compact(&over_limit_before)
    );
    println!("ISSUE1189_OVER_LIMIT_AFTER={}", compact(&over_limit_after));

    let reopened = durable_vault(&vault_dir);
    let reopened_state = raw_state(&reopened);
    assert_eq!(reopened_state["base_rows"], after_build["base_rows"]);
    assert_eq!(reopened_state["graph_rows"], over_limit_after["graph_rows"]);
    for cx_id in index.documents().keys() {
        reopened
            .get(*cx_id, reopened.snapshot())
            .expect("reopened base constellation exists");
    }

    let artifact = json!({
        "source_of_truth": {
            "base": "Aster Base CF constellation rows",
            "graph": "Aster Graph CF wide-column corpus/query ledgers"
        },
        "corpus_readback": index.corpus_readback(),
        "states": {
            "empty_before": empty_before,
            "empty_after": empty_after,
            "before_build": before_build,
            "after_build": after_build,
            "meaning_before": meaning_before,
            "meaning_after": meaning_after,
            "cross_before": cross_before,
            "cross_after": cross_after,
            "by_example_before": by_example_before,
            "by_example_after": by_example_after,
            "max_before": max_before,
            "max_after": max_after,
            "ood_before": ood_before,
            "ood_after": ood_after,
            "invalid_before": invalid_before,
            "invalid_after": invalid_after,
            "over_limit_before": over_limit_before,
            "over_limit_after": over_limit_after,
            "reopened": reopened_state
        },
        "happy_path": {
            "meaning_hits": hit_docs(&meaning),
            "cross_modal_hits": hit_docs(&cross_modal),
            "by_example_hits": hit_docs(&by_example),
            "max_k_hit_count": max_report.hits.len()
        },
        "edge_errors": {
            "empty_corpus": empty.code,
            "ood": ood.code,
            "invalid_missing_vector": invalid.code,
            "over_limit": over_limit.code
        },
        "graph_ledgers": graph_ledgers(&vault),
        "base_documents": index
            .documents()
            .values()
            .map(|doc| json!({
                "cx_id": doc.cx_id,
                "document_id": doc.document_id,
                "title": doc.title,
                "modality": doc.modality,
                "indexed_slots": doc.indexed_slots,
            }))
            .collect::<Vec<_>>()
    });
    let path = root.join("issue1189-global-search-readback.json");
    write_json(&path, &artifact);
    write_blake3_sums(&root);
    println!("ISSUE1189_GLOBAL_SEARCH_READBACK={}", path.display());
}
