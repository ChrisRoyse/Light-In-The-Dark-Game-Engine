use super::{EditorPlayableBounds, EditorWorldProperties, invalid_world_creation};
use litd_engine::{EngineError, math::Vec3};

impl EditorPlayableBounds {
    pub fn validate(&self, width_tiles: u32, height_tiles: u32) -> Result<(), EngineError> {
        if self.min_tile_x < 0 || self.min_tile_z < 0 {
            return invalid_world_creation(
                "properties.playable_bounds.min",
                "playable bounds minimum must be non-negative",
            );
        }
        if self.max_tile_x_exclusive <= self.min_tile_x
            || self.max_tile_z_exclusive <= self.min_tile_z
        {
            return invalid_world_creation(
                "properties.playable_bounds.extent",
                "playable bounds must have positive width and height",
            );
        }
        if self.max_tile_x_exclusive > width_tiles as i32
            || self.max_tile_z_exclusive > height_tiles as i32
        {
            return invalid_world_creation(
                "properties.playable_bounds.world",
                "playable bounds must stay inside world dimensions",
            );
        }
        Ok(())
    }

    pub(super) fn center(&self) -> Vec3 {
        Vec3::new(
            (self.min_tile_x + self.max_tile_x_exclusive) as f32 * 0.5,
            0.0,
            (self.min_tile_z + self.max_tile_z_exclusive) as f32 * 0.5,
        )
    }

    pub(super) fn half_extents(&self) -> Vec3 {
        Vec3::new(
            (self.max_tile_x_exclusive - self.min_tile_x) as f32 * 0.5,
            16.0,
            (self.max_tile_z_exclusive - self.min_tile_z) as f32 * 0.5,
        )
    }
}

impl EditorWorldProperties {
    pub fn validate(&self) -> Result<(), EngineError> {
        if self.display_name.trim().is_empty()
            || self.tileset_id.trim().is_empty()
            || self.initial_tile_id.trim().is_empty()
            || self.initial_cliff_type.trim().is_empty()
            || self.loading_screen_asset_ref.trim().is_empty()
            || self.preview_asset_ref.trim().is_empty()
        {
            return invalid_world_creation(
                "properties.required",
                "display name, tileset, tile, cliff type, loading screen, and preview are required",
            );
        }
        if let Some(model_path) = &self.initial_playable_unit_model_path
            && (model_path.trim().is_empty() || model_path.contains(['\r', '\n', '\t']))
        {
            return invalid_world_creation(
                "properties.initial_playable_unit_model_path",
                "initial playable Unit model path must be non-empty single-line text when provided",
            );
        }
        super::validate_dimension("width_tiles", self.width_tiles)?;
        super::validate_dimension("height_tiles", self.height_tiles)?;
        super::validate_world_level("initial_cliff_level", self.initial_cliff_level)?;
        super::validate_world_level("water_level", self.water_level)?;
        self.playable_bounds
            .validate(self.width_tiles, self.height_tiles)?;
        if let Some(options) = &self.scenario_options {
            options.validate()?;
        }
        Ok(())
    }
}
