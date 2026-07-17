//! Unit tests for the #823/#824/#826/#828 p2 object-data field-set modules: deterministic
//! extraction, canonical enum/flag/range rejection, and cross-field lowering-time rules.

use litd_engine::math::Transform;

use super::buff_fields::{build_buff_record, validate_buff_record};
use super::interface_fields::{build_interface_record, validate_interface_record};
use super::scatter_fields::{
    build_destructible_record, build_doodad_record, validate_destructible_record,
    validate_doodad_record,
};
use super::upgrade_fields::{
    build_upgrade_record, lowered_upgrade_document, validate_upgrade_record,
};
use crate::history::{EditorDocument, EditorObject};

fn obj(kind: &str, props: &[(&str, &str)]) -> EditorObject {
    obj_with_id("obj.p2.test", kind, props)
}

fn obj_with_id(id: &str, kind: &str, props: &[(&str, &str)]) -> EditorObject {
    let mut object = EditorObject::new(id, kind, None, Transform::IDENTITY);
    for (key, value) in props {
        object = object.with_property(*key, *value);
    }
    object
}

/// A minimal but complete authored upgrade object (#1837 cross-ref tests). `tech`/`applies` are
/// the raw comma/pipe ref lists placed on `upgrade.tech_requires` / `upgrade.applies_to`.
fn upgrade_obj(tech: &str, applies: &str) -> EditorObject {
    obj_with_id(
        "upgrade.blades",
        "Upgrade",
        &[
            ("object.rawcode", "Ubl1"),
            ("object.base_id", "base.upgrade.blades"),
            ("object.display_name", "Steel Blades"),
            ("upgrade.effect_kind", "attack"),
            ("upgrade.level_count", "1"),
            ("upgrade.level_deltas", "2"),
            ("upgrade.gold_costs", "100"),
            ("upgrade.lumber_costs", "0"),
            ("upgrade.research_times", "10"),
            ("upgrade.tech_requires", tech),
            ("upgrade.applies_to", applies),
        ],
    )
}

fn xref_document() -> EditorDocument {
    EditorDocument::new("calyx://world/issue1837-upgrade-xref", "issue1837-rev-1")
        .expect("xref document must validate")
}

// ---- #823 buffs ----

#[test]
fn buff_record_extracts_full_status_and_aura() {
    let object = obj(
        "Buff",
        &[
            ("buff.status_name", "Blessing"),
            ("buff.status_icon", "icons/bless.blp"),
            ("buff.polarity", "positive"),
            ("buff.aura_radius", "500"),
            ("buff.aura_targets", "ground,air"),
            ("buff.stacking_rule", "refresh"),
            ("buff.duration_semantics", "timed"),
            ("buff.duration_secs", "30"),
        ],
    );
    let record = build_buff_record(&object).expect("buff record must build");
    assert_eq!(record.polarity, "positive");
    assert_eq!(record.aura_radius, 500);
    assert_eq!(record.aura_targets, vec!["ground", "air"]);
    assert_eq!(record.duration_secs, 30);
    validate_buff_record(&record).expect("built record must validate");
}

#[test]
fn buff_rejects_bad_polarity_and_timed_zero_duration() {
    let bad_polarity = obj("Buff", &[("buff.polarity", "chaotic")]);
    assert!(build_buff_record(&bad_polarity).is_err());
    let timed_zero = obj(
        "Buff",
        &[
            ("buff.duration_semantics", "timed"),
            ("buff.duration_secs", "0"),
        ],
    );
    let record = build_buff_record(&timed_zero).expect("extraction succeeds");
    assert!(validate_buff_record(&record).is_err());
}

// ---- #824 upgrades ----

#[test]
fn upgrade_record_requires_one_value_per_level() {
    let object = obj(
        "Upgrade",
        &[
            ("upgrade.effect_kind", "armor"),
            ("upgrade.level_count", "3"),
            ("upgrade.level_deltas", "1,2,3"),
            ("upgrade.gold_costs", "100,200,300"),
            ("upgrade.lumber_costs", "0,0,0"),
            ("upgrade.research_times", "30,60,90"),
            ("upgrade.tech_requires", "tech.smithy"),
            ("upgrade.applies_to", "unit.footman,unit.knight"),
        ],
    );
    let record = build_upgrade_record(&object).expect("upgrade record must build");
    assert_eq!(record.level_count, 3);
    assert_eq!(record.level_deltas, vec![1, 2, 3]);
    assert_eq!(record.applies_to.len(), 2);
}

#[test]
fn upgrade_rejects_mismatched_level_vectors() {
    let object = obj(
        "Upgrade",
        &[
            ("upgrade.level_count", "3"),
            ("upgrade.level_deltas", "1,2"),
            ("upgrade.gold_costs", "1,2,3"),
            ("upgrade.lumber_costs", "0,0,0"),
            ("upgrade.research_times", "1,2,3"),
        ],
    );
    assert!(build_upgrade_record(&object).is_err());
}

#[test]
fn upgrade_validate_flags_bad_effect_kind() {
    let mut record = build_upgrade_record(&obj(
        "Upgrade",
        &[
            ("upgrade.level_count", "1"),
            ("upgrade.level_deltas", "5"),
            ("upgrade.gold_costs", "100"),
            ("upgrade.lumber_costs", "0"),
            ("upgrade.research_times", "10"),
        ],
    ))
    .expect("record builds");
    record.effect_kind = "teleport".to_string();
    assert!(validate_upgrade_record(&record).is_err());
}

// ---- #1837: #824 upgrade cross-record existence validation (the #820 hero learnable pattern) ----

#[test]
fn upgrade_lowering_accepts_resolved_cross_refs() {
    let mut document = xref_document();
    document
        .upsert_object(obj_with_id(
            "tech.smithy",
            "Tech",
            &[
                ("object.rawcode", "Tsmi"),
                ("object.display_name", "Smithy"),
            ],
        ))
        .unwrap();
    document
        .upsert_object(obj_with_id(
            "unit.footman",
            "Unit",
            &[
                ("object.rawcode", "ufoo"),
                ("object.display_name", "Footman"),
            ],
        ))
        .unwrap();
    document
        .upsert_object(upgrade_obj("tech.smithy", "unit.footman"))
        .unwrap();
    let lowered =
        lowered_upgrade_document(&document, "upgrade.blades").expect("resolved refs must lower");
    assert_eq!(lowered.upgrade.tech_requires, vec!["tech.smithy"]);
    assert_eq!(lowered.upgrade.applies_to, vec!["unit.footman"]);
}

#[test]
fn upgrade_lowering_rejects_dangling_tech_requires() {
    let mut document = xref_document();
    document
        .upsert_object(upgrade_obj("tech.missing_smithy", ""))
        .unwrap();
    let err = lowered_upgrade_document(&document, "upgrade.blades").unwrap_err();
    let message = format!("{err:?}");
    assert!(
        message.contains("tech.missing_smithy"),
        "error must name the missing tech id: {message}"
    );
    assert!(
        message.contains("tech_requires"),
        "error must name the tech_requires field: {message}"
    );
}

#[test]
fn upgrade_lowering_rejects_dangling_applies_to() {
    let mut document = xref_document();
    document
        .upsert_object(upgrade_obj("", "unit.ghost"))
        .unwrap();
    let err = lowered_upgrade_document(&document, "upgrade.blades").unwrap_err();
    let message = format!("{err:?}");
    assert!(
        message.contains("unit.ghost") && message.contains("applies_to"),
        "error must name the missing applies-to id: {message}"
    );
}

#[test]
fn upgrade_lowering_rejects_wrong_kind_applies_to() {
    let mut document = xref_document();
    document
        .upsert_object(obj_with_id(
            "tech.smithy",
            "Tech",
            &[
                ("object.rawcode", "Tsmi"),
                ("object.display_name", "Smithy"),
            ],
        ))
        .unwrap();
    // applies_to points at the Tech record, which is not a Unit/Hero -> rejected by kind.
    document
        .upsert_object(upgrade_obj("tech.smithy", "tech.smithy"))
        .unwrap();
    let err = lowered_upgrade_document(&document, "upgrade.blades").unwrap_err();
    let message = format!("{err:?}");
    assert!(
        message.contains("tech.smithy") && message.contains("applies_to"),
        "error must name the wrong-kind applies-to id: {message}"
    );
}

// ---- #826 destructibles & doodads ----

#[test]
fn destructible_enforces_armor_below_hp() {
    let object = obj(
        "Destructible",
        &[
            ("destructible.kind", "gate"),
            ("destructible.max_hp", "500"),
            ("destructible.armor", "600"),
        ],
    );
    assert!(build_destructible_record(&object).is_err());
    let ok = obj(
        "Destructible",
        &[
            ("destructible.kind", "wall"),
            ("destructible.max_hp", "500"),
            ("destructible.armor", "10"),
            ("destructible.targeted_as", "wall,structure"),
        ],
    );
    let record = build_destructible_record(&ok).expect("record builds");
    assert_eq!(record.kind, "wall");
    validate_destructible_record(&record).expect("validates");
}

#[test]
fn doodad_enforces_scale_ordering() {
    let bad = obj(
        "Doodad",
        &[
            ("doodad.min_scale_milli", "2000"),
            ("doodad.max_scale_milli", "1000"),
        ],
    );
    assert!(build_doodad_record(&bad).is_err());
    let ok = obj(
        "Doodad",
        &[
            ("doodad.variations", "4"),
            ("doodad.min_scale_milli", "800"),
            ("doodad.max_scale_milli", "1200"),
        ],
    );
    let record = build_doodad_record(&ok).expect("record builds");
    assert_eq!(record.variations, 4);
    validate_doodad_record(&record).expect("validates");
}

// ---- #828 Game Interface ----

#[test]
fn interface_collects_prefixed_overrides() {
    let object = obj(
        "GameInterface",
        &[
            ("interface.string.QUEST_TITLE", "The Long Dark"),
            ("interface.color.player1", "ff0000"),
            ("interface.icon.attack", "icons/attack.blp"),
            ("interface.cmd.attack", "0,0"),
            ("interface.cmd.stop", "1,0"),
            ("interface.message_duration_secs", "12"),
            ("interface.message_font_pct", "120"),
        ],
    );
    let record = build_interface_record(&object).expect("interface record must build");
    assert_eq!(
        record.ui_strings.get("QUEST_TITLE").map(String::as_str),
        Some("The Long Dark")
    );
    assert_eq!(record.command_cells.len(), 2);
    assert_eq!(record.message_font_pct, 120);
}

#[test]
fn interface_rejects_duplicate_command_cell() {
    let object = obj(
        "GameInterface",
        &[
            ("interface.cmd.attack", "0,0"),
            ("interface.cmd.stop", "0,0"),
        ],
    );
    assert!(build_interface_record(&object).is_err());
}

#[test]
fn interface_rejects_out_of_range_cell() {
    let object = obj("GameInterface", &[("interface.cmd.hero", "4,0")]);
    assert!(build_interface_record(&object).is_err());
}

#[test]
fn interface_validate_flags_bad_hex_color() {
    let mut record = build_interface_record(&obj("GameInterface", &[])).expect("builds");
    record
        .color_overrides
        .insert("player1".to_string(), "xyzabc".to_string());
    assert!(validate_interface_record(&record).is_err());
}
