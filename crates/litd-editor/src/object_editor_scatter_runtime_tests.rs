//! #1837: end-to-end tests that a lowered #826 scatter artifact is CONSUMED by the #1817
//! runtime. Author -> lower through the real #829 valve -> write the litd/data TOML to disk ->
//! read it back -> feed it into `DestructibleField`/break-sim and `DoodadScatterBrush::scatter`,
//! and assert the runtime honoured the lowered fields. Closes the "aligned by inspection but no
//! runtime consumption test" gap the #1833-#1836 reviews flagged.

use litd_engine::math::Transform;
use litd_engine::test_temp::TestTempDir;
use litd_engine::world_destructibles::DestructibleKind;

use super::super::lower::finalize_lowering;
use super::super::scatter_fields::lowered_scatter_document;
use super::{load_lowered_destructible_toml_into_sim, load_lowered_doodad_toml_into_scatter};
use crate::history::{EditorDocument, EditorObject};
use crate::object_editor::write_lowered_scatter_toml;

fn document() -> EditorDocument {
    EditorDocument::new(
        "calyx://world/issue1837-scatter-runtime",
        "issue1837-scatter-rev-1",
    )
    .expect("scatter-runtime document must validate")
}

fn destructible_object() -> EditorObject {
    EditorObject::new(
        "destructible.runtime.gate",
        "Destructible",
        None,
        Transform::IDENTITY,
    )
    .with_property("object.rawcode", "Dgt1")
    .with_property("object.base_id", "base.destructible.gate")
    .with_property("object.display_name", "Iron Gate")
    .with_property("destructible.kind", "gate")
    .with_property("destructible.max_hp", "500")
    .with_property("destructible.armor", "100")
    .with_property("destructible.armor_type", "metal")
    .with_property("destructible.targeted_as", "wall,structure")
    .with_property("destructible.death_art", "art/gate_death.mdx")
}

fn doodad_object() -> EditorObject {
    EditorObject::new("doodad.runtime.pine", "Doodad", None, Transform::IDENTITY)
        .with_property("object.rawcode", "Dpn1")
        .with_property("object.base_id", "base.doodad.pine")
        .with_property("object.display_name", "Pine Cluster")
        .with_property("doodad.variations", "5")
        .with_property("doodad.art_ref", "art/pine.mdx")
        .with_property("doodad.min_scale_milli", "800")
        .with_property("doodad.max_scale_milli", "1600")
}

/// Lower one authored object through the real #829 scatter valve and persist the TOML to disk,
/// re-reading it back with fingerprint verification. Returns (on-disk TOML text, fingerprint).
fn lower_to_disk(object: EditorObject, temp: &TestTempDir, artifact: &str) -> (String, String) {
    let mut document = document();
    let object_id = object.id.clone();
    document.upsert_object(object).expect("object must persist");
    let doc = lowered_scatter_document(&document, &object_id).expect("scatter lowering must build");
    let lowered = finalize_lowering(doc).expect("scatter artifact must finalize");
    let path = temp.path().join("lowered").join(artifact);
    // Write + independent disk readback with fingerprint verification (the #829 valve contract).
    write_lowered_scatter_toml(&path, &lowered)
        .expect("lowered scatter TOML must persist + verify");
    let text = std::fs::read_to_string(&path).expect("lowered TOML must read back from disk");
    (text, lowered.fingerprint)
}

#[test]
fn lowered_destructible_drives_break_sim_damage() {
    let temp = TestTempDir::new("issue1837-scatter-runtime-destructible");
    let (toml, fingerprint) = lower_to_disk(destructible_object(), &temp, "destructible.toml");
    // A 300-damage hit against a 500-hp / 100-armor gate: the sim consumes the lowered fields, so
    // effective damage == 300 - 100 == 200 and hp_after == 500 - 200 == 300 (Damaged, not gone).
    let hit = load_lowered_destructible_toml_into_sim(&toml, &fingerprint, 300)
        .expect("lowered destructible must feed the break sim");
    assert_eq!(hit.kind, DestructibleKind::Gate);
    assert_eq!(hit.max_hp, 500);
    assert_eq!(hit.armor, 100);
    assert_eq!(
        hit.effective_damage, 200,
        "armor must be consumed as flat reduction"
    );
    assert_eq!(
        hit.hp_after, 300,
        "max_hp must be the starting HP the sim depletes"
    );
    assert!(!hit.destroyed);
}

#[test]
fn lowered_destructible_break_sim_destroys_on_lethal_hit() {
    let temp = TestTempDir::new("issue1837-scatter-runtime-destroy");
    let (toml, fingerprint) = lower_to_disk(destructible_object(), &temp, "destructible.toml");
    // A lethal hit: effective damage is capped at current HP (500) and the object is destroyed.
    let hit = load_lowered_destructible_toml_into_sim(&toml, &fingerprint, 100_000)
        .expect("lowered destructible must feed the break sim");
    assert_eq!(hit.effective_damage, 500);
    assert_eq!(hit.hp_after, 0);
    assert!(hit.destroyed);
}

#[test]
fn lowered_doodad_drives_scatter_brush() {
    let temp = TestTempDir::new("issue1837-scatter-runtime-doodad");
    let (toml, fingerprint) = lower_to_disk(doodad_object(), &temp, "doodad.toml");
    let scattered = load_lowered_doodad_toml_into_scatter(&toml, &fingerprint)
        .expect("lowered doodad must feed the scatter brush");
    assert_eq!(scattered.variations, 5);
    assert_eq!(scattered.min_scale_milli, 800);
    assert_eq!(scattered.max_scale_milli, 1600);
    assert_eq!(
        scattered.placement_count, 9,
        "full-density 3x3 footprint places every cell"
    );
    assert!(
        scattered.observed_min_scale >= 800 && scattered.observed_max_scale <= 1600,
        "every placement scale must land inside the lowered [800, 1600] band; observed [{}, {}]",
        scattered.observed_min_scale,
        scattered.observed_max_scale
    );
    assert!(
        scattered.max_variant_index < 5,
        "the runtime must only pick variant indices inside the lowered variation count"
    );
}
