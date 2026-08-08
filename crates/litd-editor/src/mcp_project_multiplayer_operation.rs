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
                tracing::info!(
                    target: "litd_editor::mcp_project_tools::multiplayer",
                    operation_id = %args.request_id,
                    action = ?args.action,
                    parameter_fingerprint = %parameter_fingerprint,
                    status = "succeeded",
                    code = "LITD-MULTIPLAYER-OPERATION-REPLAY",
                    "replayed completed multiplayer operation from durable state"
                );
                return Ok(result);
            }
            "failed" => {
                let operation = state
                    .operations
                    .iter_mut()
                    .find(|operation| operation.operation_id == args.request_id)
                    .ok_or_else(|| {
                        multiplayer_error("operation", "failed operation disappeared")
                    })?;
                operation.status = "pending".to_string();
                operation.error = None;
                state.operation_count = state.operations.len();
                write_multiplayer_session_state(&args.multiplayer_state_path, state)?;
                tracing::info!(
                    target: "litd_editor::mcp_project_tools::multiplayer",
                    operation_id = %args.request_id,
                    action = ?args.action,
                    parameter_fingerprint = %parameter_fingerprint,
                    status = "pending",
                    code = "LITD-MULTIPLAYER-OPERATION-RETRY",
                    "retrying failed multiplayer operation with the same idempotency key"
                );
                true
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
        false
    };
    if !pending_replay {
        state.operations.push(MultiplayerOperationRecord {
            operation_id: args.request_id.clone(),
            action: args.action,
            parameter_fingerprint: parameter_fingerprint.clone(),
            status: "pending".to_string(),
            result: None,
            error: None,
        });
        tracing::info!(
            target: "litd_editor::mcp_project_tools::multiplayer",
            operation_id = %args.request_id,
            action = ?args.action,
            parameter_fingerprint = %parameter_fingerprint,
            status = "pending",
            code = "LITD-MULTIPLAYER-OPERATION-PREPARED",
            "durable multiplayer operation prepared before external effects"
        );
    }
    state.operation_count = state.operations.len();
    write_multiplayer_session_state(&args.multiplayer_state_path, state)?;
    match execute(state) {
        Ok(result) => {
            let operation = find_operation_mut(state, &args.request_id)?;
            operation.status = "succeeded".to_string();
            operation.result = Some(result.clone());
            tracing::info!(
                target: "litd_editor::mcp_project_tools::multiplayer",
                operation_id = %args.request_id,
                action = ?args.action,
                parameter_fingerprint = %parameter_fingerprint,
                status = "succeeded",
                code = "LITD-MULTIPLAYER-OPERATION-COMPLETED",
                "multiplayer operation completed with durable result"
            );
            Ok(result)
        }
        Err(error) => {
            let operation = find_operation_mut(state, &args.request_id)?;
            operation.status = "failed".to_string();
            operation.error = Some(error.to_string());
            state.operation_count = state.operations.len();
            write_multiplayer_session_state(&args.multiplayer_state_path, state)?;
            tracing::error!(
                target: "litd_editor::mcp_project_tools::multiplayer",
                operation_id = %args.request_id,
                action = ?args.action,
                parameter_fingerprint = %parameter_fingerprint,
                status = "failed",
                error = %error,
                code = "LITD-MULTIPLAYER-OPERATION-FAILED",
                "multiplayer operation failed and was retained for recovery"
            );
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
