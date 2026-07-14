//! #853 runtime follow-up: hero carry-over consumption.
//!
//! At chapter end a hero's live progress (level / XP / HP / inventory) is persisted
//! into the campaign KV store through a [`RuntimeCampaignHeroSlot`] (the authored +
//! lowered #853 data model). At the next chapter's start it is rehydrated. The
//! slot's `carries_level` / `carries_items` flags are honored AT PERSIST time, so a
//! slot that does not carry a field writes the reset baseline -- the rehydrated hero
//! then deterministically reflects exactly what the campaign author declared.

use crate::game_package::RuntimeCampaignHeroSlot;

use super::{
    error::{GameRuntimeError, invalid},
    kv_store::{CampaignKvStore, CampaignUnitSnapshot},
};

/// The KV category every hero carry-over datum is stored under (keyed by slot id).
pub const HERO_CARRYOVER_CATEGORY: &str = "hero_carryover";

/// A hero's live runtime progress at chapter end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeroProgress {
    pub hero_key: String,
    pub level: u32,
    pub experience: u64,
    pub hp_milli: u32,
    pub item_keys: Vec<String>,
}

/// Persist a hero's progress into the campaign store for the given carry-over slot,
/// honoring the slot's carry flags. `progress.hero_key` must match the slot.
pub fn persist_hero_carryover(
    store: &mut CampaignKvStore,
    slot: &RuntimeCampaignHeroSlot,
    progress: &HeroProgress,
) -> Result<(), GameRuntimeError> {
    if progress.hero_key != slot.hero_key {
        return invalid(
            "hero_carryover.hero_key",
            format!(
                "progress hero {} does not match slot hero {}",
                progress.hero_key, slot.hero_key
            ),
        );
    }
    let snapshot = CampaignUnitSnapshot {
        unit_key: slot.hero_key.clone(),
        level: if slot.carries_level {
            progress.level
        } else {
            1
        },
        experience: if slot.carries_level {
            progress.experience
        } else {
            0
        },
        hp_milli: progress.hp_milli,
        item_keys: if slot.carries_items {
            progress.item_keys.clone()
        } else {
            Vec::new()
        },
    };
    store.put_unit(HERO_CARRYOVER_CATEGORY, &slot.slot_id, snapshot)
}

/// Rehydrate a hero's progress from the campaign store for the given slot. Fails
/// loud if the slot was never persisted or references a different hero.
pub fn rehydrate_hero_carryover(
    store: &CampaignKvStore,
    slot: &RuntimeCampaignHeroSlot,
) -> Result<HeroProgress, GameRuntimeError> {
    let snapshot = store.get_unit(HERO_CARRYOVER_CATEGORY, &slot.slot_id)?;
    if snapshot.unit_key != slot.hero_key {
        return invalid(
            "hero_carryover.unit_key",
            format!(
                "stored hero {} does not match slot hero {}",
                snapshot.unit_key, slot.hero_key
            ),
        );
    }
    Ok(HeroProgress {
        hero_key: snapshot.unit_key.clone(),
        level: snapshot.level,
        experience: snapshot.experience,
        hp_milli: snapshot.hp_milli,
        item_keys: snapshot.item_keys.clone(),
    })
}
