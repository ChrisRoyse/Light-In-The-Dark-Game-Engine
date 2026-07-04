use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

use calyx_assay::{
    EstimatorKind, MiEstimate, TrustTag,
    store::{AssayCacheKey, AssayStore, AssaySubject},
};
use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::{AsterVault, VaultOptions};
use calyx_core::{
    AnchorKind, FixedClock, Input, Modality, Panel, SlotState, StructuredRecord, StructuredValue,
    VaultId,
};
use calyx_registry::{
    CapabilityGatePolicy, CapabilityGateThresholds, PanelCapabilityGateModalityProbes,
    PanelCapabilityGateProbeSet, PanelCapabilityGateSlotProbes, PanelTemplate, ProfileProbe,
    SwapController, apply_panel_capability_gates_with_probe_set, game_ability_default,
    game_economy_default, game_event_default, game_item_default, game_quest_default,
    game_terrain_default, game_unit_default, load_vault_panel_state, materialize_panel_template,
    persist_vault_panel_state,
};
use serde_json::json;

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

const ISSUE: u64 = 1_384;
const CREATED_AT: u64 = 1_384_000;

#[test]
fn issue1384_game_panel_capability_gates_fsv() {
    let root = fsv_root();
    reset_issue1384_path(&root);
    fs::create_dir_all(&root).expect("create issue1384 fsv root");

    let happy = happy_all_game_panels(&root.join("happy-all-game-panels"));
    let default_policy =
        edge_default_policy_parks_deterministic_game_slots(&root.join("edge-default-policy-parks"));
    let strict_redundancy =
        strict_redundancy_retires_real_duplicate_signals(&root.join("strict-redundancy-retire"));
    let missing_text_probes =
        edge_missing_text_probes_preserves_state(&root.join("edge-missing-text-probes"));
    let empty_policy = edge_empty_policy_fails_before_mutation(&root.join("edge-empty-policy"));
    let empty_probes =
        edge_empty_structured_probes_preserves_state(&root.join("edge-empty-structured-probes"));

    let readback = json!({
        "issue": ISSUE,
        "source_of_truth": "durable Aster Assay CF rows plus persisted vault panel/registry assets loaded back from disk after the gate action",
        "happy": happy,
        "strict_redundancy": strict_redundancy,
        "edges": {
            "default_policy_parks_deterministic_game_slots": default_policy,
            "missing_text_probes_preserves_state": missing_text_probes,
            "empty_policy_fails_before_mutation": empty_policy,
            "empty_structured_probes_preserves_state": empty_probes,
        },
    });
    let readback_path = root.join("issue1384-panel-capability-gate-readback.json");
    fs::write(
        &readback_path,
        serde_json::to_vec_pretty(&readback).expect("serialize readback"),
    )
    .expect("write issue1384 readback");

    assert_eq!(readback["happy"]["panels"].as_array().unwrap().len(), 7);
    for panel in readback["happy"]["panels"].as_array().unwrap() {
        assert_eq!(panel["ok"], true, "{}", panel["panel"]);
        assert_eq!(
            panel["before"]["state_counts"]["parked"], 0,
            "{}",
            panel["panel"]
        );
        assert_eq!(
            panel["before"]["state_counts"]["retired"], 0,
            "{}",
            panel["panel"]
        );
        assert_eq!(
            panel["run"]["decision_counts"]["admit"], panel["slot_count"],
            "{}",
            panel["panel"]
        );
        assert_eq!(
            panel["run"]["decision_counts"]["park"], 0,
            "{}",
            panel["panel"]
        );
        assert_eq!(
            panel["run"]["decision_counts"]["retire"], 0,
            "{}",
            panel["panel"]
        );
        assert_eq!(
            panel["after"]["state_counts"]["active"], panel["slot_count"],
            "{}",
            panel["panel"]
        );
        assert_eq!(
            panel["after"]["assay"]["loaded_store_rows"], panel["slot_count"],
            "{}",
            panel["panel"]
        );
        assert_eq!(
            panel["after"]["assay"]["cf_rows"], panel["slot_count"],
            "{}",
            panel["panel"]
        );
    }
    assert_eq!(readback["strict_redundancy"]["ok"], true);
    assert!(
        readback["strict_redundancy"]["run"]["decision_counts"]["retire"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert_eq!(
        readback["strict_redundancy"]["after"]["state_counts"]["retired"],
        readback["strict_redundancy"]["run"]["decision_counts"]["retire"]
    );
    assert_eq!(
        readback["edges"]["default_policy_parks_deterministic_game_slots"]["ok"],
        true
    );
    assert_eq!(
        readback["edges"]["default_policy_parks_deterministic_game_slots"]["run"]["decision_counts"]
            ["park"],
        readback["edges"]["default_policy_parks_deterministic_game_slots"]["slot_count"]
    );
    assert_eq!(
        readback["edges"]["missing_text_probes_preserves_state"]["error_code"],
        "CALYX_ASSAY_INSUFFICIENT_SAMPLES"
    );
    assert_state_preserved(&readback["edges"]["missing_text_probes_preserves_state"]);
    assert_eq!(
        readback["edges"]["empty_policy_fails_before_mutation"]["error_code"],
        "CALYX_ASSAY_LOW_SIGNAL"
    );
    assert_state_preserved(&readback["edges"]["empty_policy_fails_before_mutation"]);
    assert_eq!(
        readback["edges"]["empty_structured_probes_preserves_state"]["error_code"],
        "CALYX_ASSAY_INSUFFICIENT_SAMPLES"
    );
    assert_state_preserved(&readback["edges"]["empty_structured_probes_preserves_state"]);

    println!("ISSUE1384_FSV_ROOT={}", root.display());
    println!("ISSUE1384_READBACK={}", readback_path.display());
    println!("{}", serde_json::to_string_pretty(&readback).unwrap());
}

fn happy_all_game_panels(root: &Path) -> serde_json::Value {
    let panels = game_panel_fixtures()
        .iter()
        .map(|fixture| {
            run_gate_case(
                &root.join(fixture.name),
                fixture,
                CapabilityGatePolicy::structured_game_panel(),
                permissive_thresholds(),
                ProbeSetMode::Complete,
                Some(0.24),
            )
        })
        .collect::<Vec<_>>();
    json!({ "panels": panels })
}

fn edge_default_policy_parks_deterministic_game_slots(root: &Path) -> serde_json::Value {
    let fixture = fixture_by_name("game-unit-default");
    run_gate_case(
        root,
        &fixture,
        CapabilityGatePolicy::default(),
        permissive_thresholds(),
        ProbeSetMode::Complete,
        Some(0.24),
    )
}

fn strict_redundancy_retires_real_duplicate_signals(root: &Path) -> serde_json::Value {
    let fixture = fixture_by_name("game-quest-default");
    run_gate_case(
        root,
        &fixture,
        CapabilityGatePolicy::structured_game_panel(),
        CapabilityGateThresholds {
            min_signal_bits: 0.05,
            max_pairwise_corr: 0.0,
        },
        ProbeSetMode::Complete,
        Some(0.24),
    )
}

fn edge_missing_text_probes_preserves_state(root: &Path) -> serde_json::Value {
    let fixture = fixture_by_name("game-quest-default");
    run_gate_case(
        root,
        &fixture,
        CapabilityGatePolicy::structured_game_panel(),
        permissive_thresholds(),
        ProbeSetMode::MissingText,
        Some(0.24),
    )
}

fn edge_empty_policy_fails_before_mutation(root: &Path) -> serde_json::Value {
    let fixture = fixture_by_name("game-unit-default");
    run_gate_case(
        root,
        &fixture,
        CapabilityGatePolicy {
            allow_learned_encoder: false,
            allow_deterministic_content_feature: false,
            allow_algorithmic: false,
        },
        permissive_thresholds(),
        ProbeSetMode::Complete,
        Some(0.24),
    )
}

fn edge_empty_structured_probes_preserves_state(root: &Path) -> serde_json::Value {
    let fixture = fixture_by_name("game-unit-default");
    run_gate_case(
        root,
        &fixture,
        CapabilityGatePolicy::structured_game_panel(),
        permissive_thresholds(),
        ProbeSetMode::EmptyStructured,
        Some(0.24),
    )
}

#[derive(Clone, Copy)]
enum ProbeSetMode {
    Complete,
    MissingText,
    EmptyStructured,
}

fn run_gate_case(
    root: &Path,
    fixture: &GamePanelFixture,
    policy: CapabilityGatePolicy,
    thresholds: CapabilityGateThresholds,
    probe_mode: ProbeSetMode,
    assay_bits: Option<f32>,
) -> serde_json::Value {
    reset_issue1384_path(root);
    fs::create_dir_all(root).expect("create gate case root");
    let vault_dir = root.join("vault");
    let materialized = materialize_panel_template(&(fixture.template)(), CREATED_AT)
        .expect("materialize game panel");
    assert!(
        materialized.inactive_unmaterialized_slots.is_empty(),
        "{} has inactive materialized slots",
        fixture.name
    );
    let vault = create_vault(&vault_dir, &materialized.panel);
    let before_write =
        persist_vault_panel_state(&vault_dir, &materialized.panel, &materialized.registry)
            .expect("persist initial panel");

    let loaded_before = load_vault_panel_state(&vault_dir).expect("load initial panel state");
    let records = (fixture.records)();
    let probe_set = probe_set_for_panel(&loaded_before.panel, &records, probe_mode);
    let cache_key = assay_cache_key(loaded_before.panel.version);
    let mut store = AssayStore::default();
    if let Some(bits) = assay_bits {
        populate_assay_store(&mut store, &loaded_before.panel, cache_key.clone(), bits);
        let persisted_rows = store.persist_to_vault(&vault).expect("persist assay rows");
        assert_eq!(persisted_rows, loaded_before.panel.slots.len());
    }
    let loaded_assay = AssayStore::load_from_vault(&vault).expect("load assay rows");
    let before = state_readback(&vault, &loaded_before.panel, &loaded_assay);

    let mut controller = SwapController::new(loaded_before.panel.clone());
    let result = apply_panel_capability_gates_with_probe_set(
        &mut controller,
        &loaded_before.registry,
        &probe_set,
        &loaded_assay,
        &cache_key,
        thresholds,
        policy,
        CREATED_AT + 10,
    );

    let after_write =
        persist_vault_panel_state(&vault_dir, controller.panel(), &loaded_before.registry)
            .expect("persist post-action panel");
    let loaded_after = load_vault_panel_state(&vault_dir).expect("load post-action panel state");
    let loaded_assay_after = AssayStore::load_from_vault(&vault).expect("reload assay rows");
    let after = state_readback(&vault, &loaded_after.panel, &loaded_assay_after);

    match result {
        Ok(run) => json!({
            "panel": fixture.name,
            "ok": true,
            "slot_count": loaded_before.panel.slots.len(),
            "policy": policy,
            "thresholds": thresholds,
            "before_write": panel_write_json(&before_write),
            "after_write": panel_write_json(&after_write),
            "before": before,
            "after": after,
            "run": run_summary_json(&run),
        }),
        Err(error) => json!({
            "panel": fixture.name,
            "ok": false,
            "slot_count": loaded_before.panel.slots.len(),
            "policy": policy,
            "thresholds": thresholds,
            "before_write": panel_write_json(&before_write),
            "after_write": panel_write_json(&after_write),
            "before": before,
            "after": after,
            "error_code": error.code,
            "error_message": error.message,
            "error_remediation": error.remediation,
        }),
    }
}

fn run_summary_json(run: &calyx_registry::PanelCapabilityGateRun) -> serde_json::Value {
    json!({
        "panel_version": run.panel_version,
        "decision_counts": run.decision_counts,
        "outcomes": run.outcomes.iter().map(|outcome| json!({
            "slot_id": outcome.slot_id.to_string(),
            "lens_id": outcome.lens_id.to_string(),
            "decision": outcome.decision,
            "state": format!("{:?}", outcome.state),
            "panel_version": outcome.panel_version,
            "reason": &outcome.reason,
        })).collect::<Vec<_>>(),
        "evaluations": run.evaluations.iter().map(|evaluation| json!({
            "lens_id": evaluation.lens_id.to_string(),
            "decision": evaluation.decision,
            "signal_bits": evaluation.signal_bits,
            "signal_grounded": evaluation.signal_grounded,
            "max_pairwise_corr": evaluation.max_pairwise_corr,
            "signal_kind": evaluation.card.signal_kind.as_str(),
            "low_spread": evaluation.card.low_spread,
            "reason": &evaluation.reason,
        })).collect::<Vec<_>>(),
    })
}

fn state_readback(
    vault: &AsterVault<FixedClock>,
    panel: &Panel,
    assay: &AssayStore,
) -> serde_json::Value {
    let snapshot = vault.latest_seq();
    let assay_cf_rows = vault
        .scan_cf_at(snapshot, ColumnFamily::Assay)
        .expect("scan assay cf")
        .len();
    let rows = assay.rows();
    json!({
        "latest_seq": snapshot,
        "state_counts": state_counts_json(panel),
        "slot_states": panel.slots.iter().map(|slot| json!({
            "slot_id": slot.slot_id.to_string(),
            "slot_key": slot.slot_key.key(),
            "lens_id": slot.lens_id.to_string(),
            "state": format!("{:?}", slot.state),
            "modality": format!("{:?}", slot.modality),
        })).collect::<Vec<_>>(),
        "assay": {
            "cf_rows": assay_cf_rows,
            "loaded_store_rows": rows.len(),
            "loaded_rows": rows.iter().map(|row| json!({
                "subject": format!("{:?}", row.subject),
                "bits": row.estimate.bits,
                "ci_low": row.estimate.ci_low,
                "ci_high": row.estimate.ci_high,
                "written_at_seq": row.written_at_seq,
                "provenance": &row.provenance,
            })).collect::<Vec<_>>(),
        },
    })
}

fn state_counts_json(panel: &Panel) -> serde_json::Value {
    let active = panel
        .slots
        .iter()
        .filter(|slot| slot.state == SlotState::Active)
        .count();
    let parked = panel
        .slots
        .iter()
        .filter(|slot| slot.state == SlotState::Parked)
        .count();
    let retired = panel
        .slots
        .iter()
        .filter(|slot| slot.state == SlotState::Retired)
        .count();
    json!({
        "total": panel.slots.len(),
        "active": active,
        "parked": parked,
        "retired": retired,
        "panel_version": panel.version,
    })
}

fn panel_write_json(write: &calyx_registry::VaultPanelWrite) -> serde_json::Value {
    json!({
        "manifest_seq": write.manifest_seq,
        "durable_seq": write.durable_seq,
        "panel_ref": {
            "logical_path": &write.panel_ref.logical_path,
            "blake3_hex": &write.panel_ref.blake3_hex,
        },
        "registry_ref": {
            "logical_path": &write.registry_ref.logical_path,
            "blake3_hex": &write.registry_ref.blake3_hex,
        },
    })
}

fn assert_state_preserved(edge: &serde_json::Value) {
    assert_eq!(edge["ok"], false);
    assert_eq!(
        edge["before"]["state_counts"],
        edge["after"]["state_counts"]
    );
    assert_eq!(edge["before"]["slot_states"], edge["after"]["slot_states"]);
    assert_eq!(
        edge["before"]["assay"]["loaded_store_rows"],
        edge["after"]["assay"]["loaded_store_rows"]
    );
    assert_eq!(
        edge["before"]["assay"]["cf_rows"],
        edge["after"]["assay"]["cf_rows"]
    );
}

fn permissive_thresholds() -> CapabilityGateThresholds {
    CapabilityGateThresholds {
        min_signal_bits: 0.05,
        max_pairwise_corr: 1.0,
    }
}

fn populate_assay_store(
    store: &mut AssayStore,
    panel: &Panel,
    cache_key: AssayCacheKey,
    bits: f32,
) {
    for slot in &panel.slots {
        store.put(
            cache_key.clone(),
            AssaySubject::Lens { slot: slot.slot_id },
            MiEstimate::new(
                bits,
                bits - 0.03,
                bits + 0.03,
                128,
                EstimatorKind::Ksg,
                TrustTag::Trusted,
            ),
            format!("issue1384-fsv {}", slot.slot_key.key()),
            CREATED_AT + u64::from(slot.slot_id.get()),
        );
    }
}

fn probe_set_for_panel(
    panel: &Panel,
    records: &[StructuredRecord],
    mode: ProbeSetMode,
) -> PanelCapabilityGateProbeSet {
    let structured_probes = match mode {
        ProbeSetMode::EmptyStructured => Vec::new(),
        ProbeSetMode::Complete | ProbeSetMode::MissingText => records
            .iter()
            .enumerate()
            .map(|(idx, record)| {
                ProfileProbe::labeled(
                    record.to_input().expect("structured probe input"),
                    format!("structured-{idx}"),
                )
            })
            .collect(),
    };
    let mut modalities = vec![PanelCapabilityGateModalityProbes {
        modality: Modality::Structured,
        probes: structured_probes,
    }];
    if matches!(mode, ProbeSetMode::Complete | ProbeSetMode::EmptyStructured) {
        modalities.push(PanelCapabilityGateModalityProbes {
            modality: Modality::Text,
            probes: text_probes(),
        });
    }
    let slot_probes = panel
        .slots
        .iter()
        .filter_map(temporal_slot_probes)
        .collect::<Vec<_>>();
    PanelCapabilityGateProbeSet::with_slot_probes(modalities, slot_probes)
}

fn text_probes() -> Vec<ProfileProbe> {
    [
        ("gate signal fire rises over dawn keep", "quest-title"),
        ("venom truce opens trade with wary allies", "dialogue"),
        ("hidden archive choice reveals lore reward", "lore"),
        ("repeatable bounty timer sends combat patrol", "bounty"),
    ]
    .into_iter()
    .map(|(text, label)| {
        ProfileProbe::labeled(Input::new(Modality::Text, text.as_bytes().to_vec()), label)
    })
    .collect()
}

fn temporal_slot_probes(slot: &calyx_core::Slot) -> Option<PanelCapabilityGateSlotProbes> {
    if !slot.retrieval_only || !slot.excluded_from_dedup {
        return None;
    }
    let key = slot.slot_key.key();
    let probes = if key == "E2_recency" || key.ends_with(".temporal_recency") {
        timestamp_probes("E2")
    } else if key == "E3_periodic" || key.ends_with(".temporal_periodic") {
        timestamp_probes("E3")
    } else if key == "E4_positional" || key.ends_with(".temporal_position") {
        position_probes()
    } else {
        return None;
    };
    Some(PanelCapabilityGateSlotProbes {
        slot_key: key.to_string(),
        probes,
    })
}

fn timestamp_probes(prefix: &str) -> Vec<ProfileProbe> {
    [
        CREATED_AT as i64,
        CREATED_AT as i64 - 6 * 3_600,
        CREATED_AT as i64 - 2 * 86_400,
        CREATED_AT as i64 - 5 * 86_400,
    ]
    .into_iter()
    .enumerate()
    .map(|(idx, timestamp)| {
        ProfileProbe::labeled(
            Input::new(Modality::Structured, timestamp.to_le_bytes().to_vec()),
            format!("{prefix}-timestamp-{idx}"),
        )
    })
    .collect()
}

fn position_probes() -> Vec<ProfileProbe> {
    [(0_u64, 3_u64), (1, 3), (2, 3), (3, 3)]
        .into_iter()
        .enumerate()
        .map(|(idx, (position, total))| {
            let mut bytes = Vec::with_capacity(16);
            bytes.extend_from_slice(&position.to_le_bytes());
            bytes.extend_from_slice(&total.to_le_bytes());
            ProfileProbe::labeled(
                Input::new(Modality::Structured, bytes),
                format!("E4-position-{idx}"),
            )
        })
        .collect()
}

#[derive(Clone, Copy)]
struct GamePanelFixture {
    name: &'static str,
    template: fn() -> PanelTemplate,
    records: fn() -> Vec<StructuredRecord>,
}

fn game_panel_fixtures() -> Vec<GamePanelFixture> {
    vec![
        GamePanelFixture {
            name: "game-unit-default",
            template: game_unit_default,
            records: unit_records,
        },
        GamePanelFixture {
            name: "game-item-default",
            template: game_item_default,
            records: item_records,
        },
        GamePanelFixture {
            name: "game-ability-default",
            template: game_ability_default,
            records: ability_records,
        },
        GamePanelFixture {
            name: "game-terrain-default",
            template: game_terrain_default,
            records: terrain_records,
        },
        GamePanelFixture {
            name: "game-event-default",
            template: game_event_default,
            records: event_records,
        },
        GamePanelFixture {
            name: "game-quest-default",
            template: game_quest_default,
            records: quest_records,
        },
        GamePanelFixture {
            name: "game-economy-default",
            template: game_economy_default,
            records: economy_records,
        },
    ]
}

fn fixture_by_name(name: &str) -> GamePanelFixture {
    game_panel_fixtures()
        .into_iter()
        .find(|fixture| fixture.name == name)
        .expect("fixture by name")
}

fn unit_records() -> Vec<StructuredRecord> {
    vec![
        unit_record(
            "unit_worker_01",
            "faction_dawn",
            "worker",
            "tier1",
            80,
            8,
            2,
            5.5,
            1,
            false,
            "worker|support",
            1_384_010,
        ),
        unit_record(
            "unit_archer_02",
            "faction_dusk",
            "ranged",
            "tier2",
            140,
            32,
            7,
            6.5,
            2,
            false,
            "ranged|support",
            1_384_020,
        ),
        unit_record(
            "unit_drake_03",
            "faction_ember",
            "siege",
            "tier3",
            320,
            75,
            18,
            4.2,
            5,
            true,
            "siege|air",
            1_384_030,
        ),
        unit_record(
            "unit_hero_04",
            "faction_void",
            "hero",
            "hero",
            900,
            140,
            35,
            7.0,
            7,
            false,
            "hero|frontline",
            1_384_040,
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn unit_record(
    unit_id: &str,
    faction_id: &str,
    unit_type: &str,
    tech_tier: &str,
    hit_points: u64,
    attack_damage: u64,
    armor: u64,
    move_speed: f64,
    supply_cost: u64,
    is_flying: bool,
    role_tags: &str,
    spawn_time: i64,
) -> StructuredRecord {
    StructuredRecord::new(
        "gameplay.unit",
        BTreeMap::from([
            text("unit_id", unit_id),
            text("faction_id", faction_id),
            text("unit_type", unit_type),
            text("tech_tier", tech_tier),
            u64v("hit_points", hit_points),
            u64v("attack_damage", attack_damage),
            u64v("armor", armor),
            f64v("move_speed", move_speed),
            u64v("supply_cost", supply_cost),
            boolv("is_flying", is_flying),
            text("role_tags", role_tags),
            i64v("spawn_time", spawn_time),
        ]),
    )
    .unwrap()
}

fn item_records() -> Vec<StructuredRecord> {
    vec![
        item_record(
            "item_sun_blade",
            "set_solar",
            "weapon",
            "rare",
            "main_hand",
            12,
            250,
            1,
            3.0,
            42,
            5,
            false,
            "weapon|fire|crafted",
            1_384_110,
        ),
        item_record(
            "item_ice_mail",
            "set_frost",
            "armor",
            "epic",
            "chest",
            38,
            1200,
            1,
            18.0,
            5,
            145,
            false,
            "armor|ice|crafted",
            1_384_120,
        ),
        item_record(
            "item_moon_herb",
            "set_alchemy",
            "consumable",
            "common",
            "consumable",
            3,
            15,
            20,
            0.2,
            0,
            0,
            true,
            "consumable|alchemy|healing",
            1_384_130,
        ),
        item_record(
            "item_trade_ore",
            "set_crafting",
            "material",
            "uncommon",
            "none",
            8,
            40,
            99,
            1.5,
            0,
            0,
            true,
            "material|crafting|trade",
            1_384_140,
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn item_record(
    item_id: &str,
    set_id: &str,
    item_type: &str,
    rarity: &str,
    equip_slot: &str,
    item_level: u64,
    sell_value: u64,
    max_stack: u64,
    weight: f64,
    attack_power: u64,
    defense: u64,
    stackable: bool,
    tags: &str,
    acquired_time: i64,
) -> StructuredRecord {
    StructuredRecord::new(
        "gameplay.item",
        BTreeMap::from([
            text("item_id", item_id),
            text("set_id", set_id),
            text("item_type", item_type),
            text("rarity", rarity),
            text("equip_slot", equip_slot),
            u64v("item_level", item_level),
            u64v("sell_value", sell_value),
            u64v("max_stack", max_stack),
            f64v("weight", weight),
            u64v("attack_power", attack_power),
            u64v("defense", defense),
            boolv("stackable", stackable),
            text("tags", tags),
            i64v("acquired_time", acquired_time),
        ]),
    )
    .unwrap()
}

fn ability_records() -> Vec<StructuredRecord> {
    vec![
        ability_record(
            "ability_flame_lance",
            "unit_pyromancer",
            "effect_burn",
            "fire",
            "enemy",
            "projectile",
            "skill",
            180,
            8.0,
            1.2,
            24.0,
            2.5,
            35,
            true,
            "damage|projectile|aoe|debuff",
            1_384_210,
        ),
        ability_record(
            "ability_guardian_aura",
            "unit_guardian",
            "effect_shield",
            "holy",
            "ally",
            "aura",
            "elite",
            0,
            18.0,
            0.5,
            12.0,
            8.0,
            50,
            false,
            "healing|shielding|aoe|buff",
            1_384_220,
        ),
        ability_record(
            "ability_shadow_step",
            "unit_assassin",
            "effect_dash",
            "shadow",
            "self",
            "instant",
            "basic",
            60,
            4.0,
            0.1,
            18.0,
            0.0,
            20,
            false,
            "movement|interrupt|buff",
            1_384_230,
        ),
        ability_record(
            "ability_storm_call",
            "unit_tempest",
            "effect_storm",
            "lightning",
            "area",
            "channel",
            "ultimate",
            650,
            90.0,
            3.5,
            60.0,
            12.0,
            180,
            true,
            "damage|aoe|ultimate|channeled",
            1_384_240,
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn ability_record(
    ability_id: &str,
    caster_archetype_id: &str,
    effect_id: &str,
    school: &str,
    target_type: &str,
    delivery_type: &str,
    ability_tier: &str,
    damage: u64,
    cooldown: f64,
    cast_time: f64,
    range: f64,
    radius: f64,
    resource_cost: u64,
    requires_line_of_sight: bool,
    tags: &str,
    activated_time: i64,
) -> StructuredRecord {
    StructuredRecord::new(
        "gameplay.ability",
        BTreeMap::from([
            text("ability_id", ability_id),
            text("caster_archetype_id", caster_archetype_id),
            text("effect_id", effect_id),
            text("school", school),
            text("target_type", target_type),
            text("delivery_type", delivery_type),
            text("ability_tier", ability_tier),
            u64v("damage", damage),
            f64v("cooldown", cooldown),
            f64v("cast_time", cast_time),
            f64v("range", range),
            f64v("radius", radius),
            u64v("resource_cost", resource_cost),
            boolv("requires_line_of_sight", requires_line_of_sight),
            text("tags", tags),
            i64v("activated_time", activated_time),
        ]),
    )
    .unwrap()
}

fn terrain_records() -> Vec<StructuredRecord> {
    vec![
        terrain_record(
            "tile_forest_hill",
            "chunk_north",
            "doodad_oak",
            "prefab_tree_oak",
            "forest",
            "forest",
            "difficult",
            "soil",
            18.0,
            12.0,
            4.0,
            0.6,
            0.35,
            0.7,
            false,
            "walkable|cover|resource|forest|doodad",
            1_384_310,
        ),
        terrain_record(
            "tile_lava_cliff",
            "chunk_volcano",
            "doodad_obsidian",
            "prefab_rock_spire",
            "mountain",
            "lava",
            "hazard",
            "stone",
            42.0,
            40.0,
            80.0,
            0.2,
            0.1,
            0.0,
            true,
            "blocked|hazard|high_ground|doodad|destructible",
            1_384_320,
        ),
        terrain_record(
            "tile_delta_bridge",
            "chunk_delta",
            "doodad_bridge",
            "prefab_bridge_wood",
            "water",
            "bridge",
            "walkable",
            "wood",
            2.0,
            3.0,
            1.5,
            0.1,
            0.55,
            0.9,
            false,
            "walkable|road|water|low_ground",
            1_384_330,
        ),
        terrain_record(
            "tile_desert_spawn",
            "chunk_south",
            "doodad_ruin",
            "prefab_ruin_gate",
            "desert",
            "ruin",
            "buildable",
            "sand",
            6.0,
            8.0,
            2.0,
            0.35,
            0.2,
            0.1,
            false,
            "buildable|spawn|cover|walkable",
            1_384_340,
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn terrain_record(
    tile_id: &str,
    chunk_id: &str,
    doodad_id: &str,
    prefab_id: &str,
    biome: &str,
    terrain_type: &str,
    pathing_class: &str,
    surface_material: &str,
    height: f64,
    slope: f64,
    traversal_cost: f64,
    cover_value: f64,
    resource_density: f64,
    moisture: f64,
    blocks_movement: bool,
    tags: &str,
    updated_time: i64,
) -> StructuredRecord {
    StructuredRecord::new(
        "gameplay.terrain",
        BTreeMap::from([
            text("tile_id", tile_id),
            text("chunk_id", chunk_id),
            text("doodad_id", doodad_id),
            text("prefab_id", prefab_id),
            text("biome", biome),
            text("terrain_type", terrain_type),
            text("pathing_class", pathing_class),
            text("surface_material", surface_material),
            f64v("height", height),
            f64v("slope", slope),
            f64v("traversal_cost", traversal_cost),
            f64v("cover_value", cover_value),
            f64v("resource_density", resource_density),
            f64v("moisture", moisture),
            boolv("blocks_movement", blocks_movement),
            text("tags", tags),
            i64v("updated_time", updated_time),
        ]),
    )
    .unwrap()
}

fn event_records() -> Vec<StructuredRecord> {
    vec![
        event_record(
            "event_unit_death_reward",
            "trigger_boss_reward",
            "unit_boss_ember",
            "action_grant_sun_blade",
            "unit_death",
            "threshold",
            "grant_item",
            "encounter",
            80.0,
            30_000.0,
            3.0,
            2.0,
            500.0,
            0.95,
            true,
            "combat|quest|one_shot|balance",
            1_384_410,
        ),
        event_record(
            "event_zone_timer_spawn",
            "trigger_wave_timer",
            "zone_north_gate",
            "action_spawn_wave",
            "timer",
            "composite",
            "spawn",
            "zone",
            45.0,
            120_000.0,
            2.0,
            1.0,
            5_000.0,
            1.0,
            false,
            "spawn|timer|zone|ai",
            1_384_420,
        ),
        event_record(
            "event_vendor_refresh",
            "trigger_daily_market",
            "vendor_mira",
            "action_set_trade_flag",
            "resource_change",
            "always",
            "set_flag",
            "global",
            15.0,
            600_000.0,
            1.0,
            3.0,
            10_000.0,
            0.75,
            true,
            "economy|ui|network|debug",
            1_384_430,
        ),
        event_record(
            "event_quest_started",
            "trigger_inventory_key",
            "player_main",
            "action_start_quest",
            "quest_update",
            "inventory",
            "start_quest",
            "player",
            55.0,
            5_000.0,
            4.0,
            2.0,
            100.0,
            0.85,
            false,
            "quest|editor|balance|one_shot",
            1_384_440,
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn event_record(
    event_id: &str,
    trigger_id: &str,
    subject_id: &str,
    action_id: &str,
    event_type: &str,
    condition_type: &str,
    action_type: &str,
    scope: &str,
    priority: f64,
    cooldown_ms: f64,
    condition_count: f64,
    action_count: f64,
    delay_ms: f64,
    success_probability: f64,
    requires_authority: bool,
    tags: &str,
    event_time: i64,
) -> StructuredRecord {
    StructuredRecord::new(
        "gameplay.event",
        BTreeMap::from([
            text("event_id", event_id),
            text("trigger_id", trigger_id),
            text("subject_id", subject_id),
            text("action_id", action_id),
            text("event_type", event_type),
            text("condition_type", condition_type),
            text("action_type", action_type),
            text("scope", scope),
            f64v("priority", priority),
            f64v("cooldown_ms", cooldown_ms),
            f64v("condition_count", condition_count),
            f64v("action_count", action_count),
            f64v("delay_ms", delay_ms),
            f64v("success_probability", success_probability),
            boolv("requires_authority", requires_authority),
            text("tags", tags),
            i64v("event_time", event_time),
        ]),
    )
    .unwrap()
}

fn quest_records() -> Vec<StructuredRecord> {
    vec![
        quest_record(
            "quest_gate_signal",
            "quest_gate_signal",
            "faction_dawnward",
            "dlg_gate_intro",
            "dlg_gate_intro",
            "Open the Gate",
            "The gate opens when the signal fire rises",
            "quest",
            "active",
            "friendly",
            "quest_giver",
            2.0,
            2.0,
            3.0,
            2.0,
            25.0,
            true,
            true,
            "main|faction|dialogue|exploration|diplomacy",
            1_384_510,
        ),
        quest_record(
            "dlg_venom_truce",
            "quest_venom_truce",
            "faction_venom_circle",
            "dlg_venom_truce",
            "faction_venom_circle",
            "Venom Truce",
            "Choose mercy and the Venom Circle opens trade",
            "dialogue",
            "offered",
            "wary",
            "antagonist",
            1.0,
            3.0,
            5.0,
            4.0,
            -20.0,
            true,
            false,
            "side|faction|dialogue|economy|betrayal",
            1_384_520,
        ),
        quest_record(
            "char_lore_keeper",
            "quest_archive_key",
            "faction_archive",
            "dlg_lore_keeper",
            "char_lore_keeper",
            "Archive Key",
            "Hidden lore rewards patient explorers",
            "character",
            "completed",
            "allied",
            "companion",
            4.0,
            1.0,
            12.0,
            6.0,
            60.0,
            true,
            false,
            "lore|hidden|exploration|romance",
            1_384_530,
        ),
        quest_record(
            "quest_patrol_bounty",
            "quest_patrol_bounty",
            "faction_watch",
            "dlg_bounty_board",
            "quest_patrol_bounty",
            "Patrol Bounty",
            "Repeatable combat patrol pays a timed reward",
            "objective",
            "repeatable",
            "neutral",
            "narrator",
            6.0,
            4.0,
            2.0,
            1.0,
            5.0,
            false,
            false,
            "combat|timed|repeatable|side",
            1_384_540,
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn quest_record(
    entity_id: &str,
    quest_id: &str,
    faction_id: &str,
    dialogue_id: &str,
    primary_ref: &str,
    title: &str,
    dialogue_line: &str,
    story_entity_type: &str,
    quest_stage: &str,
    faction_standing: &str,
    dialogue_role: &str,
    objective_count: f64,
    reward_count: f64,
    dialogue_node_count: f64,
    choice_count: f64,
    reputation_delta: f64,
    has_branching: bool,
    is_main_arc: bool,
    story_tags: &str,
    updated_time: i64,
) -> StructuredRecord {
    StructuredRecord::new(
        "gameplay.story",
        BTreeMap::from([
            text("entity_id", entity_id),
            text("quest_id", quest_id),
            text("faction_id", faction_id),
            text("dialogue_id", dialogue_id),
            text("primary_ref", primary_ref),
            text("title", title),
            text("dialogue_line", dialogue_line),
            text("story_entity_type", story_entity_type),
            text("quest_stage", quest_stage),
            text("faction_standing", faction_standing),
            text("dialogue_role", dialogue_role),
            f64v("objective_count", objective_count),
            f64v("reward_count", reward_count),
            f64v("dialogue_node_count", dialogue_node_count),
            f64v("choice_count", choice_count),
            f64v("reputation_delta", reputation_delta),
            boolv("has_branching", has_branching),
            boolv("is_main_arc", is_main_arc),
            text("story_tags", story_tags),
            i64v("updated_time", updated_time),
        ]),
    )
    .unwrap()
}

fn economy_records() -> Vec<StructuredRecord> {
    vec![
        economy_record(
            "eco_boss_relic",
            "item_relic_sun",
            "lt_boss_frost",
            "boss_frost_titan",
            "gold",
            "loot_drop",
            "legendary",
            "enemy",
            "none",
            1_000.0,
            250.0,
            1_000.0,
            50_000.0,
            0.025,
            25.0,
            1.0,
            86_400.0,
            0.0,
            true,
            false,
            true,
            "loot|reward|equipment|rare|player_bound|economy",
            1_384_610,
        ),
        economy_record(
            "eco_vendor_potion",
            "item_healing_potion",
            "lt_vendor_basic",
            "vendor_mira",
            "gold",
            "vendor_price",
            "common",
            "vendor",
            "vendor",
            250_000.0,
            10_000.0,
            250_000.0,
            75.0,
            1.0,
            5_000.0,
            25_000.0,
            3_600.0,
            604_800.0,
            false,
            true,
            false,
            "vendor|sink|consumable|economy|trade",
            1_384_620,
        ),
        economy_record(
            "eco_quest_gem",
            "item_starlit_gem",
            "lt_quest_rewards",
            "quest_archive_key",
            "gems",
            "quest_reward",
            "epic",
            "quest",
            "event_shop",
            500_000.0,
            100_000.0,
            500_000.0,
            1_500.0,
            0.75,
            250.0,
            50_000.0,
            7_200.0,
            1_209_600.0,
            true,
            false,
            false,
            "quest|reward|rare|economy|event",
            1_384_630,
        ),
        economy_record(
            "eco_crafting_ingot",
            "item_sun_ingot",
            "lt_crafting_costs",
            "forge_solar",
            "ore",
            "crafting_cost",
            "rare",
            "crafting",
            "crafting",
            900_000.0,
            400_000.0,
            900_000.0,
            320.0,
            0.5,
            600.0,
            100_000.0,
            1_800.0,
            2_592_000.0,
            false,
            true,
            false,
            "crafting|sink|equipment|trade|economy",
            1_384_640,
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn economy_record(
    economy_id: &str,
    item_id: &str,
    loot_table_id: &str,
    source_id: &str,
    currency_id: &str,
    economy_entity_type: &str,
    rarity: &str,
    source_type: &str,
    sink_type: &str,
    quantity: f64,
    min_quantity: f64,
    max_quantity: f64,
    unit_value: f64,
    drop_rate: f64,
    drop_weight: f64,
    stock_limit: f64,
    respawn_seconds: f64,
    decay_half_life_seconds: f64,
    source_bound: bool,
    tradeable: bool,
    unique_drop: bool,
    economy_tags: &str,
    updated_time: i64,
) -> StructuredRecord {
    StructuredRecord::new(
        "gameplay.economy",
        BTreeMap::from([
            text("economy_id", economy_id),
            text("item_id", item_id),
            text("loot_table_id", loot_table_id),
            text("source_id", source_id),
            text("currency_id", currency_id),
            text("economy_entity_type", economy_entity_type),
            text("rarity", rarity),
            text("source_type", source_type),
            text("sink_type", sink_type),
            f64v("quantity", quantity),
            f64v("min_quantity", min_quantity),
            f64v("max_quantity", max_quantity),
            f64v("unit_value", unit_value),
            f64v("drop_rate", drop_rate),
            f64v("drop_weight", drop_weight),
            f64v("stock_limit", stock_limit),
            f64v("respawn_seconds", respawn_seconds),
            f64v("decay_half_life_seconds", decay_half_life_seconds),
            boolv("source_bound", source_bound),
            boolv("tradeable", tradeable),
            boolv("unique_drop", unique_drop),
            text("economy_tags", economy_tags),
            i64v("updated_time", updated_time),
        ]),
    )
    .unwrap()
}

fn text(name: &str, value: &str) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::Text(value.to_string()))
}

fn u64v(name: &str, value: u64) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::U64(value))
}

fn i64v(name: &str, value: i64) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::I64(value))
}

fn f64v(name: &str, value: f64) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::F64(value))
}

fn boolv(name: &str, value: bool) -> (String, StructuredValue) {
    (name.to_string(), StructuredValue::Bool(value))
}

fn create_vault(vault_dir: &Path, panel: &Panel) -> AsterVault<FixedClock> {
    reset_issue1384_path(vault_dir);
    AsterVault::new_durable_with_clock(
        vault_dir,
        vault_id(),
        b"issue1384-panel-capability-gate".to_vec(),
        VaultOptions {
            panel: Some(panel.clone()),
            ..VaultOptions::default()
        },
        FixedClock::new(CREATED_AT),
    )
    .expect("create durable vault")
}

fn assay_cache_key(panel_version: u32) -> AssayCacheKey {
    AssayCacheKey::scoped(
        panel_version,
        "issue1384-game-panel-gate",
        vault_id(),
        AnchorKind::Reward,
    )
}

fn vault_id() -> VaultId {
    "01ARZ3NDEKTSV4RRFFQ69G5FC4".parse().unwrap()
}

fn fsv_root() -> PathBuf {
    let base =
        calyx_fsv::fsv_root_or_else("CALYX_FSV_ROOT", || PathBuf::from("target").join("fsv"));
    base.join("issue1384_panel_capability_gate").join(format!(
        "{}-{}",
        process::id(),
        NEXT_DIR.fetch_add(1, Ordering::Relaxed)
    ))
}

fn reset_issue1384_path(path: &Path) {
    let inside_issue_tree = path.ancestors().any(|ancestor| {
        ancestor
            .file_name()
            .map(|name| name.to_string_lossy() == "issue1384_panel_capability_gate")
            .unwrap_or(false)
    });
    assert!(
        inside_issue_tree,
        "refusing to reset path outside issue1384 fsv tree: {}",
        path.display()
    );
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!(
            "failed to reset issue1384 fsv path {}: {error}",
            path.display()
        ),
    }
}
