//! Headless FSV for #882 combat → HUD → renderable damage-number coupling.
//!
//! Source of truth is a live `MatchRuntimeSession`: `SessionOrder::ApplyDamage`
//! mutates HP once and publishes exactly one HUD floating-text entry from
//! `DamageResult.amount_applied`. Rejected strikes (zero / missing / dead) leave
//! HUD and HP unchanged. The HUD set is then lowered through
//! `floating_text_damage_numbers` and the displayed amount is laid out over the
//! packaged embedded SDF atlas so the clamped text is a real `RuntimeTextPlan`.
//!
//! This harness does not open a window or sample GPU pixels.

use std::fs;

use litd_engine::fsv_artifacts::begin_issue_run;
use litd_engine::game_runtime::blueprint::{AuthoredUnit, MatchBlueprint};
use litd_engine::game_runtime::datasets::{RuntimeDatasetsManifest, lower_runtime_constants};
use litd_engine::game_runtime::groups::{OrderTargetKind, UnitCapability};
use litd_engine::game_runtime::hud::presentation::floating_text_damage_numbers;
use litd_engine::game_runtime::lowered::{
    EconomyRulesetAuthor, LoweredResourceKind, LoweredUnitEconomy, LoweredUpkeepTier,
};
use litd_engine::game_runtime::players::{PlayerController, PlayerSlot};
use litd_engine::game_runtime::victory::VictoryCondition;
use litd_engine::game_runtime::{MatchRuntimeSession, SessionOrder};
use litd_engine::math::{Mat4, Vec3, Vec4};
use litd_engine::render::runtime_font::build_runtime_font_atlas;
use litd_engine::render::runtime_text::{
    DamageNumber, FontAtlasCache, RuntimeTextOutcome, RuntimeTextScene, build_runtime_text_plan,
    verify_runtime_text_plan_integrity,
};
use litd_engine::render::ui::UiRenderSettings;
use serde_json::{Value, json};

const TICK_RATE: u32 = 4;
const GRID: u32 = 16;
const FIELD_UNIT: u32 = 10;
const STRUCTURE: u32 = 2;
const MISSING_UNIT: u32 = 999;
const EXPECTED_STRUCTURE_POS_MM: [i64; 3] = [12_000, 0, 13_000];
const CLAMPED_STRUCTURE_HP: &str = "3000";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue882_damage_number")?;

    let zero = edge_zero_damage()?;
    let overkill = edge_overkill_clamp()?;
    let missing_dead = edge_missing_and_dead()?;
    let quads = renderable_digit_quads(CLAMPED_STRUCTURE_HP)?;

    let all_checks = zero["after"]["matched"] == true
        && overkill["after"]["matched"] == true
        && missing_dead["after"]["matched"] == true
        && quads == CLAMPED_STRUCTURE_HP.len();
    assert!(all_checks, "combat damage-number FSV checks must hold");

    let report = json!({
        "schema": "litd.issue882.damage_number_fsv.v1",
        "issue": 882,
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "session": "MatchRuntimeSession::apply(SessionOrder::ApplyDamage)",
            "hud": "session.hud().floating integer tags",
            "presentation": "floating_text_damage_numbers",
            "plan": "build_runtime_text_plan over embedded Ubuntu-Light digits",
            "manual_gate": "Read this report from disk. Zero/missing/dead must keep hud_count=0 (dead repeat stays 1). Overkill must display amount_applied=3000 at [12000,0,13000], never u32::MAX."
        },
        "pixel_fsv": "DEFERRED-FSV: headless state/plan only; exact-HWND Synapse pixels are not claimed",
        "edge_cases": [zero, overkill, missing_dead],
        "clamped_amount_plan": {
            "text": CLAMPED_STRUCTURE_HP,
            "quad_count": quads,
            "matched": quads == CLAMPED_STRUCTURE_HP.len()
        },
        "verdict": { "all_checks_passed": all_checks }
    });

    let readback = run.write_report(&report)?;
    let disk: Value = serde_json::from_slice(&fs::read(&readback.path)?)?;
    assert_eq!(disk["schema"], "litd.issue882.damage_number_fsv.v1");
    assert_eq!(disk["verdict"]["all_checks_passed"], true);
    assert_eq!(disk["edge_cases"][0]["after"]["hud_count"], 0);
    assert_eq!(disk["edge_cases"][1]["after"]["text"], CLAMPED_STRUCTURE_HP);
    assert_eq!(disk["edge_cases"][2]["after"]["hud_count"], 1);
    assert_eq!(disk["clamped_amount_plan"]["quad_count"], quads as u64);

    println!(
        "ISSUE882_DAMAGE_NUMBER_FSV verdict={} report={} report_sha256={} quads={}",
        all_checks,
        readback.path.display(),
        readback.sha256,
        quads
    );
    Ok(())
}

fn edge_zero_damage() -> Result<Value, Box<dyn std::error::Error>> {
    let mut session = session()?;
    let before = snapshot(&session, FIELD_UNIT);
    print_before("zero_damage", &before);
    let err = apply_err(&mut session, FIELD_UNIT, 0)?;
    let after = snapshot(&session, FIELD_UNIT);
    let matched = after.hp == before.hp && after.hud_count == 0 && after.texts.is_empty();
    print_after("zero_damage", &after, Some(&err), matched);
    Ok(json!({
        "case": "zero_damage",
        "before": before.to_json(),
        "order": { "target": FIELD_UNIT, "amount_milli": 0 },
        "after": {
            "rejected": true,
            "error_code": err.code,
            "error": err.message,
            "hp": after.hp,
            "hud_count": after.hud_count,
            "texts": after.texts,
            "dto_texts": after.dto_texts,
            "matched": matched
        }
    }))
}

fn edge_overkill_clamp() -> Result<Value, Box<dyn std::error::Error>> {
    let mut session = session()?;
    let before = snapshot(&session, STRUCTURE);
    print_before("overkill_clamp", &before);
    session
        .apply(SessionOrder::ApplyDamage {
            target: STRUCTURE,
            amount_milli: u32::MAX,
        })
        .expect("overkill must apply clamped damage");
    let after = snapshot(&session, STRUCTURE);
    let entry = session
        .hud()
        .floating
        .text(0)
        .expect("overkill must spawn one number");
    let matched = after.hp == Some(0)
        && after.hud_count == 1
        && after.texts == vec![CLAMPED_STRUCTURE_HP.to_string()]
        && after.dto_texts == vec![CLAMPED_STRUCTURE_HP.to_string()]
        && entry.position_mm == EXPECTED_STRUCTURE_POS_MM
        && entry.text != u32::MAX.to_string();
    print_after("overkill_clamp", &after, None, matched);
    println!(
        "ISSUE882_AFTER overkill_clamp text={} position_mm={:?} requested={}",
        entry.text,
        entry.position_mm,
        u32::MAX
    );
    Ok(json!({
        "case": "overkill_clamp",
        "before": before.to_json(),
        "order": { "target": STRUCTURE, "amount_milli": u32::MAX },
        "after": {
            "hp": after.hp,
            "hud_count": after.hud_count,
            "text": entry.text,
            "position_mm": entry.position_mm,
            "dto_texts": after.dto_texts,
            "displayed_requested_amount": entry.text == u32::MAX.to_string(),
            "matched": matched
        }
    }))
}

fn edge_missing_and_dead() -> Result<Value, Box<dyn std::error::Error>> {
    let mut session = session()?;
    let before = snapshot(&session, FIELD_UNIT);
    print_before("missing_dead_target", &before);

    let missing = apply_err(&mut session, MISSING_UNIT, 100)?;
    let after_missing = snapshot(&session, FIELD_UNIT);
    let missing_ok = after_missing.hp == before.hp && after_missing.hud_count == 0;
    print_after("missing_target", &after_missing, Some(&missing), missing_ok);

    session
        .apply(SessionOrder::ApplyDamage {
            target: FIELD_UNIT,
            amount_milli: u32::MAX,
        })
        .expect("lethal hit");
    let after_lethal = snapshot(&session, FIELD_UNIT);
    assert_eq!(after_lethal.hud_count, 1, "lethal hit publishes one number");

    let dead = apply_err(&mut session, FIELD_UNIT, 100)?;
    let after_dead = snapshot(&session, FIELD_UNIT);
    let dead_ok = after_dead.hp == Some(0)
        && after_dead.hud_count == 1
        && after_dead.texts.len() == 1
        && after_dead.texts[0] == before.hp.expect("field unit has HP").to_string();
    print_after("dead_target", &after_dead, Some(&dead), dead_ok);

    let matched = missing_ok && dead_ok;
    Ok(json!({
        "case": "missing_dead_target",
        "before": before.to_json(),
        "after": {
            "missing_error_code": missing.code,
            "missing_error": missing.message,
            "hp_after_missing": after_missing.hp,
            "hud_after_missing": after_missing.hud_count,
            "lethal_text": after_lethal.texts,
            "dead_error_code": dead.code,
            "dead_error": dead.message,
            "hp": after_dead.hp,
            "hud_count": after_dead.hud_count,
            "texts": after_dead.texts,
            "dto_texts": after_dead.dto_texts,
            "duplicate_on_dead": after_dead.hud_count != 1,
            "matched": matched
        }
    }))
}

fn renderable_digit_quads(text: &str) -> Result<usize, Box<dyn std::error::Error>> {
    let glyphs: Vec<char> = ('0'..='9').collect();
    let (request, build) = build_runtime_font_atlas(glyphs, 28.0, 64, 8, 12)?;
    let mut cache = FontAtlasCache::new();
    cache.insert_prebuilt(request.clone(), build)?;
    let scene = RuntimeTextScene {
        settings: UiRenderSettings {
            viewport_width: 1280.0,
            viewport_height: 720.0,
        },
        view_projection: Mat4::IDENTITY,
        labels: Vec::new(),
        damage_numbers: vec![DamageNumber {
            id: "clamped-overkill".to_string(),
            text: text.to_string(),
            world_position: Vec3::ZERO,
            age_seconds: 0.0,
            lifetime_seconds: 1.0,
            rise_px_per_second: 0.0,
            font_px: 28.0,
            color: Vec4::ONE,
        }],
    };
    let plan = build_runtime_text_plan(&mut cache, &request, &scene)?;
    verify_runtime_text_plan_integrity(&plan)?;
    let count = match plan.entries[0].outcome {
        RuntimeTextOutcome::Rendered { quad_count, .. } => quad_count,
        other => panic!("clamped amount must render, got {other:?}"),
    };
    assert_eq!(count, text.len(), "each digit must produce one glyph quad");
    Ok(count)
}

fn session() -> Result<MatchRuntimeSession, Box<dyn std::error::Error>> {
    let economy = EconomyRulesetAuthor::new(TICK_RATE, 8, 1)
        .resource(LoweredResourceKind {
            key: "gold".to_string(),
            display_name: "Gold".to_string(),
            starting_balance: 1_000,
        })
        .upkeep_tier(LoweredUpkeepTier {
            name: "standard".to_string(),
            food_min: 0,
            food_max: 50,
            income_numerator: 1,
            income_denominator: 1,
        })
        .unit(LoweredUnitEconomy {
            unit_id: "grunt".to_string(),
            gold_cost: 100,
            lumber_cost: 0,
            food_cost: 2,
            build_time_secs: 5,
            food_provided: 0,
        })
        .lower()?;
    let slots = vec![
        PlayerSlot {
            id: 0,
            controller: PlayerController::Human,
            force: 0,
            color: 0,
            handicap_pct: 100,
        },
        PlayerSlot {
            id: 1,
            controller: PlayerController::Computer,
            force: 1,
            color: 1,
            handicap_pct: 100,
        },
    ];
    let mut blueprint = MatchBlueprint::new("issue882_damage_number", slots, 2);
    blueprint.author_condition(VictoryCondition::AllEnemyStructuresDestroyed);
    for (unit, owner, is_structure) in [(1_u32, 0_u8, true), (STRUCTURE, 1, true)] {
        blueprint.author_unit(AuthoredUnit {
            unit,
            owner,
            is_structure,
            capabilities: Vec::new(),
        });
    }
    blueprint.author_unit(AuthoredUnit {
        unit: FIELD_UNIT,
        owner: 0,
        is_structure: false,
        capabilities: vec![UnitCapability {
            ability: 1,
            target_kind: OrderTargetKind::Point,
        }],
    });
    let lowered_match = blueprint.lower()?;
    let constants = lower_runtime_constants(TICK_RATE, 200, 6_000, 500, 1_000, GRID, GRID, 0x0882)?;
    let manifest = RuntimeDatasetsManifest::assemble(economy, lowered_match, constants)?;
    Ok(MatchRuntimeSession::from_manifest(&manifest)?)
}

#[derive(Clone)]
struct StateShot {
    hp: Option<u32>,
    hud_count: usize,
    texts: Vec<String>,
    dto_texts: Vec<String>,
}

impl StateShot {
    fn to_json(&self) -> Value {
        json!({
            "hp": self.hp,
            "hud_count": self.hud_count,
            "texts": self.texts,
            "dto_texts": self.dto_texts
        })
    }
}

struct ApplyErr {
    code: &'static str,
    message: String,
}

fn snapshot(session: &MatchRuntimeSession, unit: u32) -> StateShot {
    let dto = floating_text_damage_numbers(
        &session.hud().floating,
        session.hud().tick(),
        session.ticks_per_second(),
    );
    StateShot {
        hp: session.match_state().hp_milli(unit).ok(),
        hud_count: session.hud().floating.active_count(),
        texts: session
            .hud()
            .floating
            .texts()
            .iter()
            .map(|text| text.text.clone())
            .collect(),
        dto_texts: dto.into_iter().map(|number| number.text).collect(),
    }
}

fn apply_err(
    session: &mut MatchRuntimeSession,
    target: u32,
    amount_milli: u32,
) -> Result<ApplyErr, Box<dyn std::error::Error>> {
    let err = session
        .apply(SessionOrder::ApplyDamage {
            target,
            amount_milli,
        })
        .expect_err("order must fail loud");
    Ok(ApplyErr {
        code: err.code(),
        message: err.to_string(),
    })
}

fn print_before(case: &str, shot: &StateShot) {
    println!(
        "ISSUE882_BEFORE {case} hp={:?} hud_count={} texts={:?}",
        shot.hp, shot.hud_count, shot.texts
    );
}

fn print_after(case: &str, shot: &StateShot, err: Option<&ApplyErr>, matched: bool) {
    match err {
        Some(err) => println!(
            "ISSUE882_AFTER {case} rejected=true code={} hp={:?} hud_count={} texts={:?} matched={}",
            err.code, shot.hp, shot.hud_count, shot.texts, matched
        ),
        None => println!(
            "ISSUE882_AFTER {case} hp={:?} hud_count={} texts={:?} dto={:?} matched={}",
            shot.hp, shot.hud_count, shot.texts, shot.dto_texts, matched
        ),
    }
}
