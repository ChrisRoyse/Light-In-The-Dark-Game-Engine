//! Engine-facing bridge for Calyx's own `calyx.*` MCP tools.

use std::collections::BTreeSet;

#[cfg(feature = "calyx-live-calls")]
use calyx_core::AuthN;
#[cfg(feature = "calyx-live-calls")]
use calyx_mcp::{JsonRpcId, JsonRpcRequest, McpServer, tools::register_all};
use calyx_mcp::{JsonRpcResponse, ToolDef};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(feature = "calyx-live-calls")]
use serde_json::json;

use crate::EditorMcpError;

use crate::{fingerprint::stable_fingerprint, mcp_tools::McpToolKind};

pub const EXPECTED_CALYX_MCP_TOOLS: &[&str] = &calyx_mcp::surface::BUILTIN_TOOL_NAMES;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineCalyxMcpSurfaceManifest {
    pub schema_version: u32,
    pub parent_issue: u32,
    pub root_mcp_epic: u32,
    pub source_mcp_epic: u32,
    pub engine_surface: String,
    pub source_server_name: String,
    pub transport: String,
    pub expected_tools: Vec<String>,
    pub tools: Vec<EngineCalyxMcpToolBridge>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineCalyxMcpToolBridge {
    pub tool_name: String,
    pub source_tool_name: String,
    pub engine_route: String,
    pub kind: McpToolKind,
    pub requires_authn: bool,
    pub input_schema: Value,
    pub source_description: String,
    pub source_use_when: String,
    pub preserves_jsonrpc_error_shape: bool,
    pub local_only: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineCalyxMcpSurfaceReport {
    pub schema_version: u32,
    pub parent_issue: u32,
    pub tool_count: usize,
    pub expected_tool_count: usize,
    pub mutating_tool_count: usize,
    pub readback_tool_count: usize,
    pub local_only_count: usize,
    pub jsonrpc_error_preserving_count: usize,
    pub source_tool_fingerprint: String,
    pub surface_fingerprint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineCalyxMcpCallReadback {
    pub tool_name: String,
    pub arguments: Value,
    pub engine_response: JsonRpcResponse,
    pub source_response: JsonRpcResponse,
    pub parity: bool,
    pub response_fingerprint: String,
}

pub fn default_engine_calyx_mcp_surface_manifest()
-> Result<EngineCalyxMcpSurfaceManifest, EditorMcpError> {
    let source_tools = source_tool_defs()?;
    let actual = tool_names(&source_tools);
    validate_tool_name_set(&actual)?;
    let tools = source_tools
        .into_iter()
        .map(|def| {
            let requires_authn = requires_authn(def.name.as_str())?;
            Ok(EngineCalyxMcpToolBridge {
                source_tool_name: def.name.clone(),
                engine_route: format!("mcp://litd-engine/calyx/{}", def.name),
                kind: if requires_authn {
                    McpToolKind::Mutation
                } else {
                    McpToolKind::Readback
                },
                requires_authn,
                tool_name: def.name,
                input_schema: def.input_schema,
                source_description: def.description,
                source_use_when: def.use_when,
                preserves_jsonrpc_error_shape: true,
                local_only: true,
            })
        })
        .collect::<Result<Vec<_>, EditorMcpError>>()?;
    let manifest = EngineCalyxMcpSurfaceManifest {
        schema_version: 1,
        parent_issue: 1201,
        root_mcp_epic: 1143,
        source_mcp_epic: 916,
        engine_surface: "litd-engine-calyx-mcp".to_string(),
        source_server_name: "calyx-mcp".to_string(),
        transport: "loopback_jsonrpc_mcp".to_string(),
        expected_tools: EXPECTED_CALYX_MCP_TOOLS
            .iter()
            .map(|name| (*name).to_string())
            .collect(),
        tools,
    };
    validate_engine_calyx_mcp_surface_manifest(&manifest)?;
    Ok(manifest)
}

pub fn build_engine_calyx_mcp_surface_report(
    manifest: &EngineCalyxMcpSurfaceManifest,
) -> Result<EngineCalyxMcpSurfaceReport, EditorMcpError> {
    validate_engine_calyx_mcp_surface_manifest(manifest)?;
    let source_names = manifest
        .tools
        .iter()
        .map(|tool| tool.source_tool_name.as_str())
        .collect::<Vec<_>>();
    Ok(EngineCalyxMcpSurfaceReport {
        schema_version: manifest.schema_version,
        parent_issue: manifest.parent_issue,
        tool_count: manifest.tools.len(),
        expected_tool_count: manifest.expected_tools.len(),
        mutating_tool_count: manifest
            .tools
            .iter()
            .filter(|tool| tool.requires_authn)
            .count(),
        readback_tool_count: manifest
            .tools
            .iter()
            .filter(|tool| !tool.requires_authn)
            .count(),
        local_only_count: manifest.tools.iter().filter(|tool| tool.local_only).count(),
        jsonrpc_error_preserving_count: manifest
            .tools
            .iter()
            .filter(|tool| tool.preserves_jsonrpc_error_shape)
            .count(),
        source_tool_fingerprint: stable_fingerprint(&source_names)?,
        surface_fingerprint: stable_fingerprint(manifest)?,
    })
}

pub fn validate_engine_calyx_mcp_surface_manifest(
    manifest: &EngineCalyxMcpSurfaceManifest,
) -> Result<(), EditorMcpError> {
    if manifest.schema_version != 1 {
        return invalid_calyx_surface("schema_version", "expected schema version 1");
    }
    if manifest.parent_issue != 1201
        || manifest.root_mcp_epic != 1143
        || manifest.source_mcp_epic != 916
    {
        return invalid_calyx_surface("issue_binding", "manifest must bind #1201 under #1143/#916");
    }
    if manifest.engine_surface != "litd-engine-calyx-mcp"
        || manifest.source_server_name != "calyx-mcp"
        || manifest.transport != "loopback_jsonrpc_mcp"
    {
        return invalid_calyx_surface(
            "transport",
            "surface must bridge litd-engine to the local calyx-mcp server",
        );
    }
    validate_tool_name_set(
        &manifest
            .tools
            .iter()
            .map(|tool| tool.tool_name.clone())
            .collect::<Vec<_>>(),
    )?;
    if manifest.expected_tools != expected_tool_vec() {
        return invalid_calyx_surface("expected_tools", "EXPECTED_CALYX_MCP_TOOLS drifted");
    }
    for tool in &manifest.tools {
        validate_bridge_tool(tool)?;
    }
    Ok(())
}

#[cfg(feature = "calyx-live-calls")]
pub fn call_engine_calyx_mcp_tool(
    tool_name: &str,
    arguments: Value,
) -> Result<JsonRpcResponse, EditorMcpError> {
    let server = source_server()?;
    Ok(dispatch_call(&server, 1201, tool_name, arguments))
}

#[cfg(feature = "calyx-live-calls")]
pub fn readback_engine_calyx_mcp_tool_call(
    tool_name: &str,
    arguments: Value,
) -> Result<EngineCalyxMcpCallReadback, EditorMcpError> {
    if requires_authn(tool_name)? {
        return invalid_calyx_surface(
            "replay",
            format!("{tool_name} mutates or authenticates state; use persisted readback instead"),
        );
    }
    let engine_server = source_server()?;
    let source_server = source_server()?;
    let engine_response = dispatch_call(&engine_server, 1201, tool_name, arguments.clone());
    let source_response = dispatch_call(&source_server, 1201, tool_name, arguments.clone());
    let parity = engine_response == source_response;
    let readback = EngineCalyxMcpCallReadback {
        tool_name: tool_name.to_string(),
        arguments,
        engine_response,
        source_response,
        parity,
        response_fingerprint: String::new(),
    };
    let response_fingerprint = stable_fingerprint(&readback)?;
    let readback = EngineCalyxMcpCallReadback {
        response_fingerprint,
        ..readback
    };
    if !readback.parity {
        return invalid_calyx_surface(
            "parity",
            format!("{tool_name} engine response differed from direct calyx-mcp response"),
        );
    }
    Ok(readback)
}

fn source_tool_defs() -> Result<Vec<ToolDef>, EditorMcpError> {
    Ok(calyx_mcp::surface::builtin_tool_defs())
}

#[cfg(feature = "calyx-live-calls")]
fn source_server() -> Result<McpServer, EditorMcpError> {
    let mut server = McpServer::new();
    register_all(&mut server).map_err(|error| {
        tracing::error!(
            target: "litd_editor::mcp_tools::calyx_surface",
            calyx_code = error.code,
            remediation = error.remediation,
            message = error.message,
            "register calyx-mcp tools"
        );
        EditorMcpError::InvalidConfig {
            field: "editor.mcp_tools.calyx_surface.register_all".to_string(),
            reason: format!("{}: {}", error.code, error.message),
        }
    })?;
    Ok(server)
}

#[cfg(feature = "calyx-live-calls")]
fn dispatch_call(
    server: &McpServer,
    id: i64,
    tool_name: &str,
    arguments: Value,
) -> JsonRpcResponse {
    server.dispatch_with_authn(
        request(
            id,
            "tools/call",
            Some(json!({
                "name": tool_name,
                "arguments": arguments,
            })),
        ),
        Some(&authn()),
    )
}

#[cfg(feature = "calyx-live-calls")]
fn request(id: i64, method: &str, params: Option<Value>) -> JsonRpcRequest {
    JsonRpcRequest {
        jsonrpc: "2.0".to_string(),
        method: method.to_string(),
        params,
        id: Some(JsonRpcId::Number(id)),
    }
}

#[cfg(feature = "calyx-live-calls")]
fn authn() -> AuthN {
    AuthN::InProcess {
        host_app_id: "litd-engine-calyx-mcp".to_string(),
    }
}

fn tool_names(source_tools: &[ToolDef]) -> Vec<String> {
    source_tools
        .iter()
        .map(|tool| tool.name.clone())
        .collect::<Vec<_>>()
}

fn validate_tool_name_set(actual: &[String]) -> Result<(), EditorMcpError> {
    let expected = expected_tool_vec();
    let actual_set = actual.iter().cloned().collect::<BTreeSet<_>>();
    let expected_set = expected.iter().cloned().collect::<BTreeSet<_>>();
    if actual.len() != actual_set.len() {
        return invalid_calyx_surface("tool.name", "duplicate calyx tool name");
    }
    if actual_set != expected_set {
        let missing = expected_set
            .difference(&actual_set)
            .cloned()
            .collect::<Vec<_>>();
        let extra = actual_set
            .difference(&expected_set)
            .cloned()
            .collect::<Vec<_>>();
        return invalid_calyx_surface(
            "expected_tools",
            format!(
                "missing=[{}] extra=[{}]",
                missing.join(","),
                extra.join(",")
            ),
        );
    }
    Ok(())
}

fn validate_bridge_tool(tool: &EngineCalyxMcpToolBridge) -> Result<(), EditorMcpError> {
    if tool.tool_name != tool.source_tool_name
        || !tool.tool_name.starts_with("calyx.")
        || !tool
            .engine_route
            .starts_with("mcp://litd-engine/calyx/calyx.")
    {
        return invalid_calyx_surface(
            "tool.route",
            "bridge tool names must preserve the calyx.* source route",
        );
    }
    if tool.input_schema.as_object().is_none()
        || tool.source_description.trim().is_empty()
        || tool.source_use_when.trim().is_empty()
    {
        return invalid_calyx_surface(
            "tool.descriptor",
            format!("{} descriptor is incomplete", tool.tool_name),
        );
    }
    if !tool.local_only || !tool.preserves_jsonrpc_error_shape {
        return invalid_calyx_surface(
            "tool.safety",
            "calyx bridge tools must be local-only and JSON-RPC error preserving",
        );
    }
    if requires_authn(&tool.tool_name)? != tool.requires_authn {
        return invalid_calyx_surface(
            "tool.authn",
            format!("{} requires_authn metadata is stale", tool.tool_name),
        );
    }
    Ok(())
}

fn expected_tool_vec() -> Vec<String> {
    EXPECTED_CALYX_MCP_TOOLS
        .iter()
        .map(|name| (*name).to_string())
        .collect()
}

fn requires_authn(tool_name: &str) -> Result<bool, EditorMcpError> {
    calyx_mcp::surface::requires_authn(tool_name).ok_or_else(|| {
        tracing::error!(
            target: "litd_editor::mcp_tools::calyx_surface",
            tool_name,
            "unknown calyx MCP tool authn metadata"
        );
        EditorMcpError::InvalidConfig {
            field: "editor.mcp_tools.calyx_surface.tool.authn".to_string(),
            reason: format!("{tool_name} is not present in calyx-mcp surface authn metadata"),
        }
    })
}

fn invalid_calyx_surface<T>(
    field: impl Into<String>,
    reason: impl Into<String>,
) -> Result<T, EditorMcpError> {
    let field = format!("editor.mcp_tools.calyx_surface.{}", field.into());
    let reason = reason.into();
    tracing::error!(
        target: "litd_editor::mcp_tools::calyx_surface",
        field = %field,
        reason = %reason,
        "invalid calyx MCP surface"
    );
    Err(EditorMcpError::InvalidConfig { field, reason })
}

#[cfg(test)]
#[path = "mcp_tools_calyx_surface_tests.rs"]
mod tests;
