use crate::{
    EngineError,
    ai::{
        AI_NPC_AGENT_HOT_PATH_POLICY, NpcAgentActivationGrade, NpcAgentActivationInput,
        NpcAgentDefinition, NpcAgentIntent, NpcAgentRules, NpcAgentRuntimeState,
        NpcAgentSignalKind, NpcWorldSignal, evaluate_npc_agent_activations,
        verify_npc_agent_activation_integrity,
    },
    math::FixedVec3,
    sim::SimBodyId,
    sim_order::SimOrderSourceKind,
};

#[test]
fn issue967_all_npcs_have_default_agents_and_lowered_orders() {
    let input = issue967_input();
    let readback = evaluate_npc_agent_activations(&input).unwrap();

    assert_eq!(readback.npc_count, 4);
    assert_eq!(readback.default_agent_count, 4);
    assert_eq!(readback.signal_count, 5);
    assert_eq!(readback.accepted_count, 4);
    assert_eq!(readback.skipped_count, 1);
    assert_eq!(readback.prompt_count, 4);
    assert_eq!(readback.order_count, 4);
    assert_eq!(readback.spawn_request_count, 1);
    assert_eq!(readback.hot_path_policy, AI_NPC_AGENT_HOT_PATH_POLICY);
    assert!(!readback.calyx_live_query_allowed_in_hot_path);
    assert!(readback.orders.iter().all(|order| {
        order.source.kind == SimOrderSourceKind::LoweredAgent
            && order.fingerprint() != 0
            && order.execute_tick > 40
    }));
    assert_eq!(
        readback
            .decisions
            .iter()
            .find(|decision| decision.signal_id == "signal.tavern.schedule")
            .and_then(|decision| decision.npc_id.as_deref()),
        Some("npc.barkeep")
    );
    assert_eq!(
        readback
            .decisions
            .iter()
            .find(|decision| decision.signal_id == "signal.scout.help")
            .map(|decision| decision.spawn_requested),
        Some(true)
    );
    assert_eq!(
        readback.decisions.last().map(|decision| decision.grade),
        Some(NpcAgentActivationGrade::CooldownActive)
    );
    verify_npc_agent_activation_integrity(&readback).unwrap();
}

#[test]
fn issue967_skips_weak_ward_and_missing_candidate_without_effects() {
    let mut input = issue967_input();
    input.signals = vec![
        signal(
            "signal.weak.enemy",
            1,
            NpcAgentSignalKind::EnemyInRange,
            100,
            900,
            &["combat", "gate", "threat"],
            Some("npc.guard"),
            "weak enemy signal",
        ),
        signal(
            "signal.ward.block",
            2,
            NpcAgentSignalKind::DialogueOpportunity,
            900,
            900,
            &["combat", "gate", "threat"],
            Some("npc.elder"),
            "elder receives combat signal outside Ward",
        ),
        signal(
            "signal.no.candidate",
            3,
            NpcAgentSignalKind::WorldEvent,
            900,
            900,
            &["ocean", "trade"],
            None,
            "distant trade fleet arrives",
        ),
    ];

    let readback = evaluate_npc_agent_activations(&input).unwrap();
    assert_eq!(readback.accepted_count, 0);
    assert_eq!(readback.order_count, 0);
    assert_eq!(readback.prompt_count, 0);
    assert_eq!(
        readback
            .decisions
            .iter()
            .map(|decision| decision.grade)
            .collect::<Vec<_>>(),
        vec![
            NpcAgentActivationGrade::SignalTooWeak,
            NpcAgentActivationGrade::WardBlocked,
            NpcAgentActivationGrade::NoCandidate,
        ]
    );
    assert!(readback.decisions.iter().all(|decision| {
        !decision.accepted
            && decision.prompt_request_id.is_none()
            && decision.lowered_order.is_none()
    }));
}

#[test]
fn issue967_invalid_inputs_fail_loud() {
    let mut duplicate = issue967_input();
    duplicate.npcs[1].npc_id = duplicate.npcs[0].npc_id.clone();
    expect_ai_invalid(
        evaluate_npc_agent_activations(&duplicate),
        "npc_agents.npc_id",
        "duplicate",
    );

    let mut zero_agent = issue967_input();
    zero_agent.npcs[0].default_agent_id = 0;
    expect_ai_invalid(
        evaluate_npc_agent_activations(&zero_agent),
        "npc_agents.default_agent_id",
        "non-zero",
    );

    let mut missing_state = issue967_input();
    missing_state.states.pop();
    expect_ai_invalid(
        evaluate_npc_agent_activations(&missing_state),
        "npc_agents.states",
        "one state",
    );

    let mut unknown_target = issue967_input();
    unknown_target.signals[0].target_npc_id = Some("npc.missing".to_string());
    expect_ai_invalid(
        evaluate_npc_agent_activations(&unknown_target),
        "npc_agents.signal.target_npc_id",
        "must exist",
    );
}

pub(crate) fn issue967_input() -> NpcAgentActivationInput {
    NpcAgentActivationInput {
        runtime_id: "issue967-runtime".to_string(),
        catalog_id: "ashen-reach-npcs".to_string(),
        rules: NpcAgentRules::living_world_defaults(),
        npcs: vec![
            npc(
                "npc.guard",
                "North Gate Guard",
                10,
                9671,
                "profile.guard",
                &["npc", "combat", "gate", "threat", "guard"],
                &["combat", "gate", "threat"],
                &[
                    NpcAgentIntent::RunController,
                    NpcAgentIntent::PromptReaction,
                ],
                FixedVec3::from_i32s(1, 0, 0),
            ),
            npc(
                "npc.elder",
                "Elder Cairn",
                11,
                9672,
                "profile.elder",
                &["npc", "dialogue", "lore", "ruins"],
                &["dialogue", "lore"],
                &[NpcAgentIntent::PromptDialogue, NpcAgentIntent::PromptEvent],
                FixedVec3::ZERO,
            ),
            npc(
                "npc.barkeep",
                "Golden Hearth Barkeep",
                12,
                9673,
                "profile.barkeep",
                &["npc", "social", "tavern", "schedule"],
                &["social", "tavern", "schedule"],
                &[
                    NpcAgentIntent::PromptDialogue,
                    NpcAgentIntent::PromptRoutine,
                    NpcAgentIntent::PromptEvent,
                ],
                FixedVec3::ZERO,
            ),
            npc(
                "npc.scout",
                "Thornwild Scout",
                13,
                9674,
                "profile.scout",
                &["npc", "wilderness", "help", "scout"],
                &["wilderness", "help", "scout"],
                &[
                    NpcAgentIntent::RunController,
                    NpcAgentIntent::PromptReaction,
                    NpcAgentIntent::PromptEvent,
                ],
                FixedVec3::from_i32s(0, 0, 1),
            ),
        ],
        states: vec![
            state("npc.guard", true),
            state("npc.elder", true),
            state("npc.barkeep", true),
            state("npc.scout", false),
        ],
        signals: vec![
            signal(
                "signal.guard.enemy",
                40,
                NpcAgentSignalKind::EnemyInRange,
                950,
                920,
                &["combat", "gate", "threat"],
                Some("npc.guard"),
                "raiders enter the north gate range",
            ),
            signal(
                "signal.elder.dialogue",
                41,
                NpcAgentSignalKind::DialogueOpportunity,
                850,
                875,
                &["dialogue", "lore"],
                Some("npc.elder"),
                "player asks about the ancient pact",
            ),
            signal(
                "signal.tavern.schedule",
                42,
                NpcAgentSignalKind::ScheduleTick,
                800,
                820,
                &["social", "tavern", "schedule"],
                None,
                "evening tavern service begins",
            ),
            signal(
                "signal.scout.help",
                43,
                NpcAgentSignalKind::HelpRequest,
                900,
                880,
                &["wilderness", "help", "scout"],
                None,
                "lost caravan requests a guide",
            ),
            signal(
                "signal.guard.cooldown",
                44,
                NpcAgentSignalKind::EnemyInRange,
                950,
                900,
                &["combat", "gate", "threat"],
                Some("npc.guard"),
                "second guard threat arrives inside cooldown",
            ),
        ],
    }
}

fn npc(
    npc_id: &str,
    display_name: &str,
    body_id: u32,
    default_agent_id: u32,
    prompt_profile_id: &str,
    ward_tags: &[&str],
    activation_tags: &[&str],
    allowed_intents: &[NpcAgentIntent],
    order_velocity: FixedVec3,
) -> NpcAgentDefinition {
    NpcAgentDefinition {
        npc_id: npc_id.to_string(),
        display_name: display_name.to_string(),
        body_id: SimBodyId::from_raw(body_id),
        default_agent_id,
        prompt_profile_id: prompt_profile_id.to_string(),
        ward_tags: strings(ward_tags),
        activation_tags: strings(activation_tags),
        allowed_intents: allowed_intents.to_vec(),
        order_velocity,
    }
}

fn state(npc_id: &str, spawned: bool) -> NpcAgentRuntimeState {
    NpcAgentRuntimeState {
        npc_id: npc_id.to_string(),
        spawned,
        last_activation_tick: None,
    }
}

fn signal(
    signal_id: &str,
    tick: u64,
    kind: NpcAgentSignalKind,
    strength_milli: u16,
    relevance_milli: u16,
    tags: &[&str],
    target_npc_id: Option<&str>,
    summary: &str,
) -> NpcWorldSignal {
    NpcWorldSignal {
        signal_id: signal_id.to_string(),
        world_id: "world.ashen-reach".to_string(),
        tick,
        kind,
        strength_milli,
        relevance_milli,
        tags: strings(tags),
        summary: summary.to_string(),
        target_npc_id: target_npc_id.map(str::to_string),
        target_body: Some(SimBodyId::from_raw(100)),
        provenance_refs: vec![format!("signal://issue967/{signal_id}")],
    }
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

fn expect_ai_invalid<T: std::fmt::Debug>(
    result: Result<T, EngineError>,
    expected_field: &str,
    expected: &str,
) {
    match result {
        Err(EngineError::AiInvalidConfig { field, reason }) => {
            assert_eq!(field, expected_field);
            assert!(
                reason.contains(expected),
                "expected '{reason}' to contain '{expected}'"
            );
        }
        other => panic!("expected AiInvalidConfig, got {other:?}"),
    }
}
