//! #821 items + inventory - author -> persist -> readback -> in-sim behaviour FSV.
//!
//! Authors WC3-style items (permanent stat item, charged wand granting an
//! ability, consumable) as editor property bags, persists them, reads them BACK,
//! lowers through `litd_engine::object_runtime::item`, and drives an inventory:
//! pickup + effective stat bonuses, charge depletion + consumption, and drop.

use std::collections::BTreeMap;

use litd_engine::{
    fsv_artifacts::begin_issue_run,
    object_runtime::item::{Inventory, ItemData},
};
use serde_json::{Value, json};

type Bag = BTreeMap<String, String>;
type Doc = BTreeMap<String, Bag>;

fn bag(pairs: &[(&str, &str)]) -> Bag {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn ring() -> Bag {
    bag(&[
        ("object.display_name", "Ring of Protection"),
        ("object.rawcode", "rde1"),
        ("item.kind", "permanent"),
        ("item.bonus.armor", "3"),
    ])
}

fn wand() -> Bag {
    bag(&[
        ("object.display_name", "Wand of Lightning"),
        ("object.rawcode", "wcyc"),
        ("item.kind", "charged"),
        ("item.charges", "3"),
        ("item.ability", "ability.chain_lightning"),
        ("item.bonus.damage", "5"),
    ])
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue821_item_inventory_runtime")?;

    // author -> persist -> readback.
    let authored: Doc = BTreeMap::from([
        ("item.ring".to_string(), ring()),
        ("item.wand".to_string(), wand()),
    ]);
    let document = json!({ "schema": "litd.editor.object_document.v1", "objects": authored });
    let persisted = run.write_json_artifact("authored-object-document.json", &document)?;
    let read_objects: Doc = serde_json::from_value(persisted.json["objects"].clone())?;
    let ring_item = ItemData::lower("item.ring", &read_objects["item.ring"])?;
    let wand_item = ItemData::lower("item.wand", &read_objects["item.wand"])?;

    // in-sim inventory life-cycle.
    let mut inv = Inventory::with_default_slots();
    inv.pickup(ring_item.clone())?;
    inv.pickup(wand_item.clone())?;
    let after_pickup = inv.readback();
    let use1 = inv.use_item("item.wand")?;
    let use2 = inv.use_item("item.wand")?;
    let use3 = inv.use_item("item.wand")?; // last charge -> consumed
    let after_use = inv.readback();
    let dropped = inv.drop_item("item.ring")?;
    let after_drop = inv.readback();

    let report = json!({
        "schema": "litd.issue821.item_inventory_runtime_fsv.v1",
        "issue": 821,
        "source_of_truth": {
            "authored_document": persisted.path.display().to_string(),
            "authored_sha256": persisted.sha256,
            "report_path": run.report_path().display().to_string(),
        },
        "lowered_items": { "ring": ring_item, "wand": wand_item },
        "expected_actuals": {
            "occupied_after_pickup": after_pickup.occupied as i64,
            "armor_after_pickup": after_pickup.effective.bonus_armor,
            "damage_after_pickup": after_pickup.effective.bonus_damage,
            "granted_ability_count": after_pickup.effective.granted_abilities.len() as i64,
            "wand_consumed": use3.consumed,
            "occupied_after_use": after_use.occupied as i64,
            "damage_after_use": after_use.effective.bonus_damage,
            "dropped_id": dropped.object_id,
            "occupied_after_drop": after_drop.occupied as i64,
            "armor_after_drop": after_drop.effective.bonus_armor,
        },
        "happy_path": {
            "after_pickup": after_pickup,
            "uses": [use1, use2, use3],
            "after_use": after_use,
            "after_drop": after_drop,
        },
        "edges": [
            capacity_edge()?,
            use_permanent_edge()?,
            edge("invalid_kind", "item.bad_kind", with(ring(), "item.kind", "artifact"))?,
        ],
    });

    require_i64(&report["expected_actuals"]["occupied_after_pickup"], 2)?;
    require_i64(&report["expected_actuals"]["armor_after_pickup"], 3)?;
    require_i64(&report["expected_actuals"]["damage_after_pickup"], 5)?;
    require_i64(&report["expected_actuals"]["granted_ability_count"], 1)?;
    require_i64(&report["expected_actuals"]["occupied_after_use"], 1)?;
    require_i64(&report["expected_actuals"]["damage_after_use"], 0)?;
    require_i64(&report["expected_actuals"]["occupied_after_drop"], 0)?;
    require_i64(&report["expected_actuals"]["armor_after_drop"], 0)?;
    require_bool(&report["expected_actuals"]["wand_consumed"], true)?;

    let readback = run.write_report(&report)?;
    println!(
        "ISSUE821_ITEM_INVENTORY_FSV report={} sha256={} authored={} armor_pickup={} dmg_pickup={} wand_consumed={} occupied_use={} occupied_drop={} edges={}",
        readback.path.display(),
        readback.sha256,
        persisted.sha256,
        after_pickup.effective.bonus_armor,
        after_pickup.effective.bonus_damage,
        use3.consumed,
        after_use.occupied,
        after_drop.occupied,
        readback.json["edges"]
            .as_array()
            .map(Vec::len)
            .unwrap_or_default(),
    );
    Ok(())
}

fn with(mut props: Bag, key: &str, value: &str) -> Bag {
    props.insert(key.to_string(), value.to_string());
    props
}

// Picking up past a full backpack must fail loud without mutating the inventory.
fn capacity_edge() -> Result<Value, Box<dyn std::error::Error>> {
    let mut inv = Inventory::new(1);
    inv.pickup(ItemData::lower("item.ring", &ring())?)?;
    let error = match inv.pickup(ItemData::lower("item.wand", &wand())?) {
        Ok(()) => return Err("edge capacity: expected full inventory to reject pickup".into()),
        Err(error) => error,
    };
    Ok(json!({
        "case": "inventory_full",
        "error_code": error.code(),
        "error": error.to_string(),
        "occupied_unchanged": inv.occupied() == 1,
    }))
}

// Using a permanent (charge-less) item must fail loud.
fn use_permanent_edge() -> Result<Value, Box<dyn std::error::Error>> {
    let mut inv = Inventory::with_default_slots();
    inv.pickup(ItemData::lower("item.ring", &ring())?)?;
    let error = match inv.use_item("item.ring") {
        Ok(_) => return Err("edge use_permanent: expected permanent item to reject use".into()),
        Err(error) => error,
    };
    Ok(
        json!({ "case": "use_permanent_item", "error_code": error.code(), "error": error.to_string() }),
    )
}

fn edge(case: &str, id: &str, props: Bag) -> Result<Value, Box<dyn std::error::Error>> {
    let error = match ItemData::lower(id, &props) {
        Ok(_) => return Err(format!("edge {case}: expected malformed item to fail").into()),
        Err(error) => error,
    };
    Ok(json!({ "case": case, "error_code": error.code(), "error": error.to_string() }))
}

fn require_i64(value: &Value, expected: i64) -> Result<(), Box<dyn std::error::Error>> {
    match value.as_i64() {
        Some(actual) if actual == expected => Ok(()),
        actual => Err(format!("expected {expected}, got {actual:?}").into()),
    }
}

fn require_bool(value: &Value, expected: bool) -> Result<(), Box<dyn std::error::Error>> {
    match value.as_bool() {
        Some(actual) if actual == expected => Ok(()),
        actual => Err(format!("expected {expected}, got {actual:?}").into()),
    }
}
