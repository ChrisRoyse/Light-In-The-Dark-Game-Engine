//! Deterministic FNV-1a fingerprints for percept contexts and gauntlet reports.
//!
//! Mirrors `perception_hash.rs`: every field that distinguishes two states is
//! folded in, so a recomputed hash that matches proves the serialized bytes were
//! not tampered with between write and readback (#800).

use litd_hash::Fnv1a64;

use crate::{nav::NavCellCoord, sim::SimBodyId};

use super::{
    blackboard::update_str,
    percept_types::{
        AggroDecision, MagicAura, MagicPercept, ObserverPerceptContext, ObserverSenses,
        PerceptDirection, PerceptionGauntletReport, RoughDistance, SightPercept, SoundKind,
        SoundPercept,
    },
};

pub fn compute_observer_context_fnv1a64(context: &ObserverPerceptContext) -> String {
    let mut hasher = Fnv1a64::new();
    hash_observer_context(&mut hasher, context);
    hasher.finish_hex()
}

pub fn compute_gauntlet_fnv1a64(report: &PerceptionGauntletReport) -> String {
    let mut hasher = Fnv1a64::new();
    update_str(&mut hasher, &report.schema);
    update_str(&mut hasher, &report.gauntlet_id);
    hasher.update_u64_le(report.tick);
    hasher.update_u64_le(report.sim_state_hash);
    update_str(&mut hasher, &report.subject_entity_id);
    hasher.update_u64_le(report.observer_count as u64);
    for context in &report.observers {
        hash_observer_context(&mut hasher, context);
    }
    hasher.finish_hex()
}

fn hash_observer_context(hasher: &mut Fnv1a64, context: &ObserverPerceptContext) {
    update_str(hasher, &context.schema);
    update_str(hasher, &context.observer_id);
    hash_body(hasher, context.observer_body_id);
    update_str(hasher, &context.faction);
    hasher.update_u64_le(context.tick);
    hasher.update_u64_le(context.sim_state_hash);
    hash_senses(hasher, &context.senses);
    hasher.update_u64_le(context.sight.len() as u64);
    for percept in &context.sight {
        hash_sight(hasher, percept);
    }
    hasher.update_u64_le(context.sound.len() as u64);
    for percept in &context.sound {
        hash_sound(hasher, percept);
    }
    hasher.update_u64_le(context.magic.len() as u64);
    for percept in &context.magic {
        hash_magic(hasher, percept);
    }
    hash_aggro(hasher, &context.aggro);
}

fn hash_senses(hasher: &mut Fnv1a64, senses: &ObserverSenses) {
    hasher.update_u8(u8::from(senses.detect_hidden));
    hasher.update_u8(u8::from(senses.detect_invisibility));
    hasher.update_u8(u8::from(senses.acute_vision));
    hasher.update_u8(u8::from(senses.detect_magic));
}

fn hash_sight(hasher: &mut Fnv1a64, percept: &SightPercept) {
    update_str(hasher, &percept.entity_id);
    hash_body(hasher, percept.body_id);
    update_str(hasher, &percept.faction);
    hash_coord(hasher, percept.nav_cell);
    hasher.update_i64_le(percept.distance_fp);
    hasher.update_u8(band_tag(percept.distance_band));
    hasher.update_u8(direction_tag(percept.direction));
    hasher.update_u8(u8::from(percept.in_attack_range));
    hasher.update_u8(u8::from(percept.in_threat_range));
}

fn hash_sound(hasher: &mut Fnv1a64, percept: &SoundPercept) {
    hasher.update_u8(direction_tag(percept.direction));
    hasher.update_u8(band_tag(percept.distance_band));
    hasher.update_u8(sound_tag(percept.kind));
}

fn hash_magic(hasher: &mut Fnv1a64, percept: &MagicPercept) {
    hasher.update_u8(direction_tag(percept.direction));
    hasher.update_u8(band_tag(percept.distance_band));
    hasher.update_u8(aura_tag(percept.aura));
}

fn hash_aggro(hasher: &mut Fnv1a64, aggro: &AggroDecision) {
    hasher.update_u8(u8::from(aggro.aggroed));
    match &aggro.target_entity_id {
        Some(id) => {
            hasher.update_u8(1);
            update_str(hasher, id);
        }
        None => {
            hasher.update_u8(0);
        }
    }
    match aggro.target_distance_fp {
        Some(distance) => {
            hasher.update_u8(1);
            hasher.update_i64_le(distance);
        }
        None => {
            hasher.update_u8(0);
        }
    }
    hasher.update_u8(u8::from(aggro.in_attack_range));
    hasher.update_u8(aggro_tag(aggro.reason));
}

fn hash_body(hasher: &mut Fnv1a64, body: SimBodyId) {
    hasher.update_u64_le(body.index() as u64);
}

fn hash_coord(hasher: &mut Fnv1a64, coord: NavCellCoord) {
    hasher.update_i64_le(coord.x as i64);
    hasher.update_i64_le(coord.z as i64);
}

fn direction_tag(direction: PerceptDirection) -> u8 {
    match direction {
        PerceptDirection::Here => 0,
        PerceptDirection::North => 1,
        PerceptDirection::NorthEast => 2,
        PerceptDirection::East => 3,
        PerceptDirection::SouthEast => 4,
        PerceptDirection::South => 5,
        PerceptDirection::SouthWest => 6,
        PerceptDirection::West => 7,
        PerceptDirection::NorthWest => 8,
    }
}

fn band_tag(band: RoughDistance) -> u8 {
    match band {
        RoughDistance::Adjacent => 0,
        RoughDistance::Near => 1,
        RoughDistance::Medium => 2,
        RoughDistance::Far => 3,
        RoughDistance::Distant => 4,
    }
}

fn sound_tag(kind: SoundKind) -> u8 {
    match kind {
        SoundKind::Movement => 0,
        SoundKind::Combat => 1,
        SoundKind::Vocal => 2,
    }
}

fn aura_tag(aura: MagicAura) -> u8 {
    match aura {
        MagicAura::Concealment => 0,
        MagicAura::Glow => 1,
        MagicAura::Generic => 2,
    }
}

fn aggro_tag(reason: super::percept_types::AggroReason) -> u8 {
    use super::percept_types::AggroReason;
    match reason {
        AggroReason::NoVisibleHostile => 0,
        AggroReason::VisibleHostileInThreat => 1,
        AggroReason::VisibleHostileOutOfThreat => 2,
    }
}
