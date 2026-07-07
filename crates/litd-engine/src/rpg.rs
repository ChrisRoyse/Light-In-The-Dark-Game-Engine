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
#[path = "rpg/advancement.rs"]
mod advancement;
#[path = "rpg/advancement_apply.rs"]
mod advancement_apply;
#[path = "rpg/advancement_readback.rs"]
mod advancement_readback;
#[path = "rpg/advancement_types.rs"]
mod advancement_types;
#[path = "rpg/advancement_validate.rs"]
mod advancement_validate;
#[path = "rpg/attributes.rs"]
mod attributes;
#[path = "rpg/attributes_types.rs"]
mod attributes_types;

pub use abilities::*;
pub use abilities_types::*;
pub use advancement::*;
pub use advancement_types::*;
pub use attributes::*;
pub use attributes_types::*;
