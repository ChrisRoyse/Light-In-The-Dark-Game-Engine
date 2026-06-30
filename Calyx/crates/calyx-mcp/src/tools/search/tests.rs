use calyx_core::VaultStore;
use calyx_ward::GuardProfile;
use serde_json::json;

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_registry::load_vault_panel_state;

mod support;

use support::*;

#[test]
fn minimal_search_returns_provenanced_hits() {
    let _env = TestEnv::new("minimal");
    let server = server();
    vault_with_algorithmic_data(&server, "v");

    let result = call_ok(
        &server,
        5,
        "calyx.search",
        json!({"vault": "v", "query": "alpha"}),
    );

    let hits = result["hits"].as_array().unwrap();
    assert!(!hits.is_empty());
    assert!(hits.iter().all(|hit| hit["provenance"].is_object()));
    assert!(hits.iter().all(|hit| hit["per_lens"].is_null()));
}

#[test]
fn search_fails_closed_when_ledger_chain_is_tampered() {
    let env = TestEnv::new("ledger-tamper");
    let server = server();
    let created = call_ok(&server, 1, "calyx.create_vault", json!({"name": "v"}));
    call_ok(
        &server,
        2,
        "calyx.add_lens",
        json!({"vault": "v", "name": "byte_axis", "runtime": "algorithmic"}),
    );
    call_ok(
        &server,
        3,
        "calyx.ingest",
        json!({"vault": "v", "input": "alpha"}),
    );
    let vault_id = created["vault_id"].as_str().unwrap();
    tamper_ledger_row(&env.vault_path(vault_id), 0);

    let error = call_err(
        &server,
        4,
        "calyx.search",
        json!({"vault": "v", "query": "alpha"}),
    );

    assert_eq!(error.code, -32000);
    assert_eq!(
        error.data.unwrap()["calyx_code"],
        "CALYX_LEDGER_CHAIN_BROKEN"
    );
}

#[test]
fn search_explain_includes_per_lens_breakdown() {
    let _env = TestEnv::new("explain");
    let server = server();
    vault_with_algorithmic_data(&server, "v");

    let result = call_ok(
        &server,
        6,
        "calyx.search",
        json!({"vault": "v", "query": "alpha", "explain": true}),
    );

    let first = &result["hits"].as_array().unwrap()[0];
    let per_lens = first["per_lens"].as_array().unwrap();
    assert!(!per_lens.is_empty());
    for field in ["slot", "rank", "raw", "weight", "contribution"] {
        assert!(per_lens[0].get(field).is_some(), "missing {field}");
    }
}

#[test]
fn search_fresh_flag_is_reflected_in_hit_freshness() {
    let _env = TestEnv::new("freshness");
    let server = server();
    vault_with_algorithmic_data(&server, "v");

    let fresh = call_ok(
        &server,
        40,
        "calyx.search",
        json!({"vault": "v", "query": "alpha", "fresh": true}),
    );
    let stale_ok = call_ok(
        &server,
        41,
        "calyx.search",
        json!({"vault": "v", "query": "alpha", "fresh": false}),
    );

    let fresh_hit = &fresh["hits"].as_array().unwrap()[0];
    let stale_hit = &stale_ok["hits"].as_array().unwrap()[0];
    assert_eq!(fresh_hit["freshness"]["policy"], "fresh_derived");
    assert_eq!(fresh_hit["freshness"]["stale_by"], 0);
    assert_eq!(stale_hit["freshness"]["policy"], "stale_ok");
    assert_eq!(stale_hit["freshness"]["stale_by"], 0);
    maybe_write_fsv_json(
        "mcp-search-freshness-readback.json",
        &json!({
            "source_of_truth": "JSON-RPC calyx.search rendered hit freshness objects",
            "fresh_true_response": fresh,
            "fresh_false_response": stale_ok,
        }),
    );
}

#[test]
fn kernel_answer_without_anchor_is_provisional_and_traceable() {
    let _env = TestEnv::new("kernel-provisional");
    let server = server();
    vault_with_algorithmic_data(&server, "v");

    let before_missing = call_err(
        &server,
        7,
        "calyx.answer_trace",
        json!({"answer_id": "0000000000000000000000000000000000000000000000000000000000000000"}),
    );

    let answer = call_ok(
        &server,
        8,
        "calyx.kernel_answer",
        json!({"vault": "v", "query": "alpha"}),
    );
    let answer_id = answer["answer_id"].as_str().unwrap();
    let trace = call_ok(
        &server,
        9,
        "calyx.answer_trace",
        json!({"answer_id": answer_id}),
    );

    assert_eq!(before_missing.code, -32000);
    assert_eq!(answer["trust"], "provisional");
    assert_eq!(answer["recall"], 0.0);
    assert!(!answer_id.is_empty());
    assert!(answer["trace_ledger_seq"].as_u64().unwrap() > 0);
    assert!(!answer["citations"].as_array().unwrap().is_empty());
    assert!(
        answer["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|gap| gap.as_str().unwrap().contains("provisional"))
    );
    assert_eq!(trace["answer_id"], answer_id);
    assert_eq!(trace["complete"], false);
    assert_eq!(trace["trusted"], false);
    assert_eq!(trace["answer_seq"], answer["trace_ledger_seq"]);
    assert!(!trace["retrieval_steps"].as_array().unwrap().is_empty());
    assert!(
        trace["ledger_refs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["role"] == "answer" && entry["seq"] == answer["trace_ledger_seq"])
    );
    maybe_write_fsv_json(
        "mcp-kernel-answer-provisional-readback.json",
        &json!({
            "source_of_truth": "Aster Ledger CF read through calyx.answer_trace after calyx.kernel_answer",
            "trigger": "calyx.kernel_answer without a matching anchor",
            "before": {
                "missing_trace_error_code": before_missing.code,
                "missing_trace_calyx_code": before_missing.data.unwrap()["calyx_code"],
            },
            "after": {
                "answer": answer,
                "trace": trace,
            },
        }),
    );
}

#[test]
fn kernel_answer_with_anchor_writes_trusted_answer_trace() {
    let _env = TestEnv::new("kernel-anchored");
    let server = server();
    let ingested = vault_with_algorithmic_data(&server, "v");
    let cx_id = ingested[0]["cx_id"].as_str().unwrap();
    let anchor = call_ok(
        &server,
        7,
        "calyx.anchor",
        json!({
            "vault": "v",
            "cx_id": cx_id,
            "kind": "label",
            "label": "design",
            "value": true,
            "confidence": 1.0,
            "source": "issue1196-fsv",
        }),
    );

    let answer = call_ok(
        &server,
        8,
        "calyx.kernel_answer",
        json!({"vault": "v", "query": "alpha", "anchor": "label:design", "explain": true}),
    );
    let answer_id = answer["answer_id"].as_str().unwrap();
    let trace = call_ok(
        &server,
        9,
        "calyx.answer_trace",
        json!({"answer_id": answer_id}),
    );

    assert_eq!(answer["trust"], "anchored");
    assert!(answer["recall"].as_f64().unwrap() > 0.0);
    assert!(
        answer["citations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|citation| citation["grounded"] == true)
    );
    assert_eq!(trace["answer_id"], answer_id);
    assert_eq!(trace["complete"], true);
    assert_eq!(trace["trusted"], true);
    assert_eq!(trace["answer_seq"], answer["trace_ledger_seq"]);
    assert!(!trace["retrieval_steps"].as_array().unwrap().is_empty());
    assert!(
        trace["retrieval_steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|step| step["cx_id"] == cx_id)
    );
    maybe_write_fsv_json(
        "mcp-kernel-answer-anchored-readback.json",
        &json!({
            "source_of_truth": "Aster Ledger CF read through calyx.answer_trace after calyx.anchor and calyx.kernel_answer",
            "trigger": "calyx.kernel_answer with label:design anchor",
            "anchor": anchor,
            "answer": answer,
            "trace": trace,
        }),
    );
}

#[test]
fn kernel_answer_empty_corpus_fails_closed_without_answer_trace() {
    let _env = TestEnv::new("kernel-empty");
    let server = server();
    call_ok(&server, 1, "calyx.create_vault", json!({"name": "v"}));

    let error = call_err(
        &server,
        2,
        "calyx.kernel_answer",
        json!({"vault": "v", "query": "alpha"}),
    );
    let missing = call_err(
        &server,
        3,
        "calyx.answer_trace",
        json!({"answer_id": "0000000000000000000000000000000000000000000000000000000000000000"}),
    );

    assert_eq!(error.code, -32000);
    let data = error.data.unwrap();
    assert_eq!(data["calyx_code"], "CALYX_KERNEL_UNGROUNDED");
    assert_eq!(data["remediation"], "add anchors (grounding_gaps)");
    assert_eq!(missing.code, -32000);
    assert_eq!(
        missing.data.unwrap()["calyx_code"],
        "CALYX_VAULT_ACCESS_DENIED"
    );
    maybe_write_fsv_json(
        "mcp-kernel-answer-empty-corpus-readback.json",
        &json!({
            "source_of_truth": "calyx.answer_trace scans Aster Ledger CF after failed calyx.kernel_answer",
            "trigger": "calyx.kernel_answer on a real empty vault",
            "after": {
                "kernel_answer_error": data,
                "missing_trace_error_code": missing.code,
            },
        }),
    );
}

#[test]
fn neighbors_returns_bounded_scores_for_known_cx() {
    let _env = TestEnv::new("neighbors");
    let server = server();
    let ingested = vault_with_algorithmic_data(&server, "v");
    let cx_id = ingested[0]["cx_id"].as_str().unwrap();

    let result = call_ok(
        &server,
        8,
        "calyx.neighbors",
        json!({"vault": "v", "cx_id": cx_id, "k": 5}),
    );

    let neighbors = result["neighbors"].as_array().unwrap();
    assert!(!neighbors.is_empty());
    assert!(neighbors.len() <= 5);
    for item in neighbors {
        let score = item["score"].as_f64().unwrap();
        assert!((0.0..=1.0).contains(&score));
        assert!(item["cx_id"].as_str().unwrap().len() == 32);
    }
}

#[test]
fn empty_vault_search_returns_empty_hits_without_error() {
    let _env = TestEnv::new("empty");
    let server = server();
    call_ok(&server, 9, "calyx.create_vault", json!({"name": "v"}));

    let result = call_ok(
        &server,
        10,
        "calyx.search",
        json!({"vault": "v", "query": "alpha"}),
    );

    assert_eq!(result["hits"].as_array().unwrap().len(), 0);
}

#[test]
fn invalid_search_arguments_are_invalid_params() {
    let _env = TestEnv::new("invalid");
    let server = server();

    let zero_k = call_err(
        &server,
        11,
        "calyx.search",
        json!({"vault": "v", "query": "alpha", "k": 0}),
    );
    let bad_fusion = call_err(
        &server,
        12,
        "calyx.search",
        json!({"vault": "v", "query": "alpha", "fusion": "unknown"}),
    );

    assert_eq!(zero_k.code, -32602);
    assert_eq!(bad_fusion.code, -32602);
}

#[test]
fn in_region_guard_requires_calibration() {
    let _env = TestEnv::new("guard");
    let server = server();
    vault_with_algorithmic_data(&server, "v");

    let error = call_err(
        &server,
        13,
        "calyx.search",
        json!({"vault": "v", "query": "alpha", "guard": "in_region"}),
    );

    assert_eq!(error.code, -32000);
    assert_eq!(error.data.unwrap()["calyx_code"], "CALYX_GUARD_PROVISIONAL");
}

#[test]
fn in_region_guard_uses_calibrated_ward_profile() {
    let env = TestEnv::new("guard-calibrated");
    let server = server();
    let created = call_ok(&server, 1, "calyx.create_vault", json!({"name": "v"}));
    call_ok(
        &server,
        2,
        "calyx.add_lens",
        json!({"vault": "v", "name": "byte_axis", "runtime": "algorithmic"}),
    );
    call_ok(
        &server,
        3,
        "calyx.ingest",
        json!({"vault": "v", "input": "alpha"}),
    );
    call_ok(
        &server,
        4,
        "calyx.ingest",
        json!({"vault": "v", "input": "beta"}),
    );
    let vault_id = created["vault_id"].as_str().unwrap();
    let vault_path = env.vault_path(vault_id);
    write_calibrated_default_guard(&vault_path, vault_id, "v", 0.0);

    let result = call_ok(
        &server,
        5,
        "calyx.search",
        json!({"vault": "v", "query": "alpha", "guard": "in_region", "explain": true}),
    );

    let hits = result["hits"].as_array().unwrap();
    assert!(!hits.is_empty());
    let evidence = &hits[0]["guard"]["evidence"];
    assert_eq!(evidence["mode"], "in_region_only");
    assert_eq!(evidence["verdict"]["overall_pass"], true);
    assert_eq!(evidence["verdict"]["provisional"], false);
    assert!(evidence["verdict"]["per_slot"].as_array().unwrap()[0]["tau"].is_number());
    assert!(result["dropped_guard_hits"].as_array().is_some());

    let state = load_vault_panel_state(&vault_path).expect("load panel state after search");
    let vault_id = vault_id.parse().expect("parse vault id");
    let vault = AsterVault::open(
        &vault_path,
        vault_id,
        crate::tools::vault::store::vault_salt(vault_id, "v"),
        VaultOptions::default(),
    )
    .expect("open vault readback");
    let guard_bytes = vault
        .read_cf_at(vault.snapshot(), ColumnFamily::Guard, b"profile\0default")
        .expect("read guard cf")
        .expect("guard row exists");
    let profile: GuardProfile = serde_json::from_slice(&guard_bytes).expect("profile readback");
    maybe_write_fsv_json(
        "mcp-guarded-search-readback.json",
        &json!({
            "source_of_truth": "Aster Guard CF profile\\0default row and JSON-RPC calyx.search response",
            "vault_path": vault_path,
            "panel_version": state.panel.version,
            "guard_cf": {
                "key_hex": "70726f66696c650064656661756c74",
                "bytes_len": guard_bytes.len(),
                "required_slots": profile.required_slots,
                "tau": profile.tau,
                "calibrated": profile.is_calibrated(),
            },
            "search_response": result,
        }),
    );
}
