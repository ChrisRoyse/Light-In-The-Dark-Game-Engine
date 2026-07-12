use super::*;

fn wc3_upkeep_schedule() -> Vec<UpkeepTier> {
    vec![
        UpkeepTier {
            id: "no_upkeep".to_string(),
            food_floor: 0,
            income_numerator: 100,
            income_denominator: 100,
        },
        UpkeepTier {
            id: "low_upkeep".to_string(),
            food_floor: 51,
            income_numerator: 70,
            income_denominator: 100,
        },
        UpkeepTier {
            id: "high_upkeep".to_string(),
            food_floor: 81,
            income_numerator: 40,
            income_denominator: 100,
        },
    ]
}

#[test]
fn credit_and_spend_round_trip() {
    let mut ledger = ResourceLedger::new(wc3_upkeep_schedule()).unwrap();
    let credited = ledger.player(1).credit(GOLD, 500).unwrap();
    assert_eq!(credited, 500);
    ledger.player(1).try_spend(GOLD, 200).unwrap();
    assert_eq!(ledger.get(1).unwrap().balance(GOLD), 300);
}

#[test]
fn spend_more_than_balance_errors_loudly() {
    let mut ledger = ResourceLedger::new(wc3_upkeep_schedule()).unwrap();
    ledger.player(1).credit(GOLD, 100).unwrap();
    let err = ledger.player(1).try_spend(GOLD, 101).unwrap_err();
    assert!(matches!(err, EngineError::GamePackageInvalidConfig { .. }));
    // Balance is unchanged after a rejected spend.
    assert_eq!(ledger.get(1).unwrap().balance(GOLD), 100);
}

#[test]
fn upkeep_tier_selection_matches_food() {
    let ledger = ResourceLedger::new(wc3_upkeep_schedule()).unwrap();
    assert_eq!(ledger.tier_for(0).id, "no_upkeep");
    assert_eq!(ledger.tier_for(50).id, "no_upkeep");
    assert_eq!(ledger.tier_for(51).id, "low_upkeep");
    assert_eq!(ledger.tier_for(80).id, "low_upkeep");
    assert_eq!(ledger.tier_for(81).id, "high_upkeep");
    assert_eq!(ledger.tier_for(1000).id, "high_upkeep");
}

#[test]
fn income_is_taxed_by_current_upkeep_tier() {
    let mut ledger = ResourceLedger::new(wc3_upkeep_schedule()).unwrap();
    // No upkeep: full 100 income.
    assert_eq!(ledger.apply_income(1, GOLD, 100).unwrap(), 100);
    // Cross into high upkeep -> 40% of base.
    ledger.player(1).food_used = 90;
    assert_eq!(ledger.apply_income(1, GOLD, 100).unwrap(), 40);
    assert_eq!(ledger.get(1).unwrap().balance(GOLD), 140);
}

#[test]
fn custom_resource_keys_supported() {
    let mut ledger = ResourceLedger::new(wc3_upkeep_schedule()).unwrap();
    ledger.player(2).credit("favor", 7).unwrap();
    assert_eq!(ledger.get(2).unwrap().balance("favor"), 7);
}

#[test]
fn credit_saturates_at_cap() {
    let mut ledger = ResourceLedger::new(wc3_upkeep_schedule()).unwrap();
    let first = ledger.player(1).credit(GOLD, MAX_RESOURCE_BALANCE).unwrap();
    assert_eq!(first, MAX_RESOURCE_BALANCE);
    let second = ledger.player(1).credit(GOLD, 1_000).unwrap();
    assert_eq!(second, 0);
    assert_eq!(ledger.get(1).unwrap().balance(GOLD), MAX_RESOURCE_BALANCE);
}

#[test]
fn invalid_resource_kind_rejected() {
    let mut ledger = ResourceLedger::new(wc3_upkeep_schedule()).unwrap();
    assert!(ledger.player(1).credit("", 1).is_err());
    assert!(ledger.player(1).credit("has space", 1).is_err());
    assert!(ledger.player(1).credit(GOLD, -5).is_err());
}

#[test]
fn empty_upkeep_schedule_rejected() {
    assert!(ResourceLedger::new(vec![]).is_err());
}

#[test]
fn upkeep_schedule_must_start_at_floor_zero() {
    let tiers = vec![UpkeepTier {
        id: "x".to_string(),
        food_floor: 10,
        income_numerator: 100,
        income_denominator: 100,
    }];
    assert!(ResourceLedger::new(tiers).is_err());
}

#[test]
fn duplicate_floor_rejected() {
    let tiers = vec![
        UpkeepTier {
            id: "a".to_string(),
            food_floor: 0,
            income_numerator: 100,
            income_denominator: 100,
        },
        UpkeepTier {
            id: "b".to_string(),
            food_floor: 0,
            income_numerator: 50,
            income_denominator: 100,
        },
    ];
    assert!(ResourceLedger::new(tiers).is_err());
}

#[test]
fn zero_denominator_rejected() {
    let tiers = vec![UpkeepTier {
        id: "a".to_string(),
        food_floor: 0,
        income_numerator: 1,
        income_denominator: 0,
    }];
    assert!(ResourceLedger::new(tiers).is_err());
}

#[test]
fn state_fingerprint_is_deterministic_and_sensitive() {
    let mut a = ResourceLedger::new(wc3_upkeep_schedule()).unwrap();
    let mut b = ResourceLedger::new(wc3_upkeep_schedule()).unwrap();
    a.player(1).credit(GOLD, 100).unwrap();
    b.player(1).credit(GOLD, 100).unwrap();
    assert_eq!(
        a.state_fingerprint().unwrap(),
        b.state_fingerprint().unwrap()
    );
    b.player(1).credit(GOLD, 1).unwrap();
    assert_ne!(
        a.state_fingerprint().unwrap(),
        b.state_fingerprint().unwrap()
    );
}
