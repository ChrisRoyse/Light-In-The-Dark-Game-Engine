//! #728 deterministic trigger Wait continuation coverage.

use crate::game_runtime::trigger_graph::{
    LoweredTriggerGraph, TriggerAction, TriggerEvent, TriggerValue, TriggerVarInit,
    lower_trigger_graph,
};
use crate::game_runtime::{MatchRuntimeSession, SessionOrder};

use super::session_trigger_tests::{manifest_with, on_trigger};

fn wait_graph(duration_ticks: u64) -> LoweredTriggerGraph {
    lower_trigger_graph(
        vec![
            TriggerVarInit {
                name: "before_wait".to_string(),
                value: TriggerValue::Flag(false),
            },
            TriggerVarInit {
                name: "after_wait".to_string(),
                value: TriggerValue::Flag(false),
            },
        ],
        vec![on_trigger(
            "trg_wait",
            vec![TriggerEvent::MapInitialization],
            Vec::new(),
            vec![
                TriggerAction::SetVariable {
                    name: "before_wait".to_string(),
                    value: TriggerValue::Flag(true),
                },
                TriggerAction::Wait { duration_ticks },
                TriggerAction::SetVariable {
                    name: "after_wait".to_string(),
                    value: TriggerValue::Flag(true),
                },
            ],
        )],
    )
    .expect("lower wait graph")
}

#[test]
fn issue728_wait_suspends_and_save_replay_resumes_on_exact_tick() {
    let manifest = manifest_with(Some(wait_graph(2)));
    let mut original = MatchRuntimeSession::from_manifest(&manifest).expect("session");
    original.apply(SessionOrder::Tick).expect("fire tick");
    assert_eq!(
        original.triggers().variable("before_wait"),
        Some(&TriggerValue::Flag(true))
    );
    assert_eq!(
        original.triggers().variable("after_wait"),
        Some(&TriggerValue::Flag(false))
    );
    assert_eq!(original.triggers().pending_action_count(), 1);

    let save = original.capture_save().expect("capture pending wait");
    let mut restored =
        MatchRuntimeSession::restore_from_save(&manifest, &save).expect("restore pending wait");
    assert_eq!(
        original.combined_state_hash(),
        restored.combined_state_hash(),
        "pending continuation cursor must survive deterministic save replay"
    );

    for session in [&mut original, &mut restored] {
        session.apply(SessionOrder::Tick).expect("tick before due");
        assert_eq!(
            session.triggers().variable("after_wait"),
            Some(&TriggerValue::Flag(false))
        );
        assert_eq!(session.triggers().pending_action_count(), 1);
        session.apply(SessionOrder::Tick).expect("due tick");
        assert_eq!(
            session.triggers().variable("after_wait"),
            Some(&TriggerValue::Flag(true))
        );
        assert_eq!(session.triggers().pending_action_count(), 0);
    }
    assert_eq!(
        original.combined_state_hash(),
        restored.combined_state_hash()
    );
}

#[test]
fn issue728_zero_wait_is_rejected_before_play() {
    let error = lower_trigger_graph(
        Vec::new(),
        vec![on_trigger(
            "trg_zero_wait",
            vec![TriggerEvent::MapInitialization],
            Vec::new(),
            vec![TriggerAction::Wait { duration_ticks: 0 }],
        )],
    )
    .expect_err("zero wait must reject");
    assert!(error.to_string().contains("greater than zero"));
}

#[test]
fn issue728_wait_due_tick_overflow_fails_loud() {
    let manifest = manifest_with(Some(wait_graph(u64::MAX)));
    let mut session = MatchRuntimeSession::from_manifest(&manifest).expect("session");
    let error = session
        .apply(SessionOrder::Tick)
        .expect_err("overflowing wait must reject");
    assert!(
        error
            .to_string()
            .contains("plus wait duration 18446744073709551615 overflows u64"),
        "unexpected diagnostic: {error}"
    );
    assert_eq!(session.triggers().pending_action_count(), 0);
}
