use litd_engine::{EngineError, render::editor_world::EditorWorldLayerVisibility};
use serde::{Deserialize, Serialize};

use super::EditorShellRuntime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldLayerVisibility {
    pub foliage: bool,
}

impl Default for WorldLayerVisibility {
    fn default() -> Self {
        Self { foliage: true }
    }
}

impl WorldLayerVisibility {
    pub fn summary(self) -> String {
        format!("foliage={}", self.foliage)
    }

    pub fn to_engine(self) -> EditorWorldLayerVisibility {
        EditorWorldLayerVisibility {
            foliage: self.foliage,
        }
    }
}

impl EditorShellRuntime {
    pub fn world_layer_visibility(&self) -> EditorWorldLayerVisibility {
        self.world_layers.to_engine()
    }

    pub(crate) fn set_world_foliage_visible(&mut self, visible: bool) -> Result<(), EngineError> {
        if self.world_layers.foliage == visible {
            return Ok(());
        }
        self.world_layers.foliage = visible;
        self.shell_state
            .save_plan_with_world_layers(&self.plan, self.world_layers)
    }
}
