//! Local JSON-RPC/MCP loopback scaffold over the shared capability layer.

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::capabilities::{
    CapabilityLayerManifest, CapabilityOperation, default_capability_layer_manifest,
};

use self::mcp_loopback_store::{
    McpLoopbackCallRecord, McpLoopbackLedgerReadback, write_mcp_loopback_ledger,
};

#[path = "mcp_loopback_store.rs"]
mod mcp_loopback_store;

pub use mcp_loopback_store::{
    MCP_LOOPBACK_LEDGER_SCHEMA, McpLoopbackCallLedger, read_mcp_loopback_ledger,
    validate_mcp_loopback_ledger,
};

pub const TOOLS_LIST_METHOD: &str = "tools/list";
pub const TOOLS_CALL_METHOD: &str = "tools/call";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpLoopbackJsonRpcRequest {
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Value,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpLoopbackJsonRpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<McpLoopbackJsonRpcError>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpLoopbackJsonRpcError {
    pub code: i64,
    pub message: String,
    pub data: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpLoopbackToolCallParams {
    pub name: String,
    pub arguments: McpLoopbackToolCallArguments,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpLoopbackToolCallArguments {
    pub ledger_path: std::path::PathBuf,
    pub ledger_id: String,
    pub request_id: String,
    pub requested_by: String,
    pub payload: Value,
}

pub fn handle_mcp_loopback_request(
    request: McpLoopbackJsonRpcRequest,
) -> McpLoopbackJsonRpcResponse {
    let id = request.id.clone();
    if request.jsonrpc != "2.0" {
        return jsonrpc_error(
            id,
            -32600,
            "Invalid Request",
            json!({ "reason": "jsonrpc must equal 2.0" }),
        );
    }
    let manifest = match default_capability_layer_manifest() {
        Ok(manifest) => manifest,
        Err(error) => {
            return jsonrpc_error(
                id,
                -32000,
                "Capability manifest unavailable",
                json!({ "error": error.to_string() }),
            );
        }
    };
    match request.method.as_str() {
        TOOLS_LIST_METHOD => tools_list(id, &manifest),
        TOOLS_CALL_METHOD => tools_call(id, &manifest, request.params),
        other => jsonrpc_error(id, -32601, "Method not found", json!({ "method": other })),
    }
}

pub fn handle_mcp_loopback_json(value: Value) -> McpLoopbackJsonRpcResponse {
    match serde_json::from_value::<McpLoopbackJsonRpcRequest>(value) {
        Ok(request) => handle_mcp_loopback_request(request),
        Err(error) => jsonrpc_error(
            Value::Null,
            -32600,
            "Invalid Request",
            json!({ "reason": format!("decode JSON-RPC request: {error}") }),
        ),
    }
}

fn tools_list(id: Value, manifest: &CapabilityLayerManifest) -> McpLoopbackJsonRpcResponse {
    let tools = manifest
        .loopback_server
        .tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.tool_name,
                "description": format!("LitD shared capability operation {}", tool.operation_id),
                "inputSchema": { "$ref": tool.input_schema_ref },
                "outputSchema": { "$ref": tool.output_schema_ref },
                "readbackToolName": tool.readback_tool_name,
            })
        })
        .collect::<Vec<_>>();
    jsonrpc_result(
        id,
        json!({
            "server": manifest.loopback_server,
            "tools": tools,
            "tool_count": tools.len(),
        }),
    )
}

fn tools_call(
    id: Value,
    manifest: &CapabilityLayerManifest,
    params: Value,
) -> McpLoopbackJsonRpcResponse {
    let params = match serde_json::from_value::<McpLoopbackToolCallParams>(params) {
        Ok(params) => params,
        Err(error) => {
            return jsonrpc_error(
                id,
                -32602,
                "Invalid params",
                json!({ "reason": format!("decode tools/call params: {error}") }),
            );
        }
    };
    let operation = match operation_for_tool(manifest, &params.name) {
        Ok(operation) => operation,
        Err(error) => {
            return jsonrpc_error(
                id,
                -32602,
                "Invalid params",
                json!({ "error": error.to_string() }),
            );
        }
    };
    if let Err(error) = validate_call_arguments(&params.arguments) {
        return jsonrpc_error(
            id,
            -32602,
            "Invalid params",
            json!({ "error": error.to_string() }),
        );
    }
    let record = McpLoopbackCallRecord {
        jsonrpc_id: id.clone(),
        tool_name: params.name,
        operation_id: operation.operation_id.clone(),
        source_module_id: operation.source_module_id.clone(),
        source_issue: operation.source_issue,
        capability_namespace: operation.capability_namespace.clone(),
        gui_route: operation.gui_route.clone(),
        readback_tool_name: operation.readback_tool_name.clone(),
        request_id: params.arguments.request_id,
        requested_by: params.arguments.requested_by,
        payload: params.arguments.payload,
    };
    match write_mcp_loopback_ledger(
        &params.arguments.ledger_path,
        params.arguments.ledger_id,
        record,
    ) {
        Ok(readback) => call_success(id, readback),
        Err(error) => jsonrpc_error(
            id,
            -32000,
            "Tool execution failed",
            json!({ "error": error.to_string() }),
        ),
    }
}

fn call_success(id: Value, readback: McpLoopbackLedgerReadback) -> McpLoopbackJsonRpcResponse {
    jsonrpc_result(
        id,
        json!({
            "content": [{
                "type": "text",
                "text": "capability-layer loopback call recorded"
            }],
            "structuredContent": {
                "ledger_readback": readback,
                "mutated_domain_state": false,
                "source_of_truth": "Calyx Aster MCP loopback call ledger row"
            },
            "isError": false
        }),
    )
}

fn operation_for_tool<'a>(
    manifest: &'a CapabilityLayerManifest,
    tool_name: &str,
) -> Result<&'a CapabilityOperation, EngineError> {
    manifest
        .registry
        .operations
        .iter()
        .find(|operation| operation.mcp_tool_name == tool_name)
        .ok_or_else(|| {
            loopback_error(
                "tool_name",
                format!("{tool_name} is not in the shared capability registry"),
            )
        })
}

fn validate_call_arguments(args: &McpLoopbackToolCallArguments) -> Result<(), EngineError> {
    validate_single_line("ledger_id", &args.ledger_id)?;
    validate_single_line("request_id", &args.request_id)?;
    validate_single_line("requested_by", &args.requested_by)?;
    if args.ledger_path.as_os_str().is_empty() {
        return invalid_loopback("ledger_path", "ledger_path must be non-empty");
    }
    let Some(object) = args.payload.as_object() else {
        return invalid_loopback("payload", "payload must be a JSON object");
    };
    if object.is_empty() {
        return invalid_loopback("payload", "payload object must be non-empty");
    }
    Ok(())
}

fn validate_single_line(field: &str, value: &str) -> Result<(), EngineError> {
    if value.trim().is_empty() || value.contains(['\n', '\r', '\t']) {
        return invalid_loopback(field, "value must be non-empty single-line text");
    }
    Ok(())
}

fn jsonrpc_result(id: Value, result: Value) -> McpLoopbackJsonRpcResponse {
    McpLoopbackJsonRpcResponse {
        jsonrpc: "2.0".to_string(),
        id,
        result: Some(result),
        error: None,
    }
}

fn jsonrpc_error(
    id: Value,
    code: i64,
    message: impl Into<String>,
    data: Value,
) -> McpLoopbackJsonRpcResponse {
    let message = message.into();
    tracing::error!(
        target: "litd_editor::mcp_loopback",
        code,
        message = %message,
        data = %data,
        "MCP loopback JSON-RPC error"
    );
    McpLoopbackJsonRpcResponse {
        jsonrpc: "2.0".to_string(),
        id,
        result: None,
        error: Some(McpLoopbackJsonRpcError {
            code,
            message,
            data,
        }),
    }
}

pub(super) fn invalid_loopback<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EngineError> {
    Err(loopback_error(field, reason))
}

fn loopback_error(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::UiRenderInvalidConfig {
        field: format!("editor.mcp_loopback.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "mcp_loopback_tests.rs"]
mod tests;
