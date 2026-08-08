use litd_engine::EngineError;

use super::{
    PublishLifecycleOperationRecord, invalid_mcp_project,
    mcp_project_tools_validation::{validate_id, validate_path},
};

pub(super) fn validate_publish_operations(
    operations: &[PublishLifecycleOperationRecord],
) -> Result<(), EngineError> {
    let mut operation_ids = std::collections::BTreeSet::new();
    let mut publish_ids = std::collections::BTreeSet::new();
    for operation in operations {
        validate_id("publish_operation.operation_id", &operation.operation_id)?;
        validate_id("publish_operation.publish_id", &operation.publish_id)?;
        if !litd_hash::is_sha256_hex(&operation.parameter_fingerprint) {
            return Err(invalid_mcp_project(
                "publish_operation.parameter_fingerprint",
                "parameter fingerprint must be a 64-character lowercase SHA-256 hex",
            ));
        }
        if !matches!(
            operation.phase.as_str(),
            "prepared"
                | "package_materialized"
                | "state_committed"
                | "catalog_committed"
                | "completed"
        ) {
            return Err(invalid_mcp_project(
                "publish_operation.phase",
                "phase must be prepared, package_materialized, state_committed, catalog_committed, or completed",
            ));
        }
        if !matches!(
            operation.status.as_str(),
            "pending" | "succeeded" | "failed"
        ) {
            return Err(invalid_mcp_project(
                "publish_operation.status",
                "status must be pending, succeeded, or failed",
            ));
        }
        if operation.status == "succeeded" {
            let result = operation.result.as_ref().ok_or_else(|| {
                invalid_mcp_project(
                    "publish_operation.result",
                    "succeeded operation must retain its result",
                )
            })?;
            if result.publish_id != operation.publish_id {
                return Err(invalid_mcp_project(
                    "publish_operation.result",
                    "operation result publish_id does not match operation",
                ));
            }
        }
        if operation.status == "failed" && operation.error.as_deref().unwrap_or("").is_empty() {
            return Err(invalid_mcp_project(
                "publish_operation.error",
                "failed operation must retain its error",
            ));
        }
        let package_fields = [
            operation.package_id.is_some(),
            operation.package_sha256.is_some(),
            operation.package_path.is_some(),
            operation.package_bytes.is_some(),
        ];
        if package_fields.iter().any(|present| *present)
            && package_fields.iter().any(|present| !*present)
        {
            return Err(invalid_mcp_project(
                "publish_operation.package",
                "package identity fields must be persisted together",
            ));
        }
        if let (Some(package_id), Some(package_sha256), Some(package_path), Some(package_bytes)) = (
            operation.package_id.as_deref(),
            operation.package_sha256.as_deref(),
            operation.package_path.as_deref(),
            operation.package_bytes,
        ) {
            validate_id("publish_operation.package_id", package_id)?;
            if !litd_hash::is_sha256_hex(package_sha256) {
                return Err(invalid_mcp_project(
                    "publish_operation.package_sha256",
                    "package SHA-256 must be a 64-character lowercase SHA-256 hex",
                ));
            }
            if package_bytes == 0 {
                return Err(invalid_mcp_project(
                    "publish_operation.package_bytes",
                    "package bytes must be positive",
                ));
            }
            validate_path(
                "publish_operation.package_path",
                std::path::Path::new(package_path),
            )?;
        }
        if operation.phase != "prepared" && operation.package_id.is_none() {
            return Err(invalid_mcp_project(
                "publish_operation.phase",
                "a post-preparation phase requires persisted package identity",
            ));
        }
        if !operation_ids.insert(operation.operation_id.as_str()) {
            return Err(invalid_mcp_project(
                "publish_operations",
                "duplicate operation_id",
            ));
        }
        if !publish_ids.insert(operation.publish_id.as_str()) {
            return Err(invalid_mcp_project(
                "publish_operations",
                "duplicate publish_id",
            ));
        }
    }
    Ok(())
}
