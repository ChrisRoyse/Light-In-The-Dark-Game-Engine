//! #804/#837 residual: resource rewards must be reachable from editor-authored
//! ECA triggers, not only direct Rust session callers.

use crate::game_runtime::trigger_graph::{
    LoweredTriggerGraph, TriggerAction, TriggerEvent, lower_trigger_graph,
};
use crate::game_runtime::{MatchRuntimeSession, SessionOrder};

use super::session_trigger_tests::{manifest_with, on_trigger};

fn reward_graph(key: &str, amount: u64) -> LoweredTriggerGraph {
    lower_trigger_graph(
        Vec::new(),
        vec![on_trigger(
            "trg_reward",
            vec![TriggerEvent::MapInitialization],
            Vec::new(),
            vec![TriggerAction::GrantResource {
                key: key.to_string(),
                amount,
            }],
        )],
    )
    .expect("lower reward graph")
}

#[test]
fn issue804_map_init_reward_grants_exact_resource_deterministically() {
    let manifest = manifest_with(Some(reward_graph("gold", 250)));
    let run = || {
        let mut session = MatchRuntimeSession::from_manifest(&manifest).expect("session");
        assert_eq!(session.economy().accounts().balance("gold"), 1_000);
        session.apply(SessionOrder::Tick).expect("reward tick");
        assert_eq!(session.economy().accounts().balance("gold"), 1_250);
        assert_eq!(session.triggers().fire_count("trg_reward"), Some(1));
        session.combined_state_hash()
    };
    assert_eq!(run(), run(), "identical authored rewards must hash equally");
}

#[test]
fn issue804_unknown_reward_resource_fails_before_play() {
    let manifest = manifest_with(Some(reward_graph("goold", 250)));
    let error = MatchRuntimeSession::from_manifest(&manifest)
        .err()
        .expect("unknown resource must reject package");
    let diagnostic = error.to_string();
    assert!(
        diagnostic.contains("grant_resource references unknown resource \"goold\""),
        "unexpected diagnostic: {diagnostic}"
    );
}

#[test]
fn issue804_zero_reward_fails_before_play() {
    let manifest = manifest_with(Some(reward_graph("gold", 0)));
    let error = MatchRuntimeSession::from_manifest(&manifest)
        .err()
        .expect("zero reward must reject package");
    let diagnostic = error.to_string();
    assert!(
        diagnostic.contains("grant_resource amount must be greater than zero"),
        "unexpected diagnostic: {diagnostic}"
    );
}

#[test]
fn issue804_reward_overflow_fails_without_mutating_balance() {
    let manifest = manifest_with(Some(reward_graph("gold", u64::MAX)));
    let mut session = MatchRuntimeSession::from_manifest(&manifest).expect("session");
    let error = session
        .apply(SessionOrder::Tick)
        .expect_err("overflow must fail loud");
    let diagnostic = error.to_string();
    assert!(
        diagnostic.contains("economy.grant.overflow"),
        "unexpected diagnostic: {diagnostic}"
    );
    assert_eq!(
        session.economy().accounts().balance("gold"),
        1_000,
        "rejected reward must not clamp or mutate the balance"
    );
}
