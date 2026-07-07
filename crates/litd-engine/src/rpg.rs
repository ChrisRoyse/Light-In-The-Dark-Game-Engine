//! RPG gameplay data contracts shared by editor authoring and runtime lowering.

#[path = "rpg/abilities.rs"]
mod abilities;
#[path = "rpg/abilities_readback.rs"]
mod abilities_readback;
#[path = "rpg/abilities_support.rs"]
mod abilities_support;
#[path = "rpg/abilities_types.rs"]
mod abilities_types;
#[path = "rpg/abilities_validate.rs"]
mod abilities_validate;
#[path = "rpg/attributes.rs"]
mod attributes;
#[path = "rpg/attributes_types.rs"]
mod attributes_types;

pub use abilities::*;
pub use abilities_types::*;
pub use attributes::*;
pub use attributes_types::*;
