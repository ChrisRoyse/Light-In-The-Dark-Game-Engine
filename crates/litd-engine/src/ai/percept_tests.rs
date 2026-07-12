//! Unit coverage for the #1624 percept pipeline: the sight-concealment truth
//! table, direction/rough-distance derivation, the three channels, mob aggro on
//! the filtered pipeline, agent-context byte-absence, and fingerprint tamper
//! detection.

use crate::ai::{
    AggroReason, ConcealmentState, MagicAura, ObserverSenses, PerceptDirection,
    PerceptObserverInput, PerceptTargetInput, PerceptionVerdictCache, RoughDistance, SoundKind,
    TerrainProfile, build_agent_perception_context, direction_of, resolve_observer_context,
    rough_distance, run_perception_gauntlet, sight_concealed, verify_gauntlet_integrity,
    verify_observer_context_integrity,
};
use crate::math::FixedVec3;
use crate::nav::NavCellCoord;
use crate::sim::SimBodyId;

/// Fixed-point value for `tiles` whole units (Fixed uses 32 fractional bits).
fn fp(tiles: i64) -> i64 {
    tiles << 32
}

fn pos(x: i32, z: i32) -> FixedVec3 {
    FixedVec3::from_i32s(x, 0, z)
}

fn observer(id: &str, x: i32, z: i32, senses: ObserverSenses) -> PerceptObserverInput {
    PerceptObserverInput {
        id: id.to_string(),
        body_id: SimBodyId::from_raw(1),
        faction: "town_guard".to_string(),
        position: pos(x, z),
        nav_cell: NavCellCoord::new(x, z),
        sight_range_fp: fp(10),
        hearing_range_fp: fp(10),
        attack_range_fp: fp(1),
        threat_range_fp: fp(6),
        senses,
    }
}

fn target(id: &str, x: i32, z: i32, concealment: ConcealmentState) -> PerceptTargetInput {
    PerceptTargetInput {
        id: id.to_string(),
        body_id: SimBodyId::from_raw(2),
        faction: "thieves_guild".to_string(),
        position: pos(x, z),
        nav_cell: NavCellCoord::new(x, z),
        alive: true,
        concealment,
        terrain: TerrainProfile::Structured,
        emits_sound: false,
        sound_kind: SoundKind::Movement,
        magic_aura: false,
        magic_aura_kind: MagicAura::Generic,
    }
}

const NO_SENSES: ObserverSenses = ObserverSenses {
    detect_hidden: false,
    detect_invisibility: false,
    acute_vision: false,
    detect_magic: false,
};

fn hidden() -> ConcealmentState {
    ConcealmentState {
        hidden: true,
        ..ConcealmentState::default()
    }
}

#[test]
fn sight_concealment_truth_table() {
    use TerrainProfile::{Structured, Wilderness};
    let all = ObserverSenses {
        detect_hidden: true,
        detect_invisibility: true,
        acute_vision: true,
        detect_magic: true,
    };
    let detect_hidden = ObserverSenses {
        detect_hidden: true,
        ..NO_SENSES
    };
    let acute = ObserverSenses {
        acute_vision: true,
        ..NO_SENSES
    };
    let detect_invis = ObserverSenses {
        detect_invisibility: true,
        ..NO_SENSES
    };

    // Plain visible and sneaking-only entities are never concealed from sight:
    // sneaking hides sound, not physical presence (#1599).
    assert!(!sight_concealed(
        &ConcealmentState::default(),
        &NO_SENSES,
        Structured
    ));
    let sneaking = ConcealmentState {
        sneaking: true,
        ..ConcealmentState::default()
    };
    assert!(!sight_concealed(&sneaking, &NO_SENSES, Structured));

    // Hidden: concealed from bare eyes, revealed by detect-hidden OR acute vision.
    assert!(sight_concealed(&hidden(), &NO_SENSES, Structured));
    assert!(!sight_concealed(&hidden(), &detect_hidden, Structured));
    assert!(!sight_concealed(&hidden(), &acute, Structured));

    // Camouflaged: only acute vision beats it.
    let camo = ConcealmentState {
        camouflaged: true,
        ..ConcealmentState::default()
    };
    assert!(sight_concealed(&camo, &NO_SENSES, Wilderness));
    assert!(sight_concealed(&camo, &detect_hidden, Wilderness));
    assert!(!sight_concealed(&camo, &acute, Wilderness));

    // Invisible: only detect-invisibility beats it.
    let invis = ConcealmentState {
        invisible: true,
        ..ConcealmentState::default()
    };
    assert!(sight_concealed(&invis, &NO_SENSES, Structured));
    assert!(!sight_concealed(&invis, &detect_invis, Structured));

    // Duo-dimension is undetectable to sight even with every sense.
    let flat = ConcealmentState {
        duo_dimension: true,
        ..ConcealmentState::default()
    };
    assert!(sight_concealed(&flat, &all, Structured));

    // Faerie fire reveals over every other layer, even hidden+invisible.
    let glow = ConcealmentState {
        hidden: true,
        invisible: true,
        faerie_fire: true,
        ..ConcealmentState::default()
    };
    assert!(!sight_concealed(&glow, &NO_SENSES, Structured));
}

#[test]
fn detect_hidden_is_terrain_profiled() {
    // CF-factual (#1600): DETECT HIDDEN reveals a hidden target in structured
    // terrain (cities/roads/underground) but is too weak in the wilds; ACUTE
    // VISION is the wilderness counter and pierces hidden anywhere.
    use TerrainProfile::{Structured, Wilderness};
    let detect_hidden = ObserverSenses {
        detect_hidden: true,
        ..NO_SENSES
    };
    let acute = ObserverSenses {
        acute_vision: true,
        ..NO_SENSES
    };

    // Plain detect-hidden: effective in a city, blind in the wilderness.
    assert!(!sight_concealed(&hidden(), &detect_hidden, Structured));
    assert!(sight_concealed(&hidden(), &detect_hidden, Wilderness));

    // Acute vision pierces hidden regardless of terrain.
    assert!(!sight_concealed(&hidden(), &acute, Structured));
    assert!(!sight_concealed(&hidden(), &acute, Wilderness));

    // End-to-end through the resolver: a detect-hidden guard loses the thief in
    // the wild but a ranger with acute vision still spots them.
    let mut wild_thief = target("thief_xaseth_hidden", 0, 3, hidden());
    wild_thief.terrain = Wilderness;
    let guard = observer("city_guard", 0, 0, detect_hidden);
    let ranger = observer("ranger", 0, 0, acute);
    let guard_ctx =
        resolve_observer_context(&guard, std::slice::from_ref(&wild_thief), &[], 1, 1).unwrap();
    let ranger_ctx = resolve_observer_context(&ranger, &[wild_thief], &[], 1, 1).unwrap();
    assert!(guard_ctx.is_empty(), "detect-hidden must fail in the wilds");
    assert_eq!(
        ranger_ctx.sight.len(),
        1,
        "acute vision is the wild counter"
    );
}

#[test]
fn direction_octants() {
    let o = pos(0, 0);
    assert_eq!(direction_of(o, pos(0, 0)), PerceptDirection::Here);
    assert_eq!(direction_of(o, pos(0, 5)), PerceptDirection::North);
    assert_eq!(direction_of(o, pos(0, -5)), PerceptDirection::South);
    assert_eq!(direction_of(o, pos(5, 0)), PerceptDirection::East);
    assert_eq!(direction_of(o, pos(-5, 0)), PerceptDirection::West);
    assert_eq!(direction_of(o, pos(5, 5)), PerceptDirection::NorthEast);
    assert_eq!(direction_of(o, pos(-5, 5)), PerceptDirection::NorthWest);
    assert_eq!(direction_of(o, pos(5, -5)), PerceptDirection::SouthEast);
    assert_eq!(direction_of(o, pos(-5, -5)), PerceptDirection::SouthWest);
}

#[test]
fn rough_distance_bands() {
    let range = fp(10);
    assert_eq!(rough_distance(fp(1), range), RoughDistance::Adjacent);
    assert_eq!(rough_distance(fp(3), range), RoughDistance::Near);
    assert_eq!(rough_distance(fp(5), range), RoughDistance::Medium);
    assert_eq!(rough_distance(fp(7), range), RoughDistance::Far);
    assert_eq!(rough_distance(fp(10), range), RoughDistance::Distant);
}

#[test]
fn heard_and_hidden_yields_sound_only_no_identity() {
    // EDGE: an entity that is hidden (blocks sight without detect) but noisy
    // (not sneaking) is HEARD but not SEEN by a non-detector.
    let obs = observer("guard", 0, 0, NO_SENSES);
    let mut thief = target("thief_xaseth_hidden", 0, 3, hidden());
    thief.emits_sound = true;
    thief.sound_kind = SoundKind::Movement;

    let ctx = resolve_observer_context(&obs, &[thief], &[], 7, 42).unwrap();
    assert!(ctx.sight.is_empty(), "hidden entity must not be seen");
    assert_eq!(ctx.sound.len(), 1, "noisy entity must be heard");
    assert_eq!(ctx.sound[0].direction, PerceptDirection::North);
    assert_eq!(ctx.sound[0].kind, SoundKind::Movement);
    assert!(ctx.magic.is_empty());

    // Byte-level identity absence: the id appears nowhere in the serialized
    // context, because SoundPercept has no id field at all.
    let json = serde_json::to_string(&ctx).unwrap();
    assert!(
        !json.contains("thief_xaseth_hidden"),
        "identity leaked through hearing: {json}"
    );
    // Aggro ignores heard-but-unseen targets.
    assert!(!ctx.aggro.aggroed);
    assert_eq!(ctx.aggro.reason, AggroReason::NoVisibleHostile);
}

#[test]
fn faerie_fire_glow_is_seen_despite_hidden() {
    // EDGE: faerie fire forces a visual percept even for a non-detector.
    let obs = observer("guard", 0, 0, NO_SENSES);
    let mut lit = target(
        "thief_xaseth_hidden",
        0,
        3,
        ConcealmentState {
            hidden: true,
            faerie_fire: true,
            ..ConcealmentState::default()
        },
    );
    lit.magic_aura = true;
    lit.magic_aura_kind = MagicAura::Glow;

    let ctx = resolve_observer_context(&obs, &[lit], &[], 7, 42).unwrap();
    assert_eq!(ctx.sight.len(), 1, "faerie fire must be seen");
    assert_eq!(ctx.sight[0].entity_id, "thief_xaseth_hidden");
    // A non-detector has no detect-magic, so no magic percept despite the aura.
    assert!(ctx.magic.is_empty());
    let json = serde_json::to_string(&ctx).unwrap();
    assert!(json.contains("thief_xaseth_hidden"));
}

#[test]
fn observer_with_no_channels_perceives_nothing() {
    // EDGE: zeroed sense ranges => empty context regardless of the target.
    let mut blind = observer("statue", 0, 0, NO_SENSES);
    blind.sight_range_fp = 0;
    blind.hearing_range_fp = 0;
    let mut thief = target("thief_xaseth_hidden", 0, 3, ConcealmentState::default());
    thief.emits_sound = true;

    let ctx = resolve_observer_context(&blind, &[thief], &[], 1, 1).unwrap();
    assert!(
        ctx.is_empty(),
        "observer with no channels must perceive nothing"
    );
    assert_eq!(ctx.aggro.reason, AggroReason::NoVisibleHostile);
}

#[test]
fn detector_sees_hidden_non_detector_does_not() {
    let detector = observer(
        "detective",
        0,
        0,
        ObserverSenses {
            detect_hidden: true,
            ..NO_SENSES
        },
    );
    let non_detector = observer("recruit", 0, 0, NO_SENSES);
    let thief = target("thief_xaseth_hidden", 0, 3, hidden());

    let seen =
        resolve_observer_context(&detector, std::slice::from_ref(&thief), &[], 1, 1).unwrap();
    assert_eq!(seen.sight.len(), 1);
    assert!(seen.aggro.aggroed);
    assert_eq!(seen.aggro.reason, AggroReason::VisibleHostileInThreat);

    let unseen = resolve_observer_context(&non_detector, &[thief], &[], 1, 1).unwrap();
    assert!(unseen.is_empty());
}

#[test]
fn aggro_out_of_threat_reports_target_without_engaging() {
    // Visible but beyond threat range (target at 8, threat at 6): known, not engaged.
    let obs = observer("guard", 0, 0, NO_SENSES);
    let thief = target("thief_xaseth_hidden", 0, 8, ConcealmentState::default());
    let ctx = resolve_observer_context(&obs, &[thief], &[], 1, 1).unwrap();
    assert_eq!(ctx.sight.len(), 1);
    assert!(!ctx.aggro.aggroed);
    assert_eq!(ctx.aggro.reason, AggroReason::VisibleHostileOutOfThreat);
    assert_eq!(
        ctx.aggro.target_entity_id.as_deref(),
        Some("thief_xaseth_hidden")
    );
}

#[test]
fn agent_context_omits_unseen_identity() {
    let non_detector = observer("recruit", 0, 0, NO_SENSES);
    let mut thief = target("thief_xaseth_hidden", 0, 3, hidden());
    thief.emits_sound = true;
    let ctx = resolve_observer_context(&non_detector, &[thief], &[], 1, 1).unwrap();

    let agent = build_agent_perception_context(&ctx);
    assert!(agent.visible_entities.is_empty());
    assert_eq!(agent.perceived_facts.len(), 1, "only the heard fact");
    assert!(agent.perceived_facts[0].starts_with("hear "));
    let json = serde_json::to_string(&agent).unwrap();
    assert!(
        !json.contains("thief_xaseth_hidden"),
        "agent context leaked unseen identity: {json}"
    );
}

#[test]
fn gauntlet_integrity_and_tamper_detection() {
    let detector = observer(
        "detective",
        0,
        0,
        ObserverSenses {
            detect_hidden: true,
            ..NO_SENSES
        },
    );
    let non_detector = observer("recruit", 1, 1, NO_SENSES);
    let thief = target("thief_xaseth_hidden", 0, 3, hidden());

    let report = run_perception_gauntlet(
        "gauntlet-1624",
        "thief_xaseth_hidden",
        &[detector, non_detector],
        &[thief],
        &[],
        9,
        123,
    )
    .unwrap();
    verify_gauntlet_integrity(&report).unwrap();

    // Tamper: flip a fingerprint and prove the check catches it.
    let mut tampered = report.clone();
    tampered.observers[0].fnv1a64 = "deadbeef".to_string();
    assert!(verify_observer_context_integrity(&tampered.observers[0]).is_err());
    assert!(verify_gauntlet_integrity(&tampered).is_err());
}

#[test]
fn verdict_cache_serves_hits_and_invalidates() {
    // #1600: the per-observer verdict is cached and re-resolved only when the
    // world it was computed against changes. Proves hit/miss accounting and both
    // invalidation signals (explicit generation bump + sim_state_hash change),
    // and that a cached verdict is byte-identical to a fresh resolve.
    let detector = observer(
        "detective",
        0,
        0,
        ObserverSenses {
            detect_hidden: true,
            ..NO_SENSES
        },
    );
    let thief = target("thief_xaseth_hidden", 0, 3, hidden());
    let targets = std::slice::from_ref(&thief);

    let mut cache = PerceptionVerdictCache::new();
    assert!(cache.is_empty());

    // First lookup: MISS, resolves and stores.
    let first = cache
        .resolve_cached(&detector, targets, &[], 1, 100)
        .unwrap();
    assert_eq!((cache.hits(), cache.misses()), (0, 1));
    assert_eq!(first.sight.len(), 1);
    // Must equal a direct resolve (cache is a memo, not a mutation).
    let direct = resolve_observer_context(&detector, targets, &[], 1, 100).unwrap();
    assert_eq!(first, direct);

    // Same generation + same sim_state_hash: HIT, no re-resolve.
    let second = cache
        .resolve_cached(&detector, targets, &[], 1, 100)
        .unwrap();
    assert_eq!((cache.hits(), cache.misses()), (1, 1));
    assert_eq!(second.fnv1a64, first.fnv1a64);

    // Explicit invalidation (terrain/light change): next lookup MISSES.
    cache.invalidate_all();
    let _ = cache
        .resolve_cached(&detector, targets, &[], 1, 100)
        .unwrap();
    assert_eq!((cache.hits(), cache.misses()), (1, 2));

    // Changed sim_state_hash self-invalidates even without an explicit bump.
    let _ = cache
        .resolve_cached(&detector, targets, &[], 2, 200)
        .unwrap();
    assert_eq!((cache.hits(), cache.misses()), (1, 3));
    // ...and now that (gen, hash) pair hits.
    let _ = cache
        .resolve_cached(&detector, targets, &[], 2, 200)
        .unwrap();
    assert_eq!((cache.hits(), cache.misses()), (2, 3));
    assert_eq!(cache.len(), 1, "one observer -> one live entry");
}

#[test]
fn magic_channel_requires_detect_magic() {
    let seer = observer(
        "mage",
        0,
        0,
        ObserverSenses {
            detect_invisibility: true,
            detect_magic: true,
            ..NO_SENSES
        },
    );
    let mut invis = target(
        "thief_xaseth_hidden",
        0,
        3,
        ConcealmentState {
            invisible: true,
            ..ConcealmentState::default()
        },
    );
    invis.magic_aura = true;
    invis.magic_aura_kind = MagicAura::Concealment;

    let ctx = resolve_observer_context(&seer, &[invis], &[], 1, 1).unwrap();
    // Detect-invis reveals sight; detect-magic adds a coarse aura percept.
    assert_eq!(ctx.sight.len(), 1);
    assert_eq!(ctx.magic.len(), 1);
    assert_eq!(ctx.magic[0].aura, MagicAura::Concealment);
}
