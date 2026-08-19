use litd_engine::EngineError;

use super::{EcosystemPublishCatalog, invalid_mcp_project};

pub(super) fn validate_publish_catalog(
    catalog: &EcosystemPublishCatalog,
) -> Result<(), EngineError> {
    if catalog.schema != super::ECOSYSTEM_PUBLISH_CATALOG_SCHEMA
        || catalog.issue != 1156
        || catalog.catalog_id.trim().is_empty()
        || catalog.source_of_truth != "Calyx Aster ecosystem publish catalog"
        || catalog.entry_count != catalog.entries.len()
    {
        return Err(invalid_mcp_project(
            "store.publish_catalog",
            "schema, issue, identity, and count are invalid",
        ));
    }
    let mut publish_ids = std::collections::BTreeSet::new();
    let mut content_addresses = std::collections::BTreeSet::new();
    let mut package_paths = std::collections::BTreeSet::new();
    for entry in &catalog.entries {
        super::mcp_project_tools_validation::validate_published_record(entry)?;
        if !publish_ids.insert(entry.publish_id.as_str()) {
            return Err(invalid_mcp_project(
                "store.publish_catalog.entries",
                "duplicate publish_id",
            ));
        }
        if !content_addresses.insert(entry.content_address.as_str()) {
            return Err(invalid_mcp_project(
                "store.publish_catalog.entries",
                "duplicate content_address",
            ));
        }
        if !package_paths.insert(entry.package_path.as_str()) {
            return Err(invalid_mcp_project(
                "store.publish_catalog.entries",
                "duplicate immutable package_path",
            ));
        }
    }
    Ok(())
}
