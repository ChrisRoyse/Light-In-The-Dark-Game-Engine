//! FSV: NPC & Calyx-agent perception parity (#1624).
//!
//! A scripted hidden/sneaking thief walks a gauntlet of detector and
//! non-detector observers. Each observer's percept context is resolved through
//! the same per-observer, per-sense-channel pipeline (#1600) a human client
//! would get, persisted to a REAL Aster vault, and READ BACK. The proof is not a
//! return value — it is the persisted bytes:
//!
//!   * detector mob: the thief is PRESENT as a sight percept (id in the bytes);
//!   * non-detector mob: the thief is byte-ABSENT from the context and from the
//!     agent-facing context built from it (identity cannot leak);
//!   * no-channel observer: empty context.
//!
//! Edge scenarios prove the channel rules: heard-and-hidden yields a sound
//! percept only (no identity); faerie-fire glow yields a sight percept despite
//! hidden. Fails LOUD via structured EngineError on any mismatch.

use litd_engine::{
    EngineError,
    ai::{
        AggroReason, ConcealmentState, MagicAura, ObserverPerceptContext, ObserverSenses,
        PerceptObserverInput, PerceptTargetInput, PerceptionGauntletReport, PerceptionVerdictCache,
        SoundKind, TerrainProfile, build_agent_perception_context, load_percept_gauntlet_json,
        run_perception_gauntlet, write_percept_gauntlet_json,
    },
    fsv_artifacts::begin_issue_run,
    math::FixedVec3,
    nav::NavCellCoord,
    sim::SimBodyId,
};
use serde_json::{Value, json};

const SUBJECT: &str = "thief_xaseth_hidden";

fn fp(tiles: i64) -> i64 {
    tiles << 32
}

fn pos(x: i32, z: i32) -> FixedVec3 {
    FixedVec3::from_i32s(x, 0, z)
}

fn observer(
    id: &str,
    body: u32,
    x: i32,
    z: i32,
    sight: i64,
    hearing: i64,
    senses: ObserverSenses,
) -> PerceptObserverInput {
    PerceptObserverInput {
        id: id.to_string(),
        body_id: SimBodyId::from_raw(body),
        faction: "town_guard".to_string(),
        position: pos(x, z),
        nav_cell: NavCellCoord::new(x, z),
        sight_range_fp: fp(sight),
        hearing_range_fp: fp(hearing),
        attack_range_fp: fp(1),
        threat_range_fp: fp(6),
        senses,
    }
}

fn thief(
    x: i32,
    z: i32,
    concealment: ConcealmentState,
    noisy: bool,
    aura: bool,
) -> PerceptTargetInput {
    thief_in(x, z, concealment, noisy, aura, TerrainProfile::Structured)
}

fn thief_in(
    x: i32,
    z: i32,
    concealment: ConcealmentState,
    noisy: bool,
    aura: bool,
    terrain: TerrainProfile,
) -> PerceptTargetInput {
    PerceptTargetInput {
        id: SUBJECT.to_string(),
        body_id: SimBodyId::from_raw(99),
        faction: "thieves_guild".to_string(),
        position: pos(x, z),
        nav_cell: NavCellCoord::new(x, z),
        alive: true,
        concealment,
        terrain,
        emits_sound: noisy,
        sound_kind: SoundKind::Movement,
        magic_aura: aura,
        magic_aura_kind: MagicAura::Glow,
    }
}

const NONE: ObserverSenses = ObserverSenses {
    detect_hidden: false,
    detect_invisibility: false,
    acute_vision: false,
    detect_magic: false,
};

fn detect_hidden() -> ObserverSenses {
    ObserverSenses {
        detect_hidden: true,
        ..NONE
    }
}

fn acute_vision() -> ObserverSenses {
    ObserverSenses {
        acute_vision: true,
        ..NONE
    }
}

fn hidden_sneaking() -> ConcealmentState {
    ConcealmentState {
        hidden: true,
        sneaking: true,
        ..ConcealmentState::default()
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let run = begin_issue_run("issue1624_perception_parity")?;

    // --- Primary gauntlet: a silent, sneaking, hidden thief past 3 observers ---
    let observers = vec![
        observer("mob.detector_hound", 1, 0, 0, 10, 10, detect_hidden()),
        observer("mob.blind_recruit", 2, 0, 0, 10, 10, NONE),
        observer("mob.stone_statue", 3, 0, 0, 0, 0, NONE), // no channels at all
    ];
    let subject = thief(0, 3, hidden_sneaking(), false, false);
    let primary = run_perception_gauntlet(
        "issue1624-primary",
        SUBJECT,
        &observers,
        std::slice::from_ref(&subject),
        &[],
        7,
        4242,
    )?;

    // Persist to a REAL Aster vault and read the bytes back (source of truth).
    let vault = run.artifact_dir("percept-vault-primary")?;
    let stored = write_percept_gauntlet_json(&vault, &primary)?;
    let readback = load_percept_gauntlet_json(&vault)?;
    if readback.report != primary {
        return Err(mismatch("primary.readback", "stored report != authored report").into());
    }

    let detector = context_for(&readback.report, "mob.detector_hound")?;
    let recruit = context_for(&readback.report, "mob.blind_recruit")?;
    let statue = context_for(&readback.report, "mob.stone_statue")?;

    // Detector: subject SEEN, aggroed, id present in the persisted bytes.
    require(detector.sight.len() == 1, "detector.sight_count")?;
    require(detector.sight[0].entity_id == SUBJECT, "detector.sight_id")?;
    require(detector.aggro.aggroed, "detector.aggroed")?;
    require(
        detector.aggro.reason == AggroReason::VisibleHostileInThreat,
        "detector.reason",
    )?;
    require(
        context_bytes(detector)?.contains(SUBJECT),
        "detector.id_present",
    )?;

    // Non-detector: NOTHING. Byte-level absence of identity, not a flag.
    require(recruit.is_empty(), "recruit.empty")?;
    require(
        recruit.aggro.reason == AggroReason::NoVisibleHostile,
        "recruit.no_aggro",
    )?;
    require(
        !context_bytes(recruit)?.contains(SUBJECT),
        "recruit.id_absent",
    )?;
    let recruit_agent = agent_bytes(recruit)?;
    require(!recruit_agent.contains(SUBJECT), "recruit.agent_id_absent")?;

    // No-channel observer: empty context.
    require(statue.is_empty(), "statue.empty")?;
    require(
        !context_bytes(statue)?.contains(SUBJECT),
        "statue.id_absent",
    )?;

    // --- Edge: heard AND hidden -> sound percept only, no identity ---
    let noisy = thief(0, 3, hidden_sneaking_but_noisy(), true, false);
    let heard = single_context(
        "issue1624-heard",
        observer("mob.listener", 4, 0, 0, 10, 10, NONE),
        &noisy,
    )?;
    require(heard.sight.is_empty(), "heard.no_sight")?;
    require(heard.sound.len() == 1, "heard.sound_count")?;
    require(heard.magic.is_empty(), "heard.no_magic")?;
    require(!context_bytes(&heard)?.contains(SUBJECT), "heard.id_absent")?;

    // --- Edge: faerie-fire glow -> visual percept despite hidden ---
    let lit = thief(
        0,
        3,
        ConcealmentState {
            hidden: true,
            faerie_fire: true,
            ..ConcealmentState::default()
        },
        false,
        true,
    );
    let glow = single_context(
        "issue1624-glow",
        observer("mob.witness", 5, 0, 0, 10, 10, NONE),
        &lit,
    )?;
    require(glow.sight.len() == 1, "glow.sight_count")?;
    require(glow.sight[0].entity_id == SUBJECT, "glow.sight_id")?;
    require(context_bytes(&glow)?.contains(SUBJECT), "glow.id_present")?;

    // --- Edge: terrain-profiled DETECT HIDDEN (#1600) ---
    // The same hidden thief in the WILDERNESS: a detect-hidden guard loses them
    // (the sense is too weak in the wilds), but a ranger with acute vision — the
    // wilderness counter-sense — still spots them.
    let wild_thief = thief_in(
        0,
        3,
        hidden_sneaking_but_noisy(),
        false,
        false,
        TerrainProfile::Wilderness,
    );
    let wild_guard = single_context(
        "issue1624-wild-guard",
        observer("mob.wild_guard", 6, 0, 0, 10, 10, detect_hidden()),
        &wild_thief,
    )?;
    let wild_ranger = single_context(
        "issue1624-wild-ranger",
        observer("mob.wild_ranger", 7, 0, 0, 10, 10, acute_vision()),
        &wild_thief,
    )?;
    require(wild_guard.is_empty(), "wild_guard.blind_in_wilds")?;
    require(
        !context_bytes(&wild_guard)?.contains(SUBJECT),
        "wild_guard.id_absent",
    )?;
    require(wild_ranger.sight.len() == 1, "wild_ranger.sees")?;
    require(
        wild_ranger.sight[0].entity_id == SUBJECT,
        "wild_ranger.sight_id",
    )?;

    // --- #1600 per-(O,E) verdict cache: hit/miss + invalidation in reality ---
    let mut cache = PerceptionVerdictCache::new();
    let cache_observer = observer("mob.detector_hound", 1, 0, 0, 10, 10, detect_hidden());
    // Miss, then hit for the same (generation, sim_state_hash).
    let cached_first = cache.resolve_cached(
        &cache_observer,
        std::slice::from_ref(&subject),
        &[],
        7,
        4242,
    )?;
    let _ = cache.resolve_cached(
        &cache_observer,
        std::slice::from_ref(&subject),
        &[],
        7,
        4242,
    )?;
    require(
        cache.hits() == 1 && cache.misses() == 1,
        "cache.hit_after_miss",
    )?;
    require(cached_first.sight.len() == 1, "cache.verdict_seen")?;
    require(cached_first == *detector, "cache.matches_resolver")?;
    // A world change (generation bump) forces a re-resolve.
    cache.invalidate_all();
    let _ = cache.resolve_cached(
        &cache_observer,
        std::slice::from_ref(&subject),
        &[],
        7,
        4242,
    )?;
    require(
        cache.hits() == 1 && cache.misses() == 2,
        "cache.invalidated",
    )?;

    let report = json!({
        "schema": "litd.issue1624.perception_parity_fsv.v1",
        "issue": 1624,
        "covers_issues": [1624, 1600, 1599, 1548],
        "source_of_truth": {
            "report_path": run.report_path().display().to_string(),
            "vault_dir": vault.display().to_string(),
            "gauntlet_sha256": stored.sha256,
            "gauntlet_fnv1a64": stored.fnv1a64,
            "gauntlet_bytes": stored.bytes,
        },
        "primary": {
            "detector": summarize(detector),
            "non_detector": summarize(recruit),
            "no_channel": summarize(statue),
        },
        "verdict_cache": {
            "hits": cache.hits(),
            "misses": cache.misses(),
            "hit_after_miss": cache.hits() == 1 && cache.misses() == 2,
            "live_entries": cache.len(),
        },
        "edges": [
            {"case": "heard_and_hidden", "sound_only": heard.sight.is_empty() && heard.sound.len() == 1, "id_absent": !context_bytes(&heard)?.contains(SUBJECT)},
            {"case": "faerie_fire_glow", "seen_despite_hidden": glow.sight.len() == 1, "id_present": context_bytes(&glow)?.contains(SUBJECT)},
            {"case": "no_sense_channels", "empty_context": statue.is_empty()},
            {"case": "terrain_profiled_detect_hidden", "detect_hidden_blind_in_wilds": wild_guard.is_empty(), "acute_vision_sees_in_wilds": wild_ranger.sight.len() == 1},
        ],
        "all_cases_passed": true,
    });
    let written = run.write_report(&report)?;
    println!(
        "ISSUE1624_PERCEPTION_PARITY_FSV report={} sha256={} gauntlet_sha256={} detector_sees={} non_detector_empty={} statue_empty={} ALL CASES PASSED",
        written.path.display(),
        written.sha256,
        stored.sha256,
        detector.sight.len(),
        recruit.is_empty(),
        statue.is_empty(),
    );
    Ok(())
}

fn hidden_sneaking_but_noisy() -> ConcealmentState {
    // Hidden (blocks sight) but NOT sneaking at the sound layer: the harness
    // drives emits_sound=true to model a hidden mover making an audible action.
    ConcealmentState {
        hidden: true,
        ..ConcealmentState::default()
    }
}

fn single_context(
    gauntlet_id: &str,
    observer: PerceptObserverInput,
    target: &PerceptTargetInput,
) -> Result<ObserverPerceptContext, EngineError> {
    let report = run_perception_gauntlet(
        gauntlet_id,
        SUBJECT,
        std::slice::from_ref(&observer),
        std::slice::from_ref(target),
        &[],
        7,
        4242,
    )?;
    report
        .observers
        .into_iter()
        .next()
        .ok_or_else(|| mismatch(gauntlet_id, "gauntlet produced no observer context"))
}

fn context_for<'a>(
    report: &'a PerceptionGauntletReport,
    observer_id: &str,
) -> Result<&'a ObserverPerceptContext, EngineError> {
    report
        .observers
        .iter()
        .find(|context| context.observer_id == observer_id)
        .ok_or_else(|| mismatch("context_for", observer_id))
}

fn context_bytes(context: &ObserverPerceptContext) -> Result<String, EngineError> {
    serde_json::to_string(context).map_err(|error| EngineError::SerializationFailed {
        format: "json",
        reason: format!("serialize observer context: {error}"),
    })
}

fn agent_bytes(context: &ObserverPerceptContext) -> Result<String, EngineError> {
    let agent = build_agent_perception_context(context);
    serde_json::to_string(&agent).map_err(|error| EngineError::SerializationFailed {
        format: "json",
        reason: format!("serialize agent context: {error}"),
    })
}

fn summarize(context: &ObserverPerceptContext) -> Value {
    json!({
        "observer_id": context.observer_id,
        "sight_ids": context.sight.iter().map(|p| p.entity_id.clone()).collect::<Vec<_>>(),
        "sound_count": context.sound.len(),
        "magic_count": context.magic.len(),
        "aggro_target": context.aggro.target_entity_id,
        "aggro_reason": context.aggro.reason,
        "is_empty": context.is_empty(),
    })
}

fn require(condition: bool, field: &str) -> Result<(), EngineError> {
    if condition {
        return Ok(());
    }
    Err(mismatch(field, "FSV assertion failed"))
}

fn mismatch(field: &str, reason: &str) -> EngineError {
    EngineError::AiInvalidConfig {
        field: format!("issue1624.fsv.{field}"),
        reason: reason.to_string(),
    }
}
