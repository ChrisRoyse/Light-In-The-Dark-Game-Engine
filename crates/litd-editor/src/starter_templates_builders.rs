#[path = "starter_templates_builder_arena.rs"]
mod arena;
#[path = "starter_templates_builder_common.rs"]
mod common;
#[path = "starter_templates_builder_melee.rs"]
mod melee;
#[path = "starter_templates_builder_tower.rs"]
mod tower;

use litd_engine::EngineError;

use crate::starter_templates::StarterTemplateDefinition;

pub(super) fn rpg_arena_template() -> Result<StarterTemplateDefinition, EngineError> {
    arena::rpg_arena_template()
}

pub(super) fn melee_skirmish_template() -> Result<StarterTemplateDefinition, EngineError> {
    melee::melee_skirmish_template()
}

pub(super) fn tower_defense_template() -> Result<StarterTemplateDefinition, EngineError> {
    tower::tower_defense_template()
}
