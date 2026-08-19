//! #1690 treasure + clothing catalog tranche: REAL Carrion Fields items
//! transcribed from `itemsearch_seed_2026_07_12.txt`.
//!
//! Mechanics/stats stay factual. Display names/lore are originalized per #984.
//! Item ids stay local to this fixture so `rpg.rs` is untouched.

use crate::rpg::{
    IdentifyReveal, ItemAffect, ItemAffectKind, ItemCondition, ItemKindPayload, ItemRevealProperty,
    ItemSpec, ItemWeight, RPG_ITEM_SPEC_SCHEMA, WearGating, WearSlot,
};

pub(crate) const CINDER_BRIDAL_CORONET_ITEM_ID: &str = "item.treasure.cinder_bridal_coronet";
pub(crate) const SOOT_OPAL_TORQUE_ITEM_ID: &str = "item.treasure.soot_opal_torque";
pub(crate) const DROWNED_KIN_TEETH_BRACELET_ITEM_ID: &str =
    "item.clothing.drowned_kin_teeth_bracelet";
pub(crate) const DUSK_PRIMARCH_VESTMENTS_ITEM_ID: &str = "item.clothing.dusk_primarch_vestments";

const SOURCE_ISSUE: u32 = 1690;
const CANON_ISSUES: [u32; 4] = [936, 989, 1688, 1690];
const MECHANICS_SOURCE_URL: &str = "https://carrionfields.net/itemsearch";

pub(crate) fn catalog_1690_specs() -> [ItemSpec; 4] {
    [
        cinder_bridal_coronet_spec(),
        soot_opal_torque_spec(),
        drowned_kin_teeth_bracelet_spec(),
        dusk_primarch_vestments_spec(),
    ]
}

// CF source: "a ruby-encrusted bridal diadem" (The Oryx Steppes) -- treasure,
// Wear head, Material ruby, Level 51, Weight 1 lb 9 oz, Flags glowing humming
// dark magic noremove female_only. Affects: hp +10, intelligence -2.
pub(crate) fn cinder_bridal_coronet_spec() -> ItemSpec {
    wearable(
        CINDER_BRIDAL_CORONET_ITEM_ID,
        "a cinder-set bridal coronet",
        &["coronet", "bridal", "diadem"],
        "area.ashen_reach.oryx_steppes",
        "The Oryx Steppes",
        ItemKindPayload::Treasure,
        WearSlot::Head,
        weight(1, 9),
        "ruby",
        &[
            "glowing",
            "humming",
            "dark",
            "magic",
            "noremove",
            "female_only",
        ],
        &[
            affect(ItemAffectKind::Hp, 10),
            affect(ItemAffectKind::Intelligence, -2),
        ],
        "CF source: 'a ruby-encrusted bridal diadem' (The Oryx Steppes), treasure/head, ruby, \
         L51, 1 lb 9 oz, glowing humming dark magic noremove female_only; hp +10, intelligence -2.",
    )
}

// CF source: "a blackened opal necklace" (Underdark) -- treasure, Wear neck,
// Material gem, Level 51, Weight 4 lb 12 oz, Flags magic. Affects: mana +35.
pub(crate) fn soot_opal_torque_spec() -> ItemSpec {
    wearable(
        SOOT_OPAL_TORQUE_ITEM_ID,
        "a soot-veiled opal torque",
        &["torque", "necklace", "opal"],
        "area.ashen_reach.underdark",
        "Underdark",
        ItemKindPayload::Treasure,
        WearSlot::Neck,
        weight(4, 12),
        "gem",
        &["magic"],
        &[affect(ItemAffectKind::Mana, 35)],
        "CF source: 'a blackened opal necklace' (Underdark), treasure/neck, gem, L51, 4 lb 12 oz, \
         magic; mana +35.",
    )
}

// CF source: "a bracelet of human teeth" (The Sea of Despair) -- clothing,
// Wear wrist, Material bone, Level 51, Weight 0 lb 10 oz, Flags evil anti_good
// human_only. Affects: damage roll +2, hit roll +2, wisdom -4.
pub(crate) fn drowned_kin_teeth_bracelet_spec() -> ItemSpec {
    wearable(
        DROWNED_KIN_TEETH_BRACELET_ITEM_ID,
        "a wristlet of drowned-kin teeth",
        &["wristlet", "bracelet", "teeth"],
        "area.ashen_reach.sea_of_despair",
        "The Sea of Despair",
        ItemKindPayload::Clothing,
        WearSlot::Wrist,
        weight(0, 10),
        "bone",
        &["evil", "anti_good", "human_only"],
        &[
            affect(ItemAffectKind::DamageRoll, 2),
            affect(ItemAffectKind::HitRoll, 2),
            affect(ItemAffectKind::Wisdom, -4),
        ],
        "CF source: 'a bracelet of human teeth' (The Sea of Despair), clothing/wrist, bone, L51, \
         0 lb 10 oz, evil anti_good human_only; damage roll +2, hit roll +2, wisdom -4.",
    )
}

// CF source: "some Primate's robes" (The Basilica) -- clothing, Wear about,
// Material cloth, Level 51, Weight 5 lb 4 oz, Flags dark evil anti_good
// anti_neutral. Affects: charisma -5, mana +20, save vs spell -5.
pub(crate) fn dusk_primarch_vestments_spec() -> ItemSpec {
    wearable(
        DUSK_PRIMARCH_VESTMENTS_ITEM_ID,
        "some dusk-primarch's vestments",
        &["vestments", "robes", "primarch"],
        "area.ashen_reach.basilica",
        "The Basilica",
        ItemKindPayload::Clothing,
        WearSlot::About,
        weight(5, 4),
        "cloth",
        &["dark", "evil", "anti_good", "anti_neutral"],
        &[
            affect(ItemAffectKind::Charisma, -5),
            affect(ItemAffectKind::Mana, 20),
            affect(ItemAffectKind::SaveVsSpell, -5),
        ],
        "CF source: 'some Primate's robes' (The Basilica), clothing/about, cloth, L51, 5 lb 4 oz, \
         dark evil anti_good anti_neutral; charisma -5, mana +20, save vs spell -5.",
    )
}

#[allow(clippy::too_many_arguments)]
fn wearable(
    item_id: &str,
    display_name: &str,
    keywords: &[&str],
    source_area_id: &str,
    source_area_name: &str,
    kind_payload: ItemKindPayload,
    slot: WearSlot,
    weight: ItemWeight,
    material: &str,
    flags: &[&str],
    affects: &[ItemAffect],
    source_note: &str,
) -> ItemSpec {
    ItemSpec {
        schema: RPG_ITEM_SPEC_SCHEMA.to_string(),
        item_id: item_id.to_string(),
        display_name: display_name.to_string(),
        keywords: keywords.iter().map(|k| k.to_string()).collect(),
        source_area_id: source_area_id.to_string(),
        source_area_name: source_area_name.to_string(),
        kind_payload,
        wear: WearGating {
            slot,
            gating_race_ids: Vec::new(),
        },
        level: 51,
        weight,
        // itemsearch does not publish coin value; 0 marks unpublished (factual).
        value_coin: 0,
        material: material.to_string(),
        flags: flags.iter().map(|f| f.to_string()).collect(),
        armor: None,
        weapon: None,
        affects: affects.to_vec(),
        condition: ItemCondition {
            breakage_prone: false,
            repairable: true,
        },
        restring: None,
        identify: jewelry_identify(),
        source_issue: SOURCE_ISSUE,
        canon_issues: CANON_ISSUES.to_vec(),
        mechanics_source_url: MECHANICS_SOURCE_URL.to_string(),
        implementation_notes: vec![
            source_note.to_string(),
            "Name originalized per #984; mechanics/stats transcribed unchanged from the \
             2026-07-12 itemsearch seed."
                .to_string(),
            "value_coin=0 marks a field itemsearch does not publish.".to_string(),
        ],
    }
}

fn affect(affect: ItemAffectKind, modifier: i32) -> ItemAffect {
    ItemAffect { affect, modifier }
}

fn weight(pounds: u16, ounces: u16) -> ItemWeight {
    ItemWeight { pounds, ounces }
}

fn jewelry_identify() -> IdentifyReveal {
    IdentifyReveal {
        identify_reveals: vec![
            ItemRevealProperty::Level,
            ItemRevealProperty::Weight,
            ItemRevealProperty::Value,
            ItemRevealProperty::Material,
            ItemRevealProperty::StatAffects,
            ItemRevealProperty::Flags,
        ],
        deep_lore_reveals: vec![
            ItemRevealProperty::SpecialProc,
            ItemRevealProperty::AlignmentRestriction,
        ],
    }
}
