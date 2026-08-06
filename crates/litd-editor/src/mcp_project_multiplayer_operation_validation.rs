use std::collections::BTreeSet;

use litd_engine::EngineError;

use super::super::mcp_project_tools_validation::validate_single_line;
use super::mcp_project_multiplayer_types::MultiplayerOperationRecord;
use super::mcp_project_multiplayer_validation::multiplayer_error;

pub(super) fn validate_operations(
    operations: &[MultiplayerOperationRecord],
) -> Result<(), EngineError> {
    let mut operation_ids = BTreeSet::new();
    for operation in operations {
        validate_single_line("operation.operation_id", &operation.operation_id)?;
        validate_single_line(
            "operation.parameter_fingerprint",
            &operation.parameter_fingerprint,
        )?;
        if !matches!(
            operation.status.as_str(),
            "pending" | "succeeded" | "failed"
        ) {
            return Err(multiplayer_error(
                "operation.status",
                "status must be pending, succeeded, or failed",
            ));
        }
        if operation.status == "succeeded" && operation.result.is_none() {
            return Err(multiplayer_error(
                "operation.result",
                "succeeded operation must retain its result",
            ));
        }
        if operation.status == "failed" && operation.error.as_deref().unwrap_or("").is_empty() {
            return Err(multiplayer_error(
                "operation.error",
                "failed operation must retain its structured error",
            ));
        }
        if !operation_ids.insert(operation.operation_id.as_str()) {
            return Err(multiplayer_error("operations", "duplicate operation_id"));
        }
    }
    Ok(())
}
