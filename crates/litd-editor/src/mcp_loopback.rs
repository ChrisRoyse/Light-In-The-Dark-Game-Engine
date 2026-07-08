//! Local JSON-RPC/MCP loopback over the real editor tool registry.

use litd_engine::EngineError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::mcp_tool_registry::{
    McpToolRegistry, default_mcp_tool_registry, dispatch_mcp_tool_call,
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
    #[serde(default = "default_tool_arguments")]
    pub arguments: Value,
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
    let registry = match default_mcp_tool_registry() {
        Ok(registry) => registry,
        Err(error) => {
            return jsonrpc_error(
                id,
                -32000,
                "MCP registry unavailable",
                json!({ "error": error.to_string() }),
            );
        }
    };
    match request.method.as_str() {
        TOOLS_LIST_METHOD => tools_list(id, &registry),
        TOOLS_CALL_METHOD => tools_call(id, &registry, request.params),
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

fn tools_list(id: Value, registry: &McpToolRegistry) -> McpLoopbackJsonRpcResponse {
    let tools = registry
        .entries
        .iter()
        .map(|entry| {
            let tool = &entry.tool;
            json!({
                "name": tool.tool_name,
                "description": tool.title,
                "inputSchema": { "$ref": tool.input_schema_ref },
                "outputSchema": { "$ref": tool.output_schema_ref },
                "operationId": tool.operation_id,
                "domainId": entry.domain_id,
                "readbackToolName": tool.fsv_readback_tool_name,
                "mutatesState": tool.mutates_state,
                "recordsLedger": tool.records_ledger,
            })
        })
        .collect::<Vec<_>>();
    jsonrpc_result(
        id,
        json!({
            "server": {
                "server_name": "litd-engine-editor-mcp",
                "bind_host": "127.0.0.1",
                "stdio_binary": "litd-editor-mcp-stdio",
                "protocol": "jsonrpc-2.0/mcp",
                "transport": registry.manifest.transport,
                "auth_scope": "local_loopback_only",
                "domain_count": registry.manifest.domains.len(),
                "domain_tool_counts": registry.domain_counts()
            },
            "tools": tools,
            "tool_count": tools.len(),
        }),
    )
}

fn tools_call(id: Value, registry: &McpToolRegistry, params: Value) -> McpLoopbackJsonRpcResponse {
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
    if let Err(error) = registry.entry(&params.name) {
        return jsonrpc_error(
            id,
            -32602,
            "Invalid params",
            json!({ "error": error.to_string(), "tool_name": params.name }),
        );
    }
    match dispatch_mcp_tool_call(registry, &params.name, params.arguments) {
        Ok(output) => call_success(id, &params.name, output),
        Err(error) => jsonrpc_error(
            id,
            -32000,
            "Tool execution failed",
            json!({ "tool_name": params.name, "error": error.to_string() }),
        ),
    }
}

fn call_success(id: Value, tool_name: &str, output: Value) -> McpLoopbackJsonRpcResponse {
    jsonrpc_result(
        id,
        json!({
            "content": [{
                "type": "text",
                "text": format!("executed {tool_name}")
            }],
            "structuredContent": output,
            "isError": false
        }),
    )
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

fn default_tool_arguments() -> Value {
    json!({})
}

#[cfg(test)]
#[path = "mcp_loopback_tests.rs"]
mod tests;
