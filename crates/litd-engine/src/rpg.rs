//! RPG gameplay data contracts shared by editor authoring and runtime lowering.

#[path = "rpg/attributes.rs"]
mod attributes;
#[path = "rpg/attributes_types.rs"]
mod attributes_types;

pub use attributes::*;
pub use attributes_types::*;
