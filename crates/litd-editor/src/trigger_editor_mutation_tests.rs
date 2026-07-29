use super::{TRIGGER_EDITOR_SCHEMA, fire_unit_dies, issue733_sample_project, set_trigger_enabled};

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
