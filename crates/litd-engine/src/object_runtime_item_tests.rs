use std::collections::BTreeMap;

use super::*;

fn ring_props() -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "object.display_name".to_string(),
            "Ring of Protection".to_string(),
        ),
        ("object.rawcode".to_string(), "rde1".to_string()),
        ("item.kind".to_string(), "permanent".to_string()),
        ("item.bonus.armor".to_string(), "3".to_string()),
    ])
}

fn wand_props() -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "object.display_name".to_string(),
            "Wand of Lightning".to_string(),
        ),
        ("object.rawcode".to_string(), "wcyc".to_string()),
        ("item.kind".to_string(), "charged".to_string()),
        ("item.charges".to_string(), "3".to_string()),
        (
            "item.ability".to_string(),
            "ability.chain_lightning".to_string(),
        ),
        ("item.bonus.damage".to_string(), "5".to_string()),
    ])
}

#[test]
fn lowers_charged_item_with_ability_and_bonus() {
    let wand = ItemData::lower("item.wand", &wand_props()).unwrap();
    assert_eq!(wand.kind, ItemKind::Charged);
    assert_eq!(wand.charges, 3);
    assert_eq!(wand.max_charges, 3);
    assert!(wand.consumed_on_empty);
    assert_eq!(
        wand.granted_ability.as_deref(),
        Some("ability.chain_lightning")
    );
    assert_eq!(wand.bonus_damage, 5);
}

#[test]
fn pickup_enforces_capacity() {
    let mut inv = Inventory::new(2);
    inv.pickup(ItemData::lower("item.a", &ring_props()).unwrap())
        .unwrap();
    inv.pickup(ItemData::lower("item.b", &ring_props()).unwrap())
        .unwrap();
    let overflow = inv.pickup(ItemData::lower("item.c", &ring_props()).unwrap());
    assert!(overflow.is_err());
    assert_eq!(inv.occupied(), 2);
}

#[test]
fn effective_bonuses_sum_across_items_and_collect_abilities() {
    let mut inv = Inventory::with_default_slots();
    inv.pickup(ItemData::lower("item.ring", &ring_props()).unwrap())
        .unwrap();
    inv.pickup(ItemData::lower("item.wand", &wand_props()).unwrap())
        .unwrap();
    let bonuses = inv.effective_bonuses();
    assert_eq!(bonuses.bonus_armor, 3);
    assert_eq!(bonuses.bonus_damage, 5);
    assert_eq!(
        bonuses.granted_abilities,
        vec!["ability.chain_lightning".to_string()]
    );
}

#[test]
fn charges_deplete_then_item_is_consumed() {
    let mut inv = Inventory::with_default_slots();
    inv.pickup(ItemData::lower("item.wand", &wand_props()).unwrap())
        .unwrap();
    let first = inv.use_item("item.wand").unwrap();
    assert_eq!(first.charges_after, 2);
    assert!(!first.consumed);
    inv.use_item("item.wand").unwrap(); // -> 1
    let last = inv.use_item("item.wand").unwrap(); // -> 0, consumed
    assert_eq!(last.charges_after, 0);
    assert!(last.consumed);
    assert_eq!(inv.occupied(), 0);
    assert!(inv.use_item("item.wand").is_err()); // gone
}

#[test]
fn drop_removes_item_and_its_bonus() {
    let mut inv = Inventory::with_default_slots();
    inv.pickup(ItemData::lower("item.ring", &ring_props()).unwrap())
        .unwrap();
    assert_eq!(inv.effective_bonuses().bonus_armor, 3);
    let dropped = inv.drop_item("item.ring").unwrap();
    assert_eq!(dropped.object_id, "item.ring");
    assert_eq!(inv.effective_bonuses().bonus_armor, 0);
    assert!(inv.drop_item("item.ring").is_err());
}

#[test]
fn using_a_permanent_item_is_rejected() {
    let mut inv = Inventory::with_default_slots();
    inv.pickup(ItemData::lower("item.ring", &ring_props()).unwrap())
        .unwrap();
    assert!(inv.use_item("item.ring").is_err());
}

#[test]
fn charges_exceeding_max_is_rejected() {
    let mut props = wand_props();
    props.insert("item.charges".to_string(), "9".to_string());
    props.insert("item.max_charges".to_string(), "3".to_string());
    assert!(ItemData::lower("item.bad", &props).is_err());
}

#[test]
fn invalid_kind_is_rejected() {
    let mut props = ring_props();
    props.insert("item.kind".to_string(), "artifact".to_string());
    assert!(ItemData::lower("item.bad", &props).is_err());
}
