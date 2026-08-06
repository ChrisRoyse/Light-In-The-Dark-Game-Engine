use litd_engine::EngineError;

use super::{EditorDocument, invalid_play};
use crate::asset_products::MODEL_PRODUCT_ID_PROPERTY;

/// Validate authored content before package or publish actions are offered.
pub fn validate_document_playability(document: &EditorDocument) -> Result<(), EngineError> {
    document.validate()?;
    let units = document
        .objects
        .values()
        .filter(|object| object.kind == "Unit");
    let mut unit_count = 0;
    for object in units {
        unit_count += 1;
        let product_id = object
            .properties
            .get(MODEL_PRODUCT_ID_PROPERTY)
            .ok_or_else(|| EngineError::UiRenderInvalidConfig {
                field: "editor.play.unit.model_product_id".to_string(),
                reason: format!("unit {} has no assigned model product", object.id),
            })?;
        if !document.asset_products.contains_key(product_id) {
            return Err(EngineError::UiRenderInvalidConfig {
                field: "editor.play.unit.model_product".to_string(),
                reason: format!(
                    "unit {} references missing model product {product_id}",
                    object.id
                ),
            });
        }
    }
    if unit_count == 0 {
        return invalid_play(
            "document.units",
            "package and publish require at least one authored Unit object",
        );
    }
    Ok(())
}
