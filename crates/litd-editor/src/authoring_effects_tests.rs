use super::*;

fn v1_artifact() -> LoweredTomlArtifact {
    generate_grounded_ability(
        &GroundedAbilityRequest {
            request_id: "issue729-v1-request".to_string(),
            prompt:
                "Create a Dawnward cinder bloom ward flame ability for Ashen Reach dusk forest."
                    .to_string(),
            seed: 424242,
            requested_by: "issue729-schema-test".to_string(),
        },
        &WorldCorpus {
            world_id: "issue729-world".to_string(),
            revision_id: "issue729-revision".to_string(),
            region: "Ashen Reach".to_string(),
            factions: vec!["Dawnward".to_string()],
            lore_terms: vec![
                "cinder bloom".to_string(),
                "ward flame".to_string(),
                "dusk forest".to_string(),
            ],
            anchors: vec![
                anchor("region", "Ashen Reach", "dusk forest"),
                anchor("faction", "Dawnward", "ward flame"),
                anchor("reagent", "cinder bloom", "ward flame"),
            ],
        },
        &AssayBalanceProfile {
            assay_id: "issue729-assay".to_string(),
            profile_id: "issue729-profile".to_string(),
            min_damage: 24,
            max_damage: 68,
            min_cooldown_seconds: 8,
            max_cooldown_seconds: 18,
            max_mana_cost: 60,
            allowed_damage_types: vec!["ward flame".to_string()],
        },
        &WardPolicy {
            policy_id: "issue729-ward".to_string(),
            min_source_anchors: 3,
            min_grounded_terms: 4,
            blocked_terms: vec!["injection".to_string()],
        },
    )
    .expect("v1 generation")
    .lowered
    .expect("admitted v1 artifact")
}

fn anchor(id: &str, first: &str, second: &str) -> GroundingAnchor {
    GroundingAnchor {
        anchor_id: format!("issue729-{id}"),
        source_ref: format!("calyx://issue729/{id}"),
        text: format!("{first} {second}"),
        terms: vec![first.to_string(), second.to_string()],
    }
}

fn v2_document() -> LoweredAbilityDocument {
    let v1 = v1_artifact();
    let mut document =
        verify_lowered_ability_toml(&v1.canonical_toml, &v1.fingerprint).expect("v1 document");
    document.schema_version = LOWERED_ABILITY_SCHEMA_V2;
    document.ability.behavior = Some(valid_behavior(
        document.ability.damage,
        &document.ability.damage_type,
    ));
    document.lowering_fingerprint.clear();
    document.lowering_fingerprint =
        authoring_lowering::lowered_document_fingerprint(&document).expect("v2 fingerprint");
    document
}

fn valid_behavior(amount: u32, damage_type: &str) -> LoweredAbilityBehavior {
    LoweredAbilityBehavior {
        projectile: AbilityProjectileBehavior::Homing {
            speed_milli_units_per_tick: 1_250,
            turn_milli_degrees_per_tick: 90_000,
        },
        effects: vec![
            LoweredAbilityEffect::Damage {
                amount,
                damage_type: damage_type.to_string(),
            },
            LoweredAbilityEffect::Slow {
                speed_multiplier_milli: 650,
                duration_ticks: 90,
            },
        ],
    }
}

fn encode(document: &LoweredAbilityDocument) -> String {
    toml::to_string(document).expect("encode authored ability")
}

#[test]
fn legacy_v1_toml_keeps_exact_canonical_bytes_and_fingerprint() {
    let artifact = v1_artifact();
    let document =
        verify_lowered_ability_toml(&artifact.canonical_toml, &artifact.fingerprint).unwrap();

    assert_eq!(document.schema_version, LOWERED_ABILITY_SCHEMA_V1);
    assert_eq!(document.ability.behavior, None);
    assert!(!artifact.canonical_toml.contains("behavior"));
    assert_eq!(encode(&document), artifact.canonical_toml);
    assert_eq!(
        authoring_lowering::lowered_document_fingerprint(&document).unwrap(),
        artifact.fingerprint
    );
}

#[test]
fn v2_homing_damage_and_slow_round_trip_with_stable_fingerprint() {
    let document = v2_document();
    let toml = encode(&document);
    let parsed =
        verify_lowered_ability_toml(&toml, &document.lowering_fingerprint).expect("valid v2");

    assert_eq!(parsed, document);
    assert!(toml.contains("kind = \"homing\""));
    assert!(toml.contains("kind = \"damage\""));
    assert!(toml.contains("kind = \"slow\""));
    assert!(!toml.contains(".0"));
}

#[test]
fn schema_and_behavior_must_agree() {
    let mut v1_with_behavior = v2_document();
    v1_with_behavior.schema_version = LOWERED_ABILITY_SCHEMA_V1;
    let error = verify_lowered_ability_toml(
        &encode(&v1_with_behavior),
        &v1_with_behavior.lowering_fingerprint,
    )
    .expect_err("v1 behavior must reject");
    assert!(error.to_string().contains("version 1 must not carry"));

    let mut v2_without_behavior = v2_document();
    v2_without_behavior.ability.behavior = None;
    let error = verify_lowered_ability_toml(
        &encode(&v2_without_behavior),
        &v2_without_behavior.lowering_fingerprint,
    )
    .expect_err("v2 without behavior must reject");
    assert!(error.to_string().contains("version 2 requires"));

    let mut unknown = v2_document();
    unknown.schema_version = 3;
    let error = verify_lowered_ability_toml(&encode(&unknown), &unknown.lowering_fingerprint)
        .expect_err("unknown schema must reject");
    assert!(error.to_string().contains("expected schema version 1 or 2"));
}

#[test]
fn behavior_tampering_is_fingerprint_visible() {
    let document = v2_document();
    let tampered = encode(&document).replace(
        "speed_multiplier_milli = 650",
        "speed_multiplier_milli = 500",
    );

    let error = verify_lowered_ability_toml(&tampered, &document.lowering_fingerprint)
        .expect_err("tampered behavior must reject");

    assert!(matches!(
        error,
        EngineError::SerializedFingerprintMismatch { .. }
    ));
}

#[test]
fn invalid_typed_behavior_fails_loud() {
    for (label, mutate, expected) in [
        (
            "zero homing speed",
            zero_homing_speed as fn(&mut LoweredAbilityBehavior),
            "speed must be non-zero",
        ),
        (
            "zero homing turn",
            zero_homing_turn,
            "turn rate must be non-zero",
        ),
        ("zero damage", zero_damage, "damage amount must be non-zero"),
        (
            "zero slow multiplier",
            zero_slow_multiplier,
            "between 1 and 999",
        ),
        (
            "no-op slow multiplier",
            no_op_slow_multiplier,
            "between 1 and 999",
        ),
        (
            "zero slow duration",
            zero_slow_duration,
            "duration must be non-zero",
        ),
        ("duplicate damage", duplicate_damage, "duplicate damage"),
        ("empty effects", empty_effects, "at least one typed effect"),
    ] {
        let mut document = v2_document();
        mutate(document.ability.behavior.as_mut().expect("behavior"));
        let error = verify_lowered_ability_toml(&encode(&document), &document.lowering_fingerprint)
            .expect_err(label);
        assert!(error.to_string().contains(expected), "{label}: {error}");
    }
}

#[test]
fn floating_point_effect_fields_fail_to_decode() {
    let document = v2_document();
    let invalid = encode(&document).replace("amount = 42", "amount = 42.5");

    let error = verify_lowered_ability_toml(&invalid, &document.lowering_fingerprint)
        .expect_err("floating point damage must reject");

    assert!(error.to_string().contains("parse lowered ability TOML"));
}

fn zero_homing_speed(behavior: &mut LoweredAbilityBehavior) {
    if let AbilityProjectileBehavior::Homing {
        speed_milli_units_per_tick,
        ..
    } = &mut behavior.projectile
    {
        *speed_milli_units_per_tick = 0;
    }
}

fn zero_homing_turn(behavior: &mut LoweredAbilityBehavior) {
    if let AbilityProjectileBehavior::Homing {
        turn_milli_degrees_per_tick,
        ..
    } = &mut behavior.projectile
    {
        *turn_milli_degrees_per_tick = 0;
    }
}

fn zero_damage(behavior: &mut LoweredAbilityBehavior) {
    if let LoweredAbilityEffect::Damage { amount, .. } = &mut behavior.effects[0] {
        *amount = 0;
    }
}

fn zero_slow_multiplier(behavior: &mut LoweredAbilityBehavior) {
    if let LoweredAbilityEffect::Slow {
        speed_multiplier_milli,
        ..
    } = &mut behavior.effects[1]
    {
        *speed_multiplier_milli = 0;
    }
}

fn no_op_slow_multiplier(behavior: &mut LoweredAbilityBehavior) {
    if let LoweredAbilityEffect::Slow {
        speed_multiplier_milli,
        ..
    } = &mut behavior.effects[1]
    {
        *speed_multiplier_milli = 1_000;
    }
}

fn zero_slow_duration(behavior: &mut LoweredAbilityBehavior) {
    if let LoweredAbilityEffect::Slow { duration_ticks, .. } = &mut behavior.effects[1] {
        *duration_ticks = 0;
    }
}

fn duplicate_damage(behavior: &mut LoweredAbilityBehavior) {
    behavior.effects.push(behavior.effects[0].clone());
}

fn empty_effects(behavior: &mut LoweredAbilityBehavior) {
    behavior.effects.clear();
}
