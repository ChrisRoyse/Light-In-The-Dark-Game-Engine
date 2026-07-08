use std::io::{self, BufRead, Write};

use litd_editor::mcp_loopback::{
    McpLoopbackJsonRpcError, McpLoopbackJsonRpcResponse, handle_mcp_loopback_json,
};
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(value) => handle_mcp_loopback_json(value),
            Err(error) => invalid_request(format!("parse JSON-RPC line: {error}")),
        };
        serde_json::to_writer(&mut stdout, &response)?;
        writeln!(stdout)?;
        stdout.flush()?;
    }
    Ok(())
}

fn invalid_request(reason: String) -> McpLoopbackJsonRpcResponse {
    McpLoopbackJsonRpcResponse {
        jsonrpc: "2.0".to_string(),
        id: Value::Null,
        result: None,
        error: Some(McpLoopbackJsonRpcError {
            code: -32600,
            message: "Invalid Request".to_string(),
            data: json!({ "reason": reason }),
        }),
    }
}
