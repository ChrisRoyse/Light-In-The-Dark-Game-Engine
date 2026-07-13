//! #821 - item runtime: inventory slots, charges, pickup/drop, item-granted
//! abilities, and stat bonuses applied to the holder.
//!
//! Authored keys consumed:
//! - identity: `object.display_name`, `object.rawcode`, `object.base_id`
//! - `item.kind`            = consumable | permanent | charged
//! - `item.charges` (>=0)   - starting charges (charged/consumable)
//! - `item.max_charges` (>=0, default = starting charges)
//! - `item.consumed_on_empty` = true|false (default: true for charged/consumable)
//! - `item.ability`         - ability id granted while the item is held
//! - `item.bonus.armor|damage|hit_points` (any i64) - flat holder bonuses
//!
//! Default inventory capacity is the WC3 six-slot backpack.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::EngineError;

use super::{AuthoredProps, object_runtime_error};

pub const DEFAULT_INVENTORY_SLOTS: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Consumable,
    Permanent,
    Charged,
}

impl ItemKind {
    fn parse(raw: &str, object_id: &str) -> Result<Self, EngineError> {
        match raw {
            "consumable" => Ok(Self::Consumable),
            "permanent" => Ok(Self::Permanent),
            "charged" => Ok(Self::Charged),
            other => Err(object_runtime_error(
                "item.item.kind",
                format!(
                    "object {object_id}: `{other}` is not a valid item kind [consumable,permanent,charged]"
                ),
            )),
        }
    }

    fn uses_charges(self) -> bool {
        matches!(self, Self::Consumable | Self::Charged)
    }
}

/// An item lowered from authored editor data. `charges` is the live count; the
/// remaining fields are the frozen authored template.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemData {
    pub object_id: String,
    pub display_name: String,
    pub rawcode: String,
    pub base_id: Option<String>,
    pub kind: ItemKind,
    pub charges: i64,
    pub max_charges: i64,
    pub consumed_on_empty: bool,
    pub granted_ability: Option<String>,
    pub bonus_armor: i64,
    pub bonus_damage: i64,
    pub bonus_hit_points: i64,
}

impl ItemData {
    pub fn lower(object_id: &str, props: &BTreeMap<String, String>) -> Result<Self, EngineError> {
        let reader = AuthoredProps::new("item", object_id, props);
        let kind = ItemKind::parse(reader.req_str("item.kind")?, object_id)?;
        let charges = reader.nonneg_i64_or("item.charges", 0)?;
        let max_charges = reader.nonneg_i64_or("item.max_charges", charges)?;
        if charges > max_charges {
            return Err(object_runtime_error(
                "item.item.charges",
                format!("object {object_id}: charges {charges} exceeds max_charges {max_charges}"),
            ));
        }
        let default_consume = kind.uses_charges();
        Ok(Self {
            object_id: object_id.to_string(),
            display_name: reader
                .opt_str("object.display_name")
                .unwrap_or(object_id)
                .to_string(),
            rawcode: reader.req_str("object.rawcode")?.to_string(),
            base_id: reader.opt_str("object.base_id").map(str::to_string),
            kind,
            charges,
            max_charges,
            consumed_on_empty: parse_bool(&reader, "item.consumed_on_empty", default_consume)?,
            granted_ability: reader.opt_str("item.ability").map(str::to_string),
            bonus_armor: reader.i64_or("item.bonus.armor", 0)?,
            bonus_damage: reader.i64_or("item.bonus.damage", 0)?,
            bonus_hit_points: reader.i64_or("item.bonus.hit_points", 0)?,
        })
    }
}

fn parse_bool(reader: &AuthoredProps<'_>, key: &str, default: bool) -> Result<bool, EngineError> {
    match reader.opt_str(key) {
        None => Ok(default),
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(other) => Err(object_runtime_error(
            format!("item.{key}"),
            format!("`{other}` is not a bool [true,false]"),
        )),
    }
}

/// A holder's inventory: a bounded set of item slots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inventory {
    capacity: usize,
    items: Vec<ItemData>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveBonuses {
    pub bonus_armor: i64,
    pub bonus_damage: i64,
    pub bonus_hit_points: i64,
    pub granted_abilities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemSlotReadback {
    pub object_id: String,
    pub kind: ItemKind,
    pub charges: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryReadback {
    pub schema: String,
    pub capacity: usize,
    pub occupied: usize,
    pub items: Vec<ItemSlotReadback>,
    pub effective: EffectiveBonuses,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UseItemReadback {
    pub schema: String,
    pub object_id: String,
    pub charges_before: i64,
    pub charges_after: i64,
    pub consumed: bool,
}

impl Inventory {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            items: Vec::new(),
        }
    }

    pub fn with_default_slots() -> Self {
        Self::new(DEFAULT_INVENTORY_SLOTS)
    }

    pub fn occupied(&self) -> usize {
        self.items.len()
    }

    fn index_of(&self, object_id: &str) -> Option<usize> {
        self.items
            .iter()
            .position(|item| item.object_id == object_id)
    }

    /// Pick up an item into a free slot. Fails loud if the backpack is full.
    pub fn pickup(&mut self, item: ItemData) -> Result<(), EngineError> {
        if self.items.len() >= self.capacity {
            return Err(object_runtime_error(
                "item.inventory.capacity",
                format!(
                    "cannot pick up `{}`: inventory is full ({}/{} slots)",
                    item.object_id,
                    self.items.len(),
                    self.capacity
                ),
            ));
        }
        self.items.push(item);
        Ok(())
    }

    /// Drop an item, returning it. Fails loud if it is not held.
    pub fn drop_item(&mut self, object_id: &str) -> Result<ItemData, EngineError> {
        let index = self.index_of(object_id).ok_or_else(|| {
            object_runtime_error(
                "item.inventory.drop",
                format!("cannot drop `{object_id}`: not in inventory"),
            )
        })?;
        Ok(self.items.remove(index))
    }

    /// Use one charge of a held charged/consumable item. When the last charge is
    /// spent and the item is consumed-on-empty, it is removed from the backpack.
    pub fn use_item(&mut self, object_id: &str) -> Result<UseItemReadback, EngineError> {
        let index = self.index_of(object_id).ok_or_else(|| {
            object_runtime_error(
                "item.inventory.use",
                format!("cannot use `{object_id}`: not in inventory"),
            )
        })?;
        let item = &self.items[index];
        if !item.kind.uses_charges() {
            return Err(object_runtime_error(
                "item.inventory.use",
                format!("`{object_id}` is a {:?} item and has no charges", item.kind),
            ));
        }
        if item.charges <= 0 {
            return Err(object_runtime_error(
                "item.inventory.use",
                format!("`{object_id}` has no charges remaining"),
            ));
        }
        let charges_before = item.charges;
        self.items[index].charges -= 1;
        let charges_after = self.items[index].charges;
        let consumed = charges_after == 0 && self.items[index].consumed_on_empty;
        if consumed {
            self.items.remove(index);
        }
        Ok(UseItemReadback {
            schema: super::OBJECT_RUNTIME_SCHEMA.to_string(),
            object_id: object_id.to_string(),
            charges_before,
            charges_after,
            consumed,
        })
    }

    /// Aggregate flat bonuses and item-granted abilities across held items.
    pub fn effective_bonuses(&self) -> EffectiveBonuses {
        let mut bonuses = EffectiveBonuses {
            bonus_armor: 0,
            bonus_damage: 0,
            bonus_hit_points: 0,
            granted_abilities: Vec::new(),
        };
        for item in &self.items {
            bonuses.bonus_armor += item.bonus_armor;
            bonuses.bonus_damage += item.bonus_damage;
            bonuses.bonus_hit_points += item.bonus_hit_points;
            if let Some(ability) = &item.granted_ability {
                bonuses.granted_abilities.push(ability.clone());
            }
        }
        bonuses
    }

    pub fn readback(&self) -> InventoryReadback {
        InventoryReadback {
            schema: super::OBJECT_RUNTIME_SCHEMA.to_string(),
            capacity: self.capacity,
            occupied: self.items.len(),
            items: self
                .items
                .iter()
                .map(|item| ItemSlotReadback {
                    object_id: item.object_id.clone(),
                    kind: item.kind,
                    charges: item.charges,
                })
                .collect(),
            effective: self.effective_bonuses(),
        }
    }
}

#[cfg(test)]
#[path = "object_runtime_item_tests.rs"]
mod tests;
