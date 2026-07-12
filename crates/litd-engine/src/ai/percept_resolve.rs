//! Per-observer, per-sense-channel perception resolution — the minimal honest
//! core of #1600, and the parity substrate for #1624.
//!
//! `resolve_observer_context` answers, for one observer against the whole world:
//! which entities do I SEE (full identity), which do I HEAR (direction + rough
//! distance only), which magical auras do I SENSE — and, from the sight channel
//! alone, do I aggro. `run_perception_gauntlet` runs a roster of observers
//! against one concealed subject and assembles the persisted report.
//!
//! Nothing here reads the sim mid-resolution: it consumes an immutable truth
//! snapshot (`PerceptTargetInput` / `PerceptObserverInput`) and emits percepts.

use crate::{EngineError, math::FixedVec3};

use super::{
    blackboard::invalid_config,
    percept_hash::{compute_gauntlet_fnv1a64, compute_observer_context_fnv1a64},
    percept_types::{
        AI_AGENT_PERCEPTION_CONTEXT_SCHEMA, AI_PERCEPT_CONTEXT_SCHEMA, AI_PERCEPT_GAUNTLET_SCHEMA,
        AgentPerceptionContext, AggroDecision, AggroReason, ConcealmentState, MagicPercept,
        ObserverPerceptContext, ObserverSenses, PerceptDirection, PerceptObserverInput,
        PerceptTargetInput, PerceptionGauntletReport, RoughDistance, SightPercept, SoundPercept,
        TerrainProfile,
    },
    perception::PerceptionBlocker,
    perception_spatial::{PerceptionBlockerGrid, line_of_sight, manhattan_xz_fp},
};

/// Resolve one observer's percepts against every target in the world truth.
///
/// `targets` is the authoritative entity set; each channel is filtered
/// independently per the concealment model (#1599) and the observer's senses.
pub fn resolve_observer_context(
    observer: &PerceptObserverInput,
    targets: &[PerceptTargetInput],
    blockers: &[PerceptionBlocker],
    tick: u64,
    sim_state_hash: u64,
) -> Result<ObserverPerceptContext, EngineError> {
    validate_observer(observer)?;
    let grid = PerceptionBlockerGrid::build(blockers)?;
    let mut sorted: Vec<&PerceptTargetInput> = targets.iter().collect();
    sorted.sort_by(|left, right| left.id.cmp(&right.id));

    let mut sight = Vec::new();
    let mut sound = Vec::new();
    let mut magic = Vec::new();

    for target in sorted {
        validate_target(target)?;
        if !target.alive || target.body_id == observer.body_id || target.faction == observer.faction
        {
            continue;
        }
        let distance_fp = manhattan_xz_fp(observer.position, target.position)?;
        let direction = direction_of(observer.position, target.position);

        // --- Sight channel: full identity when visible ---
        if !sight_concealed(&target.concealment, &observer.senses, target.terrain)
            && distance_fp <= observer.sight_range_fp
            && line_of_sight(observer.nav_cell, target.nav_cell, &grid)?
        {
            sight.push(SightPercept {
                entity_id: target.id.clone(),
                body_id: target.body_id,
                faction: target.faction.clone(),
                nav_cell: target.nav_cell,
                distance_fp,
                distance_band: rough_distance(distance_fp, observer.sight_range_fp),
                direction,
                in_attack_range: distance_fp <= observer.attack_range_fp,
                in_threat_range: distance_fp <= observer.threat_range_fp,
            });
        }

        // --- Sound channel: coarse, no identity ---
        // Silence is decided at the source: sneaking/quiet movement clear
        // `emits_sound`; a flat (duo-dimension) mover is undetectable.
        if target.emits_sound
            && !target.concealment.duo_dimension
            && distance_fp <= observer.hearing_range_fp
        {
            sound.push(SoundPercept {
                direction,
                distance_band: rough_distance(distance_fp, observer.hearing_range_fp),
                kind: target.sound_kind,
            });
        }

        // --- Magic channel: coarse aura, no identity ---
        // Detect-magic senses a magical effect (invisibility, faerie glow, spell
        // aura). Range is the observer's sight range.
        if target.magic_aura
            && observer.senses.detect_magic
            && distance_fp <= observer.sight_range_fp
        {
            magic.push(MagicPercept {
                direction,
                distance_band: rough_distance(distance_fp, observer.sight_range_fp),
                aura: target.magic_aura_kind,
            });
        }
    }

    sight.sort_by(|left, right| {
        (left.distance_fp, left.entity_id.as_str())
            .cmp(&(right.distance_fp, right.entity_id.as_str()))
    });
    sound.sort_by(|left, right| {
        (left.direction, left.distance_band, left.kind).cmp(&(
            right.direction,
            right.distance_band,
            right.kind,
        ))
    });
    magic.sort_by(|left, right| {
        (left.direction, left.distance_band, left.aura).cmp(&(
            right.direction,
            right.distance_band,
            right.aura,
        ))
    });

    let aggro = aggro_decision(&sight);
    let mut context = ObserverPerceptContext {
        schema: AI_PERCEPT_CONTEXT_SCHEMA.to_string(),
        observer_id: observer.id.clone(),
        observer_body_id: observer.body_id,
        faction: observer.faction.clone(),
        tick,
        sim_state_hash,
        senses: observer.senses,
        sight,
        sound,
        magic,
        aggro,
        fnv1a64: String::new(),
    };
    context.fnv1a64 = compute_observer_context_fnv1a64(&context);
    Ok(context)
}

/// Run a scripted gauntlet: every observer resolves its own context against the
/// same world truth, then the contexts are assembled into a persisted report.
pub fn run_perception_gauntlet(
    gauntlet_id: impl Into<String>,
    subject_entity_id: impl Into<String>,
    observers: &[PerceptObserverInput],
    targets: &[PerceptTargetInput],
    blockers: &[PerceptionBlocker],
    tick: u64,
    sim_state_hash: u64,
) -> Result<PerceptionGauntletReport, EngineError> {
    let gauntlet_id = gauntlet_id.into();
    let subject_entity_id = subject_entity_id.into();
    if gauntlet_id.trim().is_empty() {
        return invalid_config("gauntlet.gauntlet_id", "gauntlet id must be non-empty");
    }
    if subject_entity_id.trim().is_empty() {
        return invalid_config("gauntlet.subject_entity_id", "subject id must be non-empty");
    }
    if observers.is_empty() {
        return invalid_config("gauntlet.observers", "at least one observer required");
    }
    if !targets.iter().any(|target| target.id == subject_entity_id) {
        return invalid_config(
            "gauntlet.subject_entity_id",
            "subject id must name a target in the world truth",
        );
    }
    let mut resolved = Vec::with_capacity(observers.len());
    for observer in observers {
        resolved.push(resolve_observer_context(
            observer,
            targets,
            blockers,
            tick,
            sim_state_hash,
        )?);
    }
    let mut report = PerceptionGauntletReport {
        schema: AI_PERCEPT_GAUNTLET_SCHEMA.to_string(),
        gauntlet_id,
        tick,
        sim_state_hash,
        subject_entity_id,
        observer_count: resolved.len(),
        observers: resolved,
        fnv1a64: String::new(),
    };
    report.fnv1a64 = compute_gauntlet_fnv1a64(&report);
    Ok(report)
}

/// Build the percept-only agent context. The agent's prompt is assembled from
/// THIS and nothing else — so a concealed entity that produced no percept is
/// byte-absent from the agent's world model.
pub fn build_agent_perception_context(context: &ObserverPerceptContext) -> AgentPerceptionContext {
    let visible_entities = context
        .sight
        .iter()
        .map(|percept| percept.entity_id.clone())
        .collect::<Vec<_>>();
    let mut perceived_facts = Vec::new();
    for percept in &context.sight {
        perceived_facts.push(format!(
            "see {} ({}) {} to the {}",
            percept.entity_id,
            percept.faction,
            band_word(percept.distance_band),
            direction_word(percept.direction),
        ));
    }
    for percept in &context.sound {
        // No identity — a heard footstep names no one.
        perceived_facts.push(format!(
            "hear {} {} to the {}",
            sound_word(percept.kind),
            band_word(percept.distance_band),
            direction_word(percept.direction),
        ));
    }
    for percept in &context.magic {
        perceived_facts.push(format!(
            "sense {} aura {} to the {}",
            aura_word(percept.aura),
            band_word(percept.distance_band),
            direction_word(percept.direction),
        ));
    }
    AgentPerceptionContext {
        schema: AI_AGENT_PERCEPTION_CONTEXT_SCHEMA.to_string(),
        observer_id: context.observer_id.clone(),
        tick: context.tick,
        visible_entities,
        perceived_facts,
        aggro_target: context.aggro.target_entity_id.clone(),
    }
}

/// A target is visually concealed from this observer when a concealment layer
/// defeats the observer's senses. Order matters: faerie fire reveals over every
/// other layer; sneaking alone never conceals physical presence (#1599/#1600).
///
/// `terrain` gates DETECT HIDDEN efficacy (#1600): plain DETECT HIDDEN reveals a
/// `hidden` target only in structured terrain; in the wilderness only ACUTE
/// VISION pierces it. ACUTE VISION also beats `camouflaged` anywhere.
pub fn sight_concealed(
    concealment: &ConcealmentState,
    senses: &ObserverSenses,
    terrain: TerrainProfile,
) -> bool {
    if concealment.duo_dimension {
        return true; // flat: visually undetectable regardless of senses
    }
    if concealment.faerie_fire {
        return false; // glow overrides every other concealment layer
    }
    if concealment.invisible && !senses.detect_invisibility {
        return true;
    }
    if concealment.hidden {
        // ACUTE VISION pierces hidden anywhere; plain DETECT HIDDEN only in
        // structured terrain (cities/roads/underground), never in the wilds.
        let reveals_hidden =
            senses.acute_vision || (senses.detect_hidden && terrain.detect_hidden_effective());
        if !reveals_hidden {
            return true;
        }
    }
    if concealment.camouflaged && !senses.acute_vision {
        return true;
    }
    false
}

/// Mob aggro derived purely from sight percepts: the AI can only target what it
/// has SEEN. `sight` is pre-sorted nearest-first, so the head is the closest
/// visible hostile.
pub fn aggro_decision(sight: &[SightPercept]) -> AggroDecision {
    match sight.first() {
        None => AggroDecision {
            aggroed: false,
            target_entity_id: None,
            target_distance_fp: None,
            in_attack_range: false,
            reason: AggroReason::NoVisibleHostile,
        },
        Some(percept) if percept.in_threat_range => AggroDecision {
            aggroed: true,
            target_entity_id: Some(percept.entity_id.clone()),
            target_distance_fp: Some(percept.distance_fp),
            in_attack_range: percept.in_attack_range,
            reason: AggroReason::VisibleHostileInThreat,
        },
        Some(percept) => AggroDecision {
            aggroed: false,
            target_entity_id: Some(percept.entity_id.clone()),
            target_distance_fp: Some(percept.distance_fp),
            in_attack_range: percept.in_attack_range,
            reason: AggroReason::VisibleHostileOutOfThreat,
        },
    }
}

/// Eight-point compass heading from `from` to `to`. Components within ~2x of each
/// other read as a diagonal; a dominant axis reads as a cardinal.
pub fn direction_of(from: FixedVec3, to: FixedVec3) -> PerceptDirection {
    let dx = to.x.raw() as i128 - from.x.raw() as i128;
    let dz = to.z.raw() as i128 - from.z.raw() as i128;
    if dx == 0 && dz == 0 {
        return PerceptDirection::Here;
    }
    let ax = dx.abs();
    let az = dz.abs();
    let strong_x = ax > az * 2; // dominant east/west -> suppress north/south
    let strong_z = az > ax * 2; // dominant north/south -> suppress east/west
    let north = dz > 0 && !strong_x;
    let south = dz < 0 && !strong_x;
    let east = dx > 0 && !strong_z;
    let west = dx < 0 && !strong_z;
    match (north, south, east, west) {
        (true, _, true, _) => PerceptDirection::NorthEast,
        (true, _, _, true) => PerceptDirection::NorthWest,
        (_, true, true, _) => PerceptDirection::SouthEast,
        (_, true, _, true) => PerceptDirection::SouthWest,
        (true, _, _, _) => PerceptDirection::North,
        (_, true, _, _) => PerceptDirection::South,
        (_, _, true, _) => PerceptDirection::East,
        (_, _, _, true) => PerceptDirection::West,
        _ => PerceptDirection::Here,
    }
}

/// Bucket a fixed-point distance into a coarse band relative to the sensing
/// range. Only ever called with `distance <= range`, so `range > 0`.
pub fn rough_distance(distance_fp: i64, range_fp: i64) -> RoughDistance {
    if range_fp <= 0 {
        return RoughDistance::Distant;
    }
    // Compare distance*5 to range to avoid fractional math: 0-20-40-60-80-100%.
    let scaled = (distance_fp as i128) * 5;
    let range = range_fp as i128;
    if scaled <= range {
        RoughDistance::Adjacent
    } else if scaled <= range * 2 {
        RoughDistance::Near
    } else if scaled <= range * 3 {
        RoughDistance::Medium
    } else if scaled <= range * 4 {
        RoughDistance::Far
    } else {
        RoughDistance::Distant
    }
}

fn validate_observer(observer: &PerceptObserverInput) -> Result<(), EngineError> {
    if observer.id.trim().is_empty() {
        return invalid_config("observer.id", "observer id must be non-empty");
    }
    if observer.faction.trim().is_empty() {
        return invalid_config("observer.faction", "observer faction must be non-empty");
    }
    if observer.sight_range_fp < 0
        || observer.hearing_range_fp < 0
        || observer.attack_range_fp < 0
        || observer.threat_range_fp < 0
    {
        return invalid_config("observer.range", "sense ranges must be non-negative");
    }
    Ok(())
}

fn validate_target(target: &PerceptTargetInput) -> Result<(), EngineError> {
    if target.id.trim().is_empty() {
        return invalid_config("target.id", "target id must be non-empty");
    }
    if target.faction.trim().is_empty() {
        return invalid_config("target.faction", "target faction must be non-empty");
    }
    Ok(())
}

fn direction_word(direction: PerceptDirection) -> &'static str {
    match direction {
        PerceptDirection::Here => "here",
        PerceptDirection::North => "north",
        PerceptDirection::NorthEast => "northeast",
        PerceptDirection::East => "east",
        PerceptDirection::SouthEast => "southeast",
        PerceptDirection::South => "south",
        PerceptDirection::SouthWest => "southwest",
        PerceptDirection::West => "west",
        PerceptDirection::NorthWest => "northwest",
    }
}

fn band_word(band: RoughDistance) -> &'static str {
    match band {
        RoughDistance::Adjacent => "adjacent",
        RoughDistance::Near => "near",
        RoughDistance::Medium => "at medium range",
        RoughDistance::Far => "far",
        RoughDistance::Distant => "in the distance",
    }
}

fn sound_word(kind: super::percept_types::SoundKind) -> &'static str {
    use super::percept_types::SoundKind;
    match kind {
        SoundKind::Movement => "movement",
        SoundKind::Combat => "fighting",
        SoundKind::Vocal => "a voice",
    }
}

fn aura_word(aura: super::percept_types::MagicAura) -> &'static str {
    use super::percept_types::MagicAura;
    match aura {
        MagicAura::Concealment => "a concealment",
        MagicAura::Glow => "a glowing",
        MagicAura::Generic => "a magical",
    }
}

/// Integrity check for a resolved observer context: schema + recomputed
/// fingerprint. Used at every persistence trust boundary.
pub fn verify_observer_context_integrity(
    context: &ObserverPerceptContext,
) -> Result<(), EngineError> {
    if context.schema != AI_PERCEPT_CONTEXT_SCHEMA {
        return invalid_config(
            "percept.context.schema",
            "unsupported percept context schema",
        );
    }
    let actual = compute_observer_context_fnv1a64(context);
    if context.fnv1a64 != actual {
        return Err(EngineError::AiReadbackMismatch {
            field: "percept_context.fnv1a64".to_string(),
            expected: context.fnv1a64.clone(),
            actual,
        });
    }
    Ok(())
}

/// Integrity check for a gauntlet report: schema, count, per-observer integrity,
/// then the recomputed report fingerprint.
pub fn verify_gauntlet_integrity(report: &PerceptionGauntletReport) -> Result<(), EngineError> {
    if report.schema != AI_PERCEPT_GAUNTLET_SCHEMA {
        return invalid_config("percept.gauntlet.schema", "unsupported gauntlet schema");
    }
    if report.observer_count != report.observers.len() || report.observers.is_empty() {
        return invalid_config(
            "percept.gauntlet.observer_count",
            "observer count must match non-empty observer list",
        );
    }
    for context in &report.observers {
        verify_observer_context_integrity(context)?;
    }
    let actual = compute_gauntlet_fnv1a64(report);
    if report.fnv1a64 != actual {
        return Err(EngineError::AiReadbackMismatch {
            field: "percept_gauntlet.fnv1a64".to_string(),
            expected: report.fnv1a64.clone(),
            actual,
        });
    }
    Ok(())
}
