use litd_engine::EngineError;
use litd_hash::sha256_hex;
use serde_json::Value;

use super::mcp_project_multiplayer_store::write_multiplayer_session_state;
use super::mcp_project_multiplayer_types::{
    MultiplayerOperationRecord, MultiplayerSessionArgs, MultiplayerSessionState,
};
use super::mcp_project_multiplayer_validation::multiplayer_error;

pub(super) fn run_operation(
    args: &MultiplayerSessionArgs,
    state: &mut MultiplayerSessionState,
    execute: impl FnOnce(&mut MultiplayerSessionState) -> Result<Value, EngineError>,
) -> Result<Value, EngineError> {
    let parameter_fingerprint = operation_parameter_fingerprint(args)?;
    let pending_replay = if let Some(previous) = state
        .operations
        .iter()
        .find(|operation| operation.operation_id == args.request_id)
    {
        if previous.action != args.action || previous.parameter_fingerprint != parameter_fingerprint
        {
            return Err(multiplayer_error(
                "operation_id",
                "request retry parameters do not match the persisted operation",
            ));
        }
        match previous.status.as_str() {
            "succeeded" => {
                let mut result = previous.result.clone().ok_or_else(|| {
                    multiplayer_error("operation.result", "succeeded operation has no result")
                })?;
                if let Value::Object(object) = &mut result {
                    object.insert("idempotent_replay".to_string(), Value::Bool(true));
                }
                return Ok(result);
            }
            "failed" => {
                return Err(multiplayer_error(
                    "operation.failed",
                    previous
                        .error
                        .as_deref()
                        .unwrap_or("persisted operation failed"),
                ));
            }
            "pending" => true,
            _ => {
                return Err(multiplayer_error(
                    "operation.status",
                    "unknown operation status",
                ));
            }
        }
    } else {
        Ok(false)
    }?;
    if !pending_replay {
        state.operations.push(MultiplayerOperationRecord {
            operation_id: args.request_id.clone(),
            action: args.action,
            parameter_fingerprint,
            status: "pending".to_string(),
            result: None,
            error: None,
        });
    }
    state.operation_count = state.operations.len();
    write_multiplayer_session_state(&args.multiplayer_state_path, state)?;
    match execute(state) {
        Ok(result) => {
            let operation = find_operation_mut(state, &args.request_id)?;
            operation.status = "succeeded".to_string();
            operation.result = Some(result.clone());
            Ok(result)
        }
        Err(error) => {
            let operation = find_operation_mut(state, &args.request_id)?;
            operation.status = "failed".to_string();
            operation.error = Some(error.to_string());
            state.operation_count = state.operations.len();
            write_multiplayer_session_state(&args.multiplayer_state_path, state)?;
            Err(error)
        }
    }
}

fn find_operation_mut<'a>(
    state: &'a mut MultiplayerSessionState,
    operation_id: &str,
) -> Result<&'a mut MultiplayerOperationRecord, EngineError> {
    state
        .operations
        .iter_mut()
        .find(|operation| operation.operation_id == operation_id)
        .ok_or_else(|| multiplayer_error("operation", "pending operation disappeared"))
}

fn operation_parameter_fingerprint(args: &MultiplayerSessionArgs) -> Result<String, EngineError> {
    let bytes = serde_json::to_vec(args).map_err(|error| {
        multiplayer_error(
            "operation.parameters",
            format!("serialize operation parameters: {error}"),
        )
    })?;
    Ok(sha256_hex(&bytes))
}
