//! #1690 treasure + clothing catalog: readback matches transcribed CF facts,
//! then persist_and_lower + independent Calyx store readback.

use crate::{
    calyx_content::{EngineCalyxContentStore, EngineContentKind},
    calyx_persistence::{EngineCalyxDatabase, EngineCalyxDatabaseConfig},
    rpg::{
        ItemAffectKind, ItemSpec, item_spec_content_records, item_spec_readback,
        persist_and_lower_rpg_authored_content, validate_rpg_authored_content_records,
    },
    rpg_item_specs_catalog_1690::{
        CINDER_BRIDAL_CORONET_ITEM_ID, DROWNED_KIN_TEETH_BRACELET_ITEM_ID,
        DUSK_PRIMARCH_VESTMENTS_ITEM_ID, SOOT_OPAL_TORQUE_ITEM_ID, catalog_1690_specs,
        cinder_bridal_coronet_spec, drowned_kin_teeth_bracelet_spec, dusk_primarch_vestments_spec,
        soot_opal_torque_spec,
    },
};

struct ExpectedFacts {
    item_id: &'static str,
    kind: &'static str,
    wear_slot: &'static str,
    level: u16,
    weight_total_ounces: u32,
    material: &'static str,
    flags: &'static [&'static str],
    affects: &'static [(ItemAffectKind, i32)],
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1690_cinder_bridal_coronet_matches_source_facts() {
    assert_transcribed_facts(
        &cinder_bridal_coronet_spec(),
        ExpectedFacts {
            item_id: CINDER_BRIDAL_CORONET_ITEM_ID,
            kind: "treasure",
            wear_slot: "head",
            level: 51,
            weight_total_ounces: 1 * 16 + 9,
            material: "ruby",
            flags: &[
                "glowing",
                "humming",
                "dark",
                "magic",
                "noremove",
                "female_only",
            ],
            affects: &[(ItemAffectKind::Hp, 10), (ItemAffectKind::Intelligence, -2)],
        },
    );
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1690_soot_opal_torque_matches_source_facts() {
    assert_transcribed_facts(
        &soot_opal_torque_spec(),
        ExpectedFacts {
            item_id: SOOT_OPAL_TORQUE_ITEM_ID,
            kind: "treasure",
            wear_slot: "neck",
            level: 51,
            weight_total_ounces: 4 * 16 + 12,
            material: "gem",
            flags: &["magic"],
            affects: &[(ItemAffectKind::Mana, 35)],
        },
    );
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1690_drowned_kin_teeth_bracelet_matches_source_facts() {
    assert_transcribed_facts(
        &drowned_kin_teeth_bracelet_spec(),
        ExpectedFacts {
            item_id: DROWNED_KIN_TEETH_BRACELET_ITEM_ID,
            kind: "clothing",
            wear_slot: "wrist",
            level: 51,
            weight_total_ounces: 10,
            material: "bone",
            flags: &["evil", "anti_good", "human_only"],
            affects: &[
                (ItemAffectKind::DamageRoll, 2),
                (ItemAffectKind::HitRoll, 2),
                (ItemAffectKind::Wisdom, -4),
            ],
        },
    );
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1690_dusk_primarch_vestments_matches_source_facts() {
    assert_transcribed_facts(
        &dusk_primarch_vestments_spec(),
        ExpectedFacts {
            item_id: DUSK_PRIMARCH_VESTMENTS_ITEM_ID,
            kind: "clothing",
            wear_slot: "about",
            level: 51,
            weight_total_ounces: 5 * 16 + 4,
            material: "cloth",
            flags: &["dark", "evil", "anti_good", "anti_neutral"],
            affects: &[
                (ItemAffectKind::Charisma, -5),
                (ItemAffectKind::Mana, 20),
                (ItemAffectKind::SaveVsSpell, -5),
            ],
        },
    );
}

#[cfg(feature = "full-tests")]
#[test]
fn issue1690_catalog_tranche_persists_and_reads_back_from_calyx_store() {
    for spec in catalog_1690_specs() {
        let records = item_spec_content_records(&spec).unwrap();
        let validation = validate_rpg_authored_content_records(&records).unwrap();
        let (store, _vault) = content_store(&spec.item_id);
        let lowered = persist_and_lower_rpg_authored_content(&store, &records).unwrap();
        let row = store
            .get_content_for_editor(records[0].kind, &records[0].id)
            .unwrap();

        assert_eq!(records.len(), 1);
        assert_eq!(validation.record_count, 1);
        assert!(validation.all_editor_authored_sources);
        assert_eq!(row.kind, EngineContentKind::Item);
        assert_eq!(row.id, spec.item_id);
        assert_eq!(row.payload["item_id"], spec.item_id);
        assert_eq!(row.payload["level"], spec.level);
        assert!(
            row.source_path
                .starts_with("editor://rpg/ashen_reach/item_specs/")
        );
        assert_eq!(lowered.row_count, 1);
        assert_eq!(lowered.entities[0].surface_kind, "item_spec");
        assert!(lowered.entities[0].lowered_field_count > 0);

        let item_spec_sha256 = row.payload["item_spec_sha256"]
            .as_str()
            .expect("payload.item_spec_sha256");
        assert_eq!(item_spec_sha256.len(), 64);
        assert_eq!(row.input_sha256.len(), 64);
        assert_eq!(row.lowering.fingerprint.len(), 64);
        println!(
            "ASTER_READBACK kind={} id={} item_spec_sha256={} input_sha256={} lowering_fingerprint={}",
            row.kind.as_str(),
            row.id,
            item_spec_sha256,
            row.input_sha256,
            row.lowering.fingerprint
        );
    }
}

fn assert_transcribed_facts(spec: &ItemSpec, expected: ExpectedFacts) {
    let readback = item_spec_readback(spec).expect("item_spec_readback");
    assert_eq!(readback.schema, "litd.rpg.item_spec.v1");
    assert_eq!(readback.item_id, expected.item_id);
    assert_eq!(readback.kind, expected.kind);
    assert_eq!(readback.wear_slot, expected.wear_slot);
    assert_eq!(readback.level, expected.level);
    assert_eq!(readback.weight_total_ounces, expected.weight_total_ounces);
    assert_eq!(readback.material, expected.material);
    assert_eq!(readback.flag_count, expected.flags.len());
    assert_eq!(readback.affect_count, expected.affects.len());
    assert!(!readback.has_armor);
    assert!(!readback.has_weapon);
    assert_eq!(readback.source_issue, 1690);
    assert_eq!(readback.item_spec_sha256.len(), 64);
    assert_eq!(
        spec.flags,
        expected
            .flags
            .iter()
            .map(|flag| (*flag).to_string())
            .collect::<Vec<_>>()
    );
    assert_eq!(spec.affects.len(), expected.affects.len());
    for (index, (kind, modifier)) in expected.affects.iter().enumerate() {
        assert_eq!(spec.affects[index].affect, *kind);
        assert_eq!(spec.affects[index].modifier, *modifier);
    }
    assert!(
        spec.mechanics_source_url
            .starts_with("https://carrionfields.net/")
    );
    assert!(spec.canon_issues.contains(&936));
    assert!(spec.canon_issues.contains(&989));
    assert!(spec.canon_issues.contains(&1688));
    assert!(spec.canon_issues.contains(&1690));
}

fn content_store(label: &str) -> (EngineCalyxContentStore, crate::test_temp::TestTempDir) {
    let vault_dir = unique_vault_dir(label);
    let database =
        EngineCalyxDatabase::open(EngineCalyxDatabaseConfig::for_vault(&vault_dir)).unwrap();
    (
        crate::calyx_content_tests::default_fixture_content_store(database, label),
        vault_dir,
    )
}

fn unique_vault_dir(label: &str) -> crate::test_temp::TestTempDir {
    let safe: String = label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    crate::test_temp::TestTempDir::new(&format!("issue1690-{safe}"))
}
