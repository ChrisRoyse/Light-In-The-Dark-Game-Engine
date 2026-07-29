use super::{
    TRIGGER_EDITOR_SCHEMA, TriggerActionMove, delete_trigger_action, fire_unit_dies,
    issue733_sample_project, move_trigger_action, set_trigger_enabled,
};

const SAMPLE_TRIGGER_ID: &str = "trg_unit_death_reinforcement";

#[test]
fn enabled_edit_controls_trigger_execution_and_reports_noop() {
    let mut project = issue733_sample_project().expect("sample project");

    assert!(set_trigger_enabled(&mut project, SAMPLE_TRIGGER_ID, false).expect("disable trigger"));
    assert!(!project.graphs[0].enabled);
    let error = fire_unit_dies(&project, "unit_scout").expect_err("disabled graph must not fire");
    assert!(
        error
            .to_string()
            .contains("missing enabled unit_dies graph")
    );

    assert!(
        !set_trigger_enabled(&mut project, SAMPLE_TRIGGER_ID, false)
            .expect("repeated disable is a no-op")
    );
    assert!(set_trigger_enabled(&mut project, SAMPLE_TRIGGER_ID, true).expect("enable trigger"));
    assert!(
        fire_unit_dies(&project, "unit_scout")
            .expect("enabled graph fires")
            .fired
    );
}

#[test]
fn unknown_trigger_id_fails_without_mutating_project() {
    let mut project = issue733_sample_project().expect("sample project");
    let before = project.clone();

    let error =
        set_trigger_enabled(&mut project, "missing_trigger", false).expect_err("unknown id fails");

    assert!(
        error
            .to_string()
            .contains("unknown trigger graph missing_trigger")
    );
    assert_eq!(project, before);
}

#[test]
fn invalid_project_fails_before_mutation() {
    let mut project = issue733_sample_project().expect("sample project");
    project.schema = format!("{TRIGGER_EDITOR_SCHEMA}.invalid");
    let before = project.clone();

    let error = set_trigger_enabled(&mut project, SAMPLE_TRIGGER_ID, false)
        .expect_err("invalid input fails");

    assert!(
        error
            .to_string()
            .contains("unexpected trigger editor schema")
    );
    assert_eq!(project, before);
}

#[test]
fn action_move_changes_semantic_execution_order() {
    let mut project = issue733_sample_project().expect("sample project");
    let before_fingerprint = project.stable_fingerprint().expect("before fingerprint");

    assert!(
        move_trigger_action(
            &mut project,
            SAMPLE_TRIGGER_ID,
            "act_create_guard",
            TriggerActionMove::Earlier,
        )
        .expect("move create action earlier")
    );

    assert_ne!(
        project.stable_fingerprint().expect("after fingerprint"),
        before_fingerprint
    );
    assert_eq!(
        fire_unit_dies(&project, "unit_scout")
            .expect("reordered trigger fires")
            .actions_executed,
        vec!["act_create_guard", "act_wait_for_death_animation"]
    );
}

#[test]
fn action_move_at_boundary_is_a_noop() {
    let mut project = issue733_sample_project().expect("sample project");
    let before = project.clone();

    assert!(
        !move_trigger_action(
            &mut project,
            SAMPLE_TRIGGER_ID,
            "act_wait_for_death_animation",
            TriggerActionMove::Earlier,
        )
        .expect("first action cannot move earlier")
    );
    assert_eq!(project, before);
}

#[test]
fn invalid_action_move_targets_fail_without_mutation() {
    let mut project = issue733_sample_project().expect("sample project");
    let before = project.clone();
    let error = move_trigger_action(
        &mut project,
        SAMPLE_TRIGGER_ID,
        "missing_action",
        TriggerActionMove::Later,
    )
    .expect_err("unknown action must fail");
    assert!(
        error
            .to_string()
            .contains("unknown action node missing_action")
    );
    assert_eq!(project, before);

    let duplicate_order = project.graphs[0].actions[0].order;
    project.graphs[0].actions[1].order = duplicate_order;
    let ambiguous = project.clone();
    let error = move_trigger_action(
        &mut project,
        SAMPLE_TRIGGER_ID,
        "act_create_guard",
        TriggerActionMove::Earlier,
    )
    .expect_err("duplicate order must fail");
    assert!(error.to_string().contains("duplicate action order"));
    assert_eq!(project, ambiguous);
}

#[test]
fn action_delete_removes_node_from_runtime_execution() {
    let mut project = issue733_sample_project().expect("sample project");

    let removed = delete_trigger_action(
        &mut project,
        SAMPLE_TRIGGER_ID,
        "act_wait_for_death_animation",
    )
    .expect("delete sleep action");

    assert_eq!(removed.node_id, "act_wait_for_death_animation");
    assert_eq!(project.graphs[0].actions.len(), 1);
    let report = fire_unit_dies(&project, "unit_scout").expect("edited trigger fires");
    assert!(report.sleep_actions_ms.is_empty());
    assert_eq!(report.actions_executed, vec!["act_create_guard"]);
}

#[test]
fn deleting_final_action_fails_without_mutation() {
    let mut project = issue733_sample_project().expect("sample project");
    delete_trigger_action(
        &mut project,
        SAMPLE_TRIGGER_ID,
        "act_wait_for_death_animation",
    )
    .expect("delete first of two actions");
    let before = project.clone();

    let error = delete_trigger_action(&mut project, SAMPLE_TRIGGER_ID, "act_create_guard")
        .expect_err("final action is required");

    assert!(error.to_string().contains("cannot delete final action"));
    assert_eq!(project, before);
}

#[test]
fn unknown_action_delete_target_fails_without_mutation() {
    let mut project = issue733_sample_project().expect("sample project");
    let before = project.clone();

    let error = delete_trigger_action(&mut project, SAMPLE_TRIGGER_ID, "missing_action")
        .expect_err("unknown action must fail");

    assert!(
        error
            .to_string()
            .contains("unknown action node missing_action")
    );
    assert_eq!(project, before);
}
