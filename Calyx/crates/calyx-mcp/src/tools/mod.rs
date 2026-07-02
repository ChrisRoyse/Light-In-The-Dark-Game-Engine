//! Registered MCP tool groups.

use calyx_core::CalyxError;

use crate::server::McpServer;

pub mod history;
pub mod ingest;
pub mod intelligence;
pub mod provenance;
pub mod reactive;
pub mod search;
#[cfg(test)]
pub(crate) mod test_support;
pub mod transaction;
pub mod vault;

/// Registers every built-in Calyx MCP tool.
pub fn register_all(server: &mut McpServer) -> Result<(), CalyxError> {
    vault::register(server)
        .and_then(|_| ingest::register(server))
        .and_then(|_| search::register(server))
        .and_then(|_| intelligence::register(server))
        .and_then(|_| provenance::register(server))
        .and_then(|_| history::register(server))
        .and_then(|_| reactive::register(server))
        .and_then(|_| transaction::register(server))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::jsonrpc::{JsonRpcId, JsonRpcRequest};
    use crate::protocol::ToolDef;
    use crate::surface;

    #[test]
    fn runtime_registry_matches_lightweight_surface() {
        let mut server = McpServer::new();
        register_all(&mut server).unwrap();
        let response = server.dispatch(JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            method: "tools/list".to_string(),
            params: None,
            id: Some(JsonRpcId::Number(1)),
        });
        assert!(response.error.is_none());
        let tools: Vec<ToolDef> =
            serde_json::from_value(response.result.unwrap()["tools"].clone()).unwrap();
        assert_eq!(tools, surface::builtin_tool_defs());
        assert_eq!(
            tools
                .iter()
                .filter(|tool| surface::requires_authn(&tool.name) == Some(true))
                .count(),
            surface::MUTATING_TOOL_NAMES.len()
        );
        assert_eq!(server.tool_count(), surface::BUILTIN_TOOL_NAMES.len());
        assert_eq!(
            json!(surface::BUILTIN_TOOL_NAMES.as_slice()),
            json!(tool_names(&tools))
        );
    }

    fn tool_names(tools: &[ToolDef]) -> Vec<&str> {
        tools.iter().map(|tool| tool.name.as_str()).collect()
    }
}
