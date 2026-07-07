use crate::{
    EngineError,
    rpg::{RPG_ADVANCEMENT_SCHEMA, apply_advancement_plan},
    rpg_advancement_test_fixture::{
        duplicate_learning_state, happy_input, happy_rules, insufficient_practices,
        resource_ability, study_insufficient_points, train_attribute_cap_exceeded,
        unknown_ability_use,
    },
};

#[test]
fn issue962_advancement_awards_and_applies_known_actions() {
    let readback = apply_advancement_plan(&happy_input(), &happy_rules()).unwrap();

    assert_eq!(readback.schema, RPG_ADVANCEMENT_SCHEMA);
    assert_eq!(readback.awards.levels_gained, 2);
    assert_eq!(readback.awards.practice_per_level, 4);
    assert_eq!(readback.awards.practice_awarded, 8);
    assert_eq!(readback.awards.trains_awarded, 2);
    assert_eq!(readback.awards.study_points_awarded, 4);
    assert_eq!(readback.level_proficiency_cap, 66);
    assert_eq!(readback.final_state.pools.practices, 7);
    assert_eq!(readback.final_state.pools.trains, 0);
    assert_eq!(readback.final_state.pools.study_points, 1);
    assert_eq!(readback.final_state.attributes.dexterity, 18);
    assert_eq!(readback.final_state.vitals.mana, 112);
    assert_eq!(
        resource_ability(&readback.final_state.abilities, "ability.cinder_bash").proficiency,
        66
    );
    assert_eq!(readback.actions.len(), 5);
    assert_eq!(readback.input_sha256.len(), 64);
    assert_eq!(readback.result_sha256.len(), 64);
}

#[test]
fn issue962_use_improvement_reports_focus_bonus_and_level_cap() {
    let readback = apply_advancement_plan(&happy_input(), &happy_rules()).unwrap();

    let practice = &readback.actions[1];
    assert_eq!(practice.action_kind, "practice");
    assert_eq!(practice.before_value, 0);
    assert_eq!(practice.after_value, 50);
    assert!(!practice.cap_applied);

    let use_action = &readback.actions[2];
    assert_eq!(use_action.action_kind, "use_ability");
    assert_eq!(readback.focused_skill_learn_bonus, 2);
    assert_eq!(use_action.before_value, 50);
    assert_eq!(use_action.after_value, 66);
    assert_eq!(use_action.delta, 16);
    assert!(use_action.cap_applied);
}

#[test]
fn issue962_advancement_fails_closed_on_invalid_edges() {
    assert_code(
        duplicate_learning_state(),
        "LITD-RPG-ADVANCEMENT-INVALID-CONFIG",
    );
    assert_code(
        insufficient_practices(),
        "LITD-RPG-ADVANCEMENT-INVALID-CONFIG",
    );
    assert_code(
        train_attribute_cap_exceeded(),
        "LITD-RPG-ADVANCEMENT-INVALID-CONFIG",
    );
    assert_code(unknown_ability_use(), "LITD-RPG-ADVANCEMENT-INVALID-CONFIG");
    assert_code(
        study_insufficient_points(),
        "LITD-RPG-ADVANCEMENT-INVALID-CONFIG",
    );
}

fn assert_code(result: Result<(), EngineError>, code: &str) {
    let error = result.unwrap_err();
    assert_eq!(error.code(), code);
}
