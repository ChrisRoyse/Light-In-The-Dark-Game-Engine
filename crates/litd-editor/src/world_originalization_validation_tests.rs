use super::*;

fn source_inventory() -> BTreeSet<String> {
    ["area.thera.galadon", "area.thera.voralian", "world.thera"]
        .into_iter()
        .map(str::to_string)
        .collect()
}

fn sample_ledger() -> WorldOriginalizationLedger {
    let inventory = source_inventory();
    WorldOriginalizationLedger {
        schema_version: WORLD_ORIGINALIZATION_SCHEMA_VERSION,
        ledger_id: "worl_0123456789abcdef0123456789abcdef".to_string(),
        generation: 1,
        source_inventory_fingerprint: source_inventory_fingerprint(&inventory),
        entries: vec![
            entry(
                "wore_00000000000000000000000000000001",
                "world.thera",
                "ashen-reach",
                "Ashen Reach",
                "Black rain and ember roads divide the last bright settlements.",
            ),
            entry(
                "wore_00000000000000000000000000000002",
                "area.thera.galadon",
                "galdmere",
                "Galdmere",
                "Vhael's bellward keeps watch where the cinder roads meet.",
            ),
            entry(
                "wore_00000000000000000000000000000003",
                "area.thera.voralian",
                "dawnward",
                "Dawnward",
                "The Sable Choir guards the western lantern gate at dusk.",
            ),
        ],
    }
}

fn entry(
    entry_id: &str,
    source_node_id: &str,
    canonical_slug: &str,
    display_name: &str,
    lore: &str,
) -> WorldOriginalizationEntry {
    WorldOriginalizationEntry {
        entry_id: entry_id.to_string(),
        status: WorldOriginalizationEntryStatus::Active,
        entity_kind: if source_node_id.starts_with("world.") {
            WorldOriginalizationEntityKind::World
        } else {
            WorldOriginalizationEntityKind::Area
        },
        source_node_id: source_node_id.to_string(),
        canonical_slug: canonical_slug.to_string(),
        display_name: display_name.to_string(),
        lore: lore.to_string(),
    }
}

#[test]
fn removed_source_identity_is_retained_as_an_empty_tombstone() {
    let mut inventory = source_inventory();
    inventory.remove("area.thera.voralian");
    let mut ledger = sample_ledger();
    ledger.source_inventory_fingerprint = source_inventory_fingerprint(&inventory);
    let removed = &mut ledger.entries[2];
    removed.status = WorldOriginalizationEntryStatus::Tombstone;
    removed.canonical_slug.clear();
    removed.display_name.clear();
    removed.lore.clear();

    validate_world_originalization_ledger(&ledger, &inventory)
        .expect("removed identity must survive outside active inventory as a tombstone");

    ledger.entries[2].display_name = "Removed Place".to_string();
    let error = error_text(validate_world_originalization_ledger(&ledger, &inventory));
    assert!(error.contains("tombstone player-facing fields must be empty"));
}

#[test]
fn tombstone_cannot_hide_a_source_that_is_still_active() {
    let mut ledger = sample_ledger();
    let entry = &mut ledger.entries[2];
    entry.status = WorldOriginalizationEntryStatus::Tombstone;
    entry.canonical_slug.clear();
    entry.display_name.clear();
    entry.lore.clear();

    let error = error_text(validate_world_originalization_ledger(
        &ledger,
        &source_inventory(),
    ));
    assert!(error.contains("still exists in the active source inventory"));
}

fn error_text(result: Result<(), EngineError>) -> String {
    result.expect_err("fixture must fail closed").to_string()
}

#[test]
fn committed_149_row_ashen_reach_ledger_is_closed_and_self_consistent() {
    let raw = include_str!("../../../content/ashen-reach/world_originalization.v1.json");
    let ledger: WorldOriginalizationLedger =
        serde_json::from_str(raw).expect("committed originalization ledger must match schema");
    let inventory = ledger
        .entries
        .iter()
        .map(|entry| entry.source_node_id.clone())
        .collect::<BTreeSet<_>>();
    assert_eq!(ledger.entries.len(), 149);
    assert_eq!(inventory.len(), 149);
    assert_eq!(
        ledger
            .entries
            .iter()
            .filter(|entry| entry.entity_kind == WorldOriginalizationEntityKind::Area)
            .count(),
        132
    );
    assert_eq!(
        ledger
            .entries
            .iter()
            .filter(|entry| entry.entity_kind == WorldOriginalizationEntityKind::Region)
            .count(),
        10
    );
    assert_eq!(
        ledger
            .entries
            .iter()
            .filter(|entry| entry.entity_kind == WorldOriginalizationEntityKind::Road)
            .count(),
        6
    );
    assert_eq!(
        ledger
            .entries
            .iter()
            .filter(|entry| entry.entity_kind == WorldOriginalizationEntityKind::World)
            .count(),
        1
    );
    validate_world_originalization_ledger(&ledger, &inventory)
        .expect("committed complete originalization ledger must validate");
}

#[test]
fn markdown_review_projection_exactly_matches_committed_json_rows() {
    let ledger = serde_json::from_str::<WorldOriginalizationLedger>(include_str!(
        "../../../content/ashen-reach/world_originalization.v1.json"
    ))
    .expect("committed originalization ledger must decode");
    assert!(
        ledger
            .entries
            .iter()
            .all(|entry| entry.status == WorldOriginalizationEntryStatus::Active),
        "add an explicit tombstone Markdown section before committing tombstone rows"
    );
    let expected = ledger
        .entries
        .iter()
        .map(|entry| {
            format!(
                "| `{}` | `{}` | `{}` | {} | {} |",
                entry.source_node_id,
                entry.entry_id,
                entry.canonical_slug,
                markdown_cell(&entry.display_name),
                markdown_cell(&entry.lore)
            )
        })
        .collect::<Vec<_>>();
    let actual = include_str!("../../../docs/world/ashen_reach_originalization_ledger.md")
        .lines()
        .filter(|line| line.starts_with("| `") && line.contains("| `wore_"))
        .map(str::to_string)
        .collect::<Vec<_>>();

    assert_eq!(
        actual, expected,
        "Markdown review projection drifted from JSON"
    );
}

fn markdown_cell(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace("\r\n", "<br>")
        .replace('\r', "<br>")
        .replace('\n', "<br>")
}

#[test]
fn rejects_caller_derived_source_name_and_unicode_display_name() {
    let mut ledger = sample_ledger();
    let forbidden = ["Old Source Harbor".to_string()].into_iter().collect();
    ledger.entries[2].lore = "A road leaves Old Source Harbor at dusk.".to_string();
    let error = validate_world_originalization_ledger_with_forbidden_names(
        &ledger,
        &source_inventory(),
        &forbidden,
    )
    .expect_err("source-corpus player name must fail")
    .to_string();
    assert!(error.contains("source-corpus name `Old Source Harbor`"));

    ledger = sample_ledger();
    ledger.entries[2].display_name = "Dawnwardé".to_string();
    let error = validate_world_originalization_ledger(&ledger, &source_inventory())
        .expect_err("v1 display-name grammar must reject Unicode")
        .to_string();
    assert!(error.contains("Unicode display names require a future explicit normalization"));
}

#[test]
fn validates_complete_real_ashen_reach_canon() {
    validate_world_originalization_ledger(&sample_ledger(), &source_inventory())
        .expect("complete original Ashen Reach ledger must validate");
}

#[test]
fn rejects_missing_and_extra_source_nodes() {
    let mut ledger = sample_ledger();
    ledger.entries.pop();
    ledger.entries.push(entry(
        "wore_00000000000000000000000000000004",
        "area.thera.unknown",
        "ember-hollow",
        "Ember Hollow",
        "A quiet hollow beyond the last bellward.",
    ));
    let error = error_text(validate_world_originalization_ledger(
        &ledger,
        &source_inventory(),
    ));
    assert!(error.contains("missing=[\"area.thera.voralian\"]"));
    assert!(error.contains("extra=[\"area.thera.unknown\"]"));
}

#[test]
fn rejects_duplicate_player_facing_names_case_insensitively() {
    let mut ledger = sample_ledger();
    ledger.entries[2].display_name = "galdmere".to_string();
    let error = error_text(validate_world_originalization_ledger(
        &ledger,
        &source_inventory(),
    ));
    assert!(error.contains("display_name (case-insensitive)"));
    assert!(error.contains("duplicate/colliding"));
}

#[test]
fn rejects_noncanonical_repeated_display_name_spaces() {
    let mut ledger = sample_ledger();
    ledger.entries[2].display_name = "Dawnward  Refuge".to_string();
    let error = error_text(validate_world_originalization_ledger(
        &ledger,
        &source_inventory(),
    ));
    assert!(error.contains("canonical single spaces"));
}

#[test]
fn rejects_legacy_names_across_case_and_slug_separators() {
    let mut ledger = sample_ledger();
    ledger.entries[2].canonical_slug = "tir_talath".to_string();
    let error = error_text(validate_world_originalization_ledger(
        &ledger,
        &source_inventory(),
    ));
    assert!(error.contains("canonical lowercase kebab-case"));

    ledger.entries[2].canonical_slug = "tir-talath".to_string();
    let error = error_text(validate_world_originalization_ledger(
        &ledger,
        &source_inventory(),
    ));
    assert!(error.contains("forbidden legacy proper noun `Tir-Talath`"));
}

#[test]
fn rejects_empty_and_non_opaque_identity() {
    let mut ledger = sample_ledger();
    ledger.entries[0].entry_id = "ashen-reach".to_string();
    let error = error_text(validate_world_originalization_ledger(
        &ledger,
        &source_inventory(),
    ));
    assert!(error.contains("opaque `wore_<32 lowercase hex>`"));

    ledger = sample_ledger();
    ledger.entries[0].lore.clear();
    let error = error_text(validate_world_originalization_ledger(
        &ledger,
        &source_inventory(),
    ));
    assert!(error.contains("entries[0].lore"));
}

#[test]
fn rejects_inventory_fingerprint_drift() {
    let mut ledger = sample_ledger();
    ledger.source_inventory_fingerprint = litd_hash::sha256_hex(b"different inventory");
    let error = error_text(validate_world_originalization_ledger(
        &ledger,
        &source_inventory(),
    ));
    assert!(error.contains("source inventory SHA-256 mismatch"));
}

#[test]
fn serde_rejects_unknown_ledger_and_entry_fields() {
    let mut json = serde_json::to_value(sample_ledger()).expect("fixture serializes");
    json.as_object_mut()
        .expect("ledger is an object")
        .insert("fallback_name".to_string(), serde_json::json!("legacy"));
    let error = serde_json::from_value::<WorldOriginalizationLedger>(json)
        .expect_err("closed schema must reject ledger unknown field");
    assert!(error.to_string().contains("unknown field `fallback_name`"));

    let mut json = serde_json::to_value(sample_ledger()).expect("fixture serializes");
    json["entries"][0]["legacy_name"] = serde_json::json!("smuggled");
    let error = serde_json::from_value::<WorldOriginalizationLedger>(json)
        .expect_err("closed schema must reject entry unknown field");
    assert!(error.to_string().contains("unknown field `legacy_name`"));
}
