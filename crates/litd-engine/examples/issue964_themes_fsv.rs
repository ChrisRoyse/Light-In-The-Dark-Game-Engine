#[path = "fixtures/issue964_themes_fixture.rs"]
mod issue964_themes_fixture;

use issue964_themes_fixture::{
    duplicate_declared_tag, duplicate_sphere, happy_catalog, happy_input, happy_rules,
    mismatch_input, missing_sphere_after_deadline, unknown_religion, unknown_role_sphere,
};
use litd_engine::{
    EngineError,
    fsv_artifacts::begin_issue_run,
    rpg::{
        CharacterThemeInput, ThemeCatalog, ThemeRules, build_theme_catalog_readback,
        evaluate_character_theme,
    },
};
use serde_json::{Value, json};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue964_spheres_themes")?;
    let catalog = happy_catalog();
    let rules = happy_rules();
    let input = happy_input();
    let catalog_readback = build_theme_catalog_readback(&catalog)?;
    let happy = evaluate_character_theme(&input, &catalog, &rules)?;
    let mismatch = evaluate_character_theme(&mismatch_input(), &catalog, &rules)?;
    let report = json!({
        "schema": "litd.issue964.spheres_themes_fsv.v1",
        "issue": 964,
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "latest_manifest_path": run.latest_manifest_path().display().to_string(),
            "manual_gate": "Open this report through Synapse and inspect catalog, happy_match, mismatch_match, expected_actuals, edges, and hashes against the saved source-of-truth file."
        },
        "research_sources": [
            "https://wiki.carrionfields.net/game/spheres",
            "https://carrionfields.net/helpsearch.php?id=791",
            "https://wiki.carrionfields.net/"
        ],
        "readme_references_reviewed": [
            "docs/readme/GP19-spellbook.png",
            "docs/readme/GP20-talents.png"
        ],
        "sufficiency_argument": "The fixture is the smallest original-content sphere/theme set that proves #964: configurable spheres, role archetypes, deity/religion sphere sets, level-10 sphere deadline, accepted role+religion empowerment fit, explicit mismatch readback without fallback, deterministic hashes, and >=3 fail-loud invalid classes. It deliberately uses 10 representative spheres instead of a full production sphere list because the universal matching and validation transitions are fully covered.",
        "expected_actuals": {
            "sphere_count": catalog_readback.sphere_count,
            "role_count": catalog_readback.role_count,
            "religion_count": catalog_readback.religion_count,
            "deity_sphere_edge_count": catalog_readback.deity_sphere_edge_count,
            "theme_tag_count": catalog_readback.theme_tag_count,
            "happy_score": happy.religion_match.as_ref().map(|m| m.score).unwrap_or_default(),
            "happy_grade": happy.religion_match.as_ref().map(|m| m.grade.as_str()).unwrap_or("missing"),
            "happy_empowerment_fit": happy.religion_match.as_ref().map(|m| m.empowerment_fit_accepted).unwrap_or(false),
            "happy_role_sphere_match": happy.role_sphere_match,
            "mismatch_grade": mismatch.religion_match.as_ref().map(|m| m.grade.as_str()).unwrap_or("missing"),
            "mismatch_fit": mismatch.religion_match.as_ref().map(|m| m.religion_fit_accepted).unwrap_or(true),
            "sphere_deadline_level": rules.sphere_choice_deadline_level,
            "edge_count": 5,
            "error_code": "LITD-RPG-THEME-INVALID-CONFIG"
        },
        "catalog_input_sha256": hash_json(&catalog)?,
        "rules_sha256": hash_json(&rules)?,
        "input_sha256": hash_json(&input)?,
        "catalog": catalog_readback,
        "happy_match": happy,
        "mismatch_match": mismatch,
        "edges": [
            edge("duplicate_sphere", duplicate_sphere())?,
            edge("unknown_role_sphere", unknown_role_sphere())?,
            edge("missing_sphere_after_deadline", missing_sphere_after_deadline())?,
            edge("unknown_religion", unknown_religion())?,
            edge("duplicate_declared_tag", duplicate_declared_tag())?,
        ],
    });
    let readback = run.write_report(&report)?;
    println!(
        "ISSUE964_THEMES_FSV report={} bytes={} sha256={} spheres={} score={} grade={} edges={}",
        readback.path.display(),
        readback.bytes.len(),
        readback.sha256,
        readback.json["expected_actuals"]["sphere_count"],
        readback.json["expected_actuals"]["happy_score"],
        readback.json["expected_actuals"]["happy_grade"],
        readback.json["edges"]
            .as_array()
            .map(Vec::len)
            .unwrap_or_default(),
    );
    Ok(())
}

fn edge(
    case: &str,
    (input, catalog, rules): (CharacterThemeInput, ThemeCatalog, ThemeRules),
) -> Result<Value, EngineError> {
    let before_input = hash_json(&input)?;
    let before_catalog = hash_json(&catalog)?;
    let before_rules = hash_json(&rules)?;
    let error = match evaluate_character_theme(&input, &catalog, &rules) {
        Ok(_) => {
            return Err(EngineError::RpgThemeInvalidConfig {
                field: format!("edge.{case}"),
                reason: "expected invalid theme data to fail".to_string(),
            });
        }
        Err(error) => error,
    };
    Ok(json!({
        "case": case,
        "before_input_sha256": before_input,
        "after_input_sha256": hash_json(&input)?,
        "before_catalog_sha256": before_catalog,
        "after_catalog_sha256": hash_json(&catalog)?,
        "before_rules_sha256": before_rules,
        "after_rules_sha256": hash_json(&rules)?,
        "state_unchanged": before_input == hash_json(&input)?
            && before_catalog == hash_json(&catalog)?
            && before_rules == hash_json(&rules)?,
        "error_code": error.code(),
        "error": error.to_string(),
    }))
}

fn hash_json<T: serde::Serialize>(value: &T) -> Result<String, EngineError> {
    serde_json::to_vec(value)
        .map(|bytes| litd_hash::sha256_hex(&bytes))
        .map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: format!("serialize issue964 theme FSV value: {error}"),
        })
}
