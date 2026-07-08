#[path = "fixtures/issue961_ability_fixture.rs"]
mod issue961_ability_fixture;

use issue961_ability_fixture::{
    active_without_cost_or_wait, automatic_without_trigger, duplicate_ability, happy_catalog,
    passive_with_cost, unknown_prerequisite,
};
use litd_engine::{
    EngineError, fsv_artifacts::begin_issue_run, rpg::AbilityCatalog,
    rpg::build_ability_catalog_readback,
};
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue961_ability_framework")?;
    let happy = happy_catalog();
    let happy_readback = build_ability_catalog_readback(&happy)?;
    let report = json!({
        "schema": "litd.issue961.ability_framework_fsv.v1",
        "issue": 961,
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "latest_manifest_path": run.latest_manifest_path().display().to_string(),
            "manual_gate": "Open this report through Synapse and inspect happy_path, expected_actuals, edges, and hashes against the saved source-of-truth file."
        },
        "research_sources": [
            "https://dev.epicgames.com/documentation/unreal-engine/understanding-the-unreal-engine-gameplay-ability-system?lang=en-US",
            "https://dev.epicgames.com/documentation/unreal-engine/using-gameplay-abilities-in-unreal-engine?lang=en-US"
        ],
        "readme_references_reviewed": [
            "docs/readme/GP03-combat.png",
            "docs/readme/GP19-spellbook.png",
            "docs/readme/GP20-talents.png"
        ],
        "sufficiency_argument": "The minimal catalog has 7 synthetic Ashen Reach abilities covering all #961 ability kinds, active/passive/automatic activation, class/race/cabal/deity gates, school/path/branch grouping, rank/capstone, costs, cooldown/lag, target modes, effects, trigger tags, UI slots, and a two-deep prerequisite chain. Edge cases cover duplicate id, unknown prerequisite, passive cost mutation, automatic missing trigger, and active ability with no cost/lag/cooldown; each reads the catalog hash before and after to prove no mutation.",
        "expected_actuals": {
            "ability_count": 7,
            "skill_count": 2,
            "spell_count": 1,
            "supplication_count": 1,
            "song_count": 1,
            "cabal_power_count": 1,
            "racial_innate_count": 1,
            "active_count": 5,
            "passive_count": 1,
            "automatic_count": 1,
            "prerequisite_edge_count": 5,
            "max_prerequisite_depth": 2,
            "school_count": 5,
            "branch_count": 5,
            "capstone_count": 1,
            "ui_slot_count": 5,
            "mana_cost_total": 240,
            "movement_cost_total": 12,
            "devotion_cost_total": 45,
            "focus_cost_total": 20,
            "cabal_charge_cost_total": 3,
            "edge_count": 5,
            "error_code": "LITD-RPG-ABILITY-INVALID-CONFIG"
        },
        "happy_catalog_sha256": catalog_hash(&happy)?,
        "happy_path": happy_readback,
        "edges": [
            edge("duplicate_ability_id", duplicate_ability())?,
            edge("unknown_prerequisite", unknown_prerequisite())?,
            edge("passive_with_cost", passive_with_cost())?,
            edge("automatic_without_trigger", automatic_without_trigger())?,
            edge("active_without_cost_or_wait", active_without_cost_or_wait())?,
        ],
    });
    let readback = run.write_report(&report)?;
    println!(
        "ISSUE961_ABILITY_FSV report={} bytes={} sha256={} abilities={} kinds={} active={} passive={} automatic={} edges={}",
        readback.path.display(),
        readback.bytes.len(),
        readback.sha256,
        readback.json["happy_path"]["ability_count"],
        readback.json["happy_path"]["kind_counts"]
            .as_object()
            .map(|map| map.len())
            .unwrap_or_default(),
        readback.json["happy_path"]["activation_counts"]["active"],
        readback.json["happy_path"]["activation_counts"]["passive"],
        readback.json["happy_path"]["activation_counts"]["automatic"],
        readback.json["edges"]
            .as_array()
            .map(Vec::len)
            .unwrap_or_default(),
    );
    Ok(())
}

fn edge(case: &str, catalog: AbilityCatalog) -> Result<Value, EngineError> {
    let before = catalog_hash(&catalog)?;
    let error = match build_ability_catalog_readback(&catalog) {
        Ok(_) => {
            return Err(EngineError::RpgAbilityInvalidConfig {
                field: format!("edge.{case}"),
                reason: "expected invalid ability catalog to fail".to_string(),
            });
        }
        Err(error) => error,
    };
    let after = catalog_hash(&catalog)?;
    Ok(json!({
        "case": case,
        "before_catalog_sha256": before,
        "after_catalog_sha256": after,
        "state_unchanged": before == after,
        "error_code": error.code(),
        "error": error.to_string(),
    }))
}

fn catalog_hash(catalog: &AbilityCatalog) -> Result<String, EngineError> {
    serde_json::to_vec(catalog)
        .map(|bytes| litd_hash::sha256_hex(&bytes))
        .map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: format!("serialize issue961 catalog: {error}"),
        })
}
