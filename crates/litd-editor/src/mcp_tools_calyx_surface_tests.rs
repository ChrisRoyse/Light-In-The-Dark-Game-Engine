use super::*;
use serde_json::{Value, json};
use std::sync::Mutex;

static ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn calyx_surface_manifest_matches_live_registry() {
    let manifest = default_engine_calyx_mcp_surface_manifest().unwrap();
    let report = build_engine_calyx_mcp_surface_report(&manifest).unwrap();

    assert_eq!(report.parent_issue, 1201);
    assert_eq!(report.tool_count, 38);
    assert_eq!(report.expected_tool_count, EXPECTED_CALYX_MCP_TOOLS.len());
    assert_eq!(report.mutating_tool_count, 18);
    assert_eq!(report.readback_tool_count, 20);
    assert_eq!(report.local_only_count, 38);
    assert_eq!(report.jsonrpc_error_preserving_count, 38);
    assert_eq!(manifest.expected_tools, expected_tool_vec());
    assert_eq!(
        manifest
            .tools
            .iter()
            .map(|tool| tool.tool_name.as_str())
            .collect::<Vec<_>>(),
        EXPECTED_CALYX_MCP_TOOLS
    );
    assert!(!report.source_tool_fingerprint.is_empty());
    assert!(!report.surface_fingerprint.is_empty());
}

#[test]
fn abundance_call_matches_direct_source_readback() {
    let _guard = EnvGuard::set_calyx_home("abundance-parity");
    let created = call_engine_calyx_mcp_tool(
        "calyx.create_vault",
        json!({
            "name": "issue1201_abundance"
        }),
    )
    .unwrap();
    assert!(created.error.is_none());

    let readback = readback_engine_calyx_mcp_tool_call(
        "calyx.abundance",
        json!({
            "vault": "issue1201_abundance"
        }),
    )
    .unwrap();

    assert!(readback.parity);
    let payload = tool_payload(&readback.engine_response);
    assert_eq!(payload["n"], 0);
    assert_eq!(payload["materialized"], 0);
    assert_eq!(payload["panel_size"], 8);
    assert_eq!(readback.engine_response, readback.source_response);
    assert!(!readback.response_fingerprint.is_empty());
}

#[test]
fn invalid_arguments_fail_loud_as_jsonrpc_invalid_params() {
    let response = call_engine_calyx_mcp_tool("calyx.profile_lens", json!({})).unwrap();
    let error = response.error.unwrap();

    assert_eq!(error.code, -32602);
    assert!(
        error
            .message
            .contains("calyx.profile_lens invalid arguments")
    );
    assert!(error.data.is_none());
}

#[test]
fn missing_vault_returns_structured_calyx_error() {
    let _guard = EnvGuard::set_calyx_home("missing-vault");
    let response = call_engine_calyx_mcp_tool(
        "calyx.list_panel",
        json!({
            "vault": "missing_issue1201_vault"
        }),
    )
    .unwrap();
    let error = response.error.unwrap();
    let data = error.data.unwrap();

    assert_eq!(error.code, -32000);
    assert_eq!(data["calyx_code"], "CALYX_VAULT_ACCESS_DENIED");
    assert!(error.message.contains("missing_issue1201_vault"));
    assert!(!data["remediation"].as_str().unwrap().is_empty());
}

#[test]
fn mutating_parity_readback_is_rejected_before_calling_tool() {
    let _guard = EnvGuard::set_calyx_home("mutating-replay");
    let err = readback_engine_calyx_mcp_tool_call(
        "calyx.create_vault",
        json!({
            "name": "should_not_be_created"
        }),
    )
    .unwrap_err();

    match err {
        EngineError::UiRenderInvalidConfig { field, reason } => {
            assert_eq!(field, "editor.mcp_tools.calyx_surface.replay");
            assert!(reason.contains("mutates or authenticates state"));
        }
        other => panic!("expected UiRenderInvalidConfig, got {other:?}"),
    }
    let home = std::env::var_os("CALYX_HOME").unwrap();
    assert!(
        !std::path::PathBuf::from(home)
            .join("vaults")
            .join("index.json")
            .exists()
    );
}

fn tool_payload(response: &JsonRpcResponse) -> Value {
    let text = response.result.as_ref().unwrap()["content"][0]["text"]
        .as_str()
        .unwrap();
    serde_json::from_str(text).unwrap()
}

struct EnvGuard {
    old: Option<std::ffi::OsString>,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl EnvGuard {
    fn set_calyx_home(name: &str) -> Self {
        let lock = ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let old = std::env::var_os("CALYX_HOME");
        let home =
            std::env::temp_dir().join(format!("litd-calyx-surface-{name}-{}", std::process::id()));
        if home.exists() {
            std::fs::remove_dir_all(&home).unwrap();
        }
        std::fs::create_dir_all(&home).unwrap();
        unsafe {
            std::env::set_var("CALYX_HOME", &home);
        }
        Self { old, _lock: lock }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        unsafe {
            match &self.old {
                Some(value) => std::env::set_var("CALYX_HOME", value),
                None => std::env::remove_var("CALYX_HOME"),
            }
        }
    }
}
