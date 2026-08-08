use litd_engine::EngineError;

use super::{
    PublishLifecycleOperationRecord, invalid_mcp_project,
    mcp_project_tools_validation::{validate_id, validate_path, validate_publish_id},
};

pub(super) fn validate_publish_operations(
    operations: &[PublishLifecycleOperationRecord],
) -> Result<(), EngineError> {
    let mut operation_ids = std::collections::BTreeSet::new();
    let mut publish_ids = std::collections::BTreeSet::new();
    for operation in operations {
        validate_id("publish_operation.operation_id", &operation.operation_id)?;
        validate_publish_id(&operation.publish_id)?;
        if !litd_hash::is_sha256_hex(&operation.parameter_fingerprint) {
            return Err(invalid_mcp_project(
                "publish_operation.parameter_fingerprint",
                "parameter fingerprint must be a 64-character lowercase SHA-256 hex",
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
        let package_field_count = usize::from(operation.package_id.is_some())
            + usize::from(operation.package_sha256.is_some())
            + usize::from(operation.package_path.is_some())
            + usize::from(operation.package_bytes.is_some());
        if package_field_count != 0 && package_field_count != 4 {
            return Err(invalid_mcp_project(
                "publish_operation.package",
                "durable package identity must be all present or all absent",
            ));
        }
        if let (Some(package_id), Some(package_sha256), Some(package_path), Some(package_bytes)) = (
            operation.package_id.as_ref(),
            operation.package_sha256.as_ref(),
            operation.package_path.as_ref(),
            operation.package_bytes,
        ) {
            validate_id("publish_operation.package_id", package_id)?;
            if !litd_hash::is_sha256_hex(package_sha256) {
                return Err(invalid_mcp_project(
                    "publish_operation.package_sha256",
                    "package SHA-256 must be lowercase hex",
                ));
            }
            validate_path(
                "publish_operation.package_path",
                std::path::Path::new(package_path),
            )?;
            if package_bytes == 0 {
                return Err(invalid_mcp_project(
                    "publish_operation.package_bytes",
                    "package bytes must be non-zero",
                ));
            }
        }
        if operation.phase != "prepared" && operation.package_id.is_none() {
            return Err(invalid_mcp_project(
                "publish_operation.package",
                "post-preparation phase must retain package identity",
            ));
        }
        if operation.status == "succeeded" {
            if operation.phase != "completed" {
                return Err(invalid_mcp_project(
                    "publish_operation.phase",
                    "succeeded operation must be in completed phase",
                ));
            }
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
            if operation.package_id.as_deref() != Some(result.package_id.as_str())
                || operation.package_sha256.as_deref() != Some(result.package_sha256.as_str())
                || operation.package_path.as_deref() != Some(result.package_path.as_str())
                || operation.package_bytes != Some(result.package_bytes)
            {
                return Err(invalid_mcp_project(
                    "publish_operation.package",
                    "succeeded operation package identity must match its result",
                ));
            }
        }
        if operation.status == "failed" && operation.error.as_deref().unwrap_or("").is_empty() {
            return Err(invalid_mcp_project(
                "publish_operation.error",
                "failed operation must retain its error",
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
