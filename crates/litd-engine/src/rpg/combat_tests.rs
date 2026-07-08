use crate::{
    EngineError,
    rpg::{RPG_COMBAT_SCHEMA, resolve_combat_plan},
    rpg_combat_test_fixture::{
        command_out_of_range, duplicate_defender_skill, duplicate_defense_order,
        exhausted_roll_stream, happy_input, happy_rules, invalid_weapon_damage,
        missing_armor_mitigation, missing_weapon_matchup,
    },
};

#[test]
fn issue963_combat_resolves_rounds_multi_attack_and_lag() {
    let readback = resolve_combat_plan(&happy_input(), &happy_rules()).unwrap();

    assert_eq!(readback.schema, RPG_COMBAT_SCHEMA);
    assert_eq!(readback.round_millis, 1500);
    assert_eq!(readback.requested_rounds, 3);
    assert_eq!(readback.resolved_rounds, 3);
    assert_eq!(readback.total_damage, 43);
    assert_eq!(readback.final_defender.hit_points, 137);
    assert_eq!(readback.rolls_consumed, 28);
    assert_eq!(readback.rounds[0].attacks.len(), 3);
    assert_eq!(readback.rounds[1].action_kind, "bash");
    assert_eq!(readback.rounds[1].attacker_wait_after, 3);
    assert!(readback.rounds[2].skipped_by_wait_state);
    assert_eq!(readback.rounds[2].attacker_wait_before, 3);
    assert_eq!(readback.rounds[2].attacker_wait_after, 0);
    assert_eq!(readback.input_sha256.len(), 64);
    assert_eq!(readback.result_sha256.len(), 64);
}

#[test]
fn issue963_combat_reports_defense_order_and_armor_damage() {
    let readback = resolve_combat_plan(&happy_input(), &happy_rules()).unwrap();

    assert_eq!(
        readback.defense_order,
        [
            "distance",
            "spin",
            "evade",
            "parry",
            "shield_block",
            "dodge"
        ]
    );
    assert_eq!(
        readback.rounds[0].attacks[0].defended_by.as_deref(),
        Some("spin")
    );
    assert_eq!(
        readback.rounds[0].attacks[1].defended_by.as_deref(),
        Some("shield_block")
    );
    let first_damage = &readback.rounds[0].attacks[2];
    assert_eq!(first_damage.raw_damage, 25);
    assert_eq!(first_damage.mitigated_damage, 20);
    let bash_damage = &readback.rounds[1].attacks[0];
    assert_eq!(bash_damage.raw_damage, 29);
    assert_eq!(bash_damage.mitigated_damage, 23);
}

#[test]
fn issue963_combat_reports_multi_attack_checks() {
    let readback = resolve_combat_plan(&happy_input(), &happy_rules()).unwrap();

    assert_eq!(readback.multi_attack_checks.len(), 3);
    assert_eq!(readback.multi_attack_checks[0].attack_slot, 2);
    assert!(readback.multi_attack_checks[0].granted);
    assert_eq!(readback.multi_attack_checks[1].attack_slot, 3);
    assert!(readback.multi_attack_checks[1].granted);
    assert_eq!(readback.multi_attack_checks[2].attack_slot, 4);
    assert!(!readback.multi_attack_checks[2].granted);
}

#[test]
fn issue963_combat_fails_closed_on_invalid_edges() {
    assert_code(duplicate_defender_skill(), "LITD-RPG-COMBAT-INVALID-CONFIG");
    assert_code(exhausted_roll_stream(), "LITD-RPG-COMBAT-INVALID-CONFIG");
    assert_code(duplicate_defense_order(), "LITD-RPG-COMBAT-INVALID-CONFIG");
    assert_code(invalid_weapon_damage(), "LITD-RPG-COMBAT-INVALID-CONFIG");
    assert_code(missing_weapon_matchup(), "LITD-RPG-COMBAT-INVALID-CONFIG");
    assert_code(missing_armor_mitigation(), "LITD-RPG-COMBAT-INVALID-CONFIG");
    assert_code(command_out_of_range(), "LITD-RPG-COMBAT-INVALID-CONFIG");
}

fn assert_code(result: Result<(), EngineError>, code: &str) {
    let error = result.unwrap_err();
    assert_eq!(error.code(), code);
}
