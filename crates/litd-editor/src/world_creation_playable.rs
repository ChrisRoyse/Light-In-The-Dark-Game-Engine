use litd_engine::{EngineError, math::Transform};

use crate::{
    asset_products::assign_vault_model_to_unit,
    asset_vault::AssetVaultCatalog,
    history::{EditorDocument, EditorObject},
    world_creation::{
        DEFAULT_WORLD_PLAYABLE_UNIT_FACTION, DEFAULT_WORLD_PLAYABLE_UNIT_ID, EditorPlayableBounds,
        invalid_world_creation,
    },
};

pub(super) fn add_initial_playable_unit(
    document: &mut EditorDocument,
    model_path: Option<&str>,
    playable_bounds: &EditorPlayableBounds,
) -> Result<(), EngineError> {
    let Some(model_path) = model_path else {
        return Ok(());
    };
    let model_path = model_path.trim();
    if model_path.is_empty() {
        return invalid_world_creation(
            "playable_unit.model_path",
            "initial playable Unit model path must be non-empty",
        );
    }

    let catalog = AssetVaultCatalog::load_default_cached().map_err(|error| {
        tracing::error!(
            model_path,
            error = %error,
            code = "LITD-WORLD-CREATION-PLAYABLE-ASSET-CATALOG",
            "fresh-world playable Unit requires the real asset vault"
        );
        error
    })?;
    let record = catalog
        .records()
        .iter()
        .find(|record| record.relative_path == model_path)
        .ok_or_else(|| {
            tracing::error!(
                model_path,
                code = "LITD-WORLD-CREATION-PLAYABLE-ASSET-MISSING",
                "fresh-world playable Unit model is absent from the real asset vault"
            );
            EngineError::UiRenderInvalidConfig {
                field: "editor.world_creation.playable_unit.asset".to_string(),
                reason: format!(
                    "initial playable Unit model {model_path} is absent from the real asset vault"
                ),
            }
        })?;

    document.upsert_object(
        EditorObject::new(
            DEFAULT_WORLD_PLAYABLE_UNIT_ID,
            "Unit",
            Some("world".to_string()),
            Transform::from_translation(playable_bounds.center()),
        )
        .with_property("faction", DEFAULT_WORLD_PLAYABLE_UNIT_FACTION)
        .with_property("authoring_source", "world_creation.initial_playable_unit"),
    )?;
    assign_vault_model_to_unit(document, DEFAULT_WORLD_PLAYABLE_UNIT_ID, record)?;
    Ok(())
}
