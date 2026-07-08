use std::collections::BTreeSet;

use litd_hash::sha256_hex;
use serde::Serialize;
use serde_json::json;

use crate::EngineError;

use super::{
    HallDeed, HallMemorialDossier, HallMemorialReadback, HallMemorialRecord,
    HallOfRememberedPolicy, HallTribute, MortalityEventReadback, MortalityPolicy,
    RPG_HALL_OF_REMEMBERED_SCHEMA, RPG_MORTALITY_SCHEMA, mortality_policy_hash,
    validate_mortality_policy, validate_mortality_state,
};

pub fn record_hall_memorial(
    policy: &HallOfRememberedPolicy,
    mortality_policy: &MortalityPolicy,
    death: &MortalityEventReadback,
    dossier: &HallMemorialDossier,
    tributes: &[HallTribute],
) -> Result<HallMemorialReadback, EngineError> {
    validate_hall_of_remembered_policy(policy)?;
    validate_mortality_policy(mortality_policy)?;
    validate_mortality_state(&death.after_state, mortality_policy)?;
    validate_mortality_readback(death)?;
    validate_dossier(policy, dossier)?;
    validate_tributes(policy, tributes)?;

    let entry = death.mourning_wall_entry.as_ref().ok_or_else(|| {
        invalid_error(
            "death.mourning_wall_entry",
            "permanent death must include Mourning Wall handoff",
        )
    })?;
    if dossier.character_id != entry.character_id
        || dossier.character_name != entry.carved_name
        || dossier.race_id != entry.race_id
        || dossier.lifespan_years != entry.age_years
    {
        return invalid(
            "dossier",
            "dossier identity and lifespan must match the Mourning Wall entry",
        );
    }

    let memorial_id = format!(
        "memorial.hall.{}.{}",
        entry.character_id, entry.total_deaths
    );
    let record = HallMemorialRecord {
        memorial_id: memorial_id.clone(),
        mourning_wall_entry_id: entry.entry_id.clone(),
        character_id: entry.character_id.clone(),
        character_name: entry.carved_name.clone(),
        race_id: entry.race_id.clone(),
        class_id: dossier.class_id.clone(),
        faction_id: dossier.faction_id.clone(),
        lifespan_years: entry.age_years,
        final_constitution: entry.final_constitution,
        total_deaths: entry.total_deaths,
        cause: entry.cause,
        witness_id: entry.witness_id.clone(),
        epitaph: entry.epitaph.clone(),
        titles: dossier.titles.clone(),
        deeds: dossier.deeds.clone(),
        tributes: tributes.to_vec(),
        memorable_quotes: dossier.memorable_quotes.clone(),
        surfaced_in_galdmere: policy.browsable_in_galdmere,
        browsable_online: policy.browsable_online,
        persistent_across_server: policy.persistent_across_server,
        built_in_map_required: false,
        grants_map_or_minimap: false,
        grants_gps_markers: false,
        source_issue: policy.source_issue,
    };
    validate_hall_memorial_record(policy, &record)?;

    let mut readback = HallMemorialReadback {
        schema: RPG_HALL_OF_REMEMBERED_SCHEMA.to_string(),
        server_policy_id: policy.server_policy_id.clone(),
        source_issue: policy.source_issue,
        memorial_id,
        mourning_wall_entry_id: record.mourning_wall_entry_id.clone(),
        character_id: record.character_id.clone(),
        character_name: record.character_name.clone(),
        race_id: record.race_id.clone(),
        class_id: record.class_id.clone(),
        faction_id: record.faction_id.clone(),
        lifespan_years: record.lifespan_years,
        deed_count: record.deeds.len(),
        title_count: record.titles.len(),
        tribute_count: record.tributes.len(),
        memorable_quote_count: record.memorable_quotes.len(),
        surfaced_in_galdmere: record.surfaced_in_galdmere,
        browsable_online: record.browsable_online,
        persistent_across_server: record.persistent_across_server,
        built_in_map_required: record.built_in_map_required,
        grants_map_or_minimap: record.grants_map_or_minimap,
        grants_gps_markers: record.grants_gps_markers,
        mortality_result_sha256: death.result_sha256.clone(),
        mortality_policy_sha256: mortality_policy_hash(mortality_policy)?,
        policy_sha256: hall_of_remembered_policy_hash(policy)?,
        dossier_sha256: hall_memorial_dossier_hash(dossier)?,
        tributes_sha256: hall_tributes_hash(tributes)?,
        result_sha256: String::new(),
        record,
    };
    readback.result_sha256 = serialize_sha256(&readback_fingerprint(&readback))?;
    validate_hall_memorial_readback(policy, &readback)?;
    Ok(readback)
}

pub fn validate_hall_of_remembered_policy(
    policy: &HallOfRememberedPolicy,
) -> Result<(), EngineError> {
    if policy.schema != RPG_HALL_OF_REMEMBERED_SCHEMA {
        return invalid(
            "policy.schema",
            format!("expected {RPG_HALL_OF_REMEMBERED_SCHEMA}"),
        );
    }
    validate_token("policy.server_policy_id", &policy.server_policy_id)?;
    if policy.source_issue != 1065 {
        return invalid("policy.source_issue", "must point at issue 1065");
    }
    if policy.built_in_map_required || policy.grants_map_or_minimap || policy.grants_gps_markers {
        return invalid(
            "policy.map_flags",
            "Hall memorial browsing cannot require or grant built-in maps/minimaps/GPS",
        );
    }
    if !policy.persistent_across_server
        || !policy.auto_populate_from_character_record
        || !policy.opt_in_player_tributes_only
        || !policy.browsable_in_galdmere
        || !policy.browsable_online
    {
        return invalid(
            "policy.browse_persistence_flags",
            "Hall records must persist, auto-populate, use opt-in tributes, and browse in Galdmere plus online",
        );
    }
    validate_token("policy.galdmere_surface_id", &policy.galdmere_surface_id)?;
    validate_token("policy.online_surface_id", &policy.online_surface_id)?;
    if policy.galdmere_surface_id != "surface.galdmere.mourning_wall" {
        return invalid(
            "policy.galdmere_surface_id",
            "Hall must surface through the Galdmere Mourning Wall",
        );
    }
    if policy.online_surface_id != "surface.online.hall_of_remembered" {
        return invalid(
            "policy.online_surface_id",
            "Hall must expose the online memorial browser",
        );
    }
    if !(1..=16).contains(&policy.minimum_deed_count) {
        return invalid("policy.minimum_deed_count", "must be inside 1..=16");
    }
    if !(1..=128).contains(&policy.maximum_tribute_count) {
        return invalid("policy.maximum_tribute_count", "must be inside 1..=128");
    }
    Ok(())
}

pub fn validate_hall_memorial_readback(
    policy: &HallOfRememberedPolicy,
    readback: &HallMemorialReadback,
) -> Result<(), EngineError> {
    validate_hall_of_remembered_policy(policy)?;
    if readback.schema != RPG_HALL_OF_REMEMBERED_SCHEMA {
        return invalid(
            "readback.schema",
            format!("expected {RPG_HALL_OF_REMEMBERED_SCHEMA}"),
        );
    }
    if readback.server_policy_id != policy.server_policy_id || readback.source_issue != 1065 {
        return invalid(
            "readback.policy_ref",
            "readback must point at the active Hall policy",
        );
    }
    validate_hall_memorial_record(policy, &readback.record)?;
    if readback.memorial_id != readback.record.memorial_id
        || readback.character_id != readback.record.character_id
        || readback.mourning_wall_entry_id != readback.record.mourning_wall_entry_id
        || readback.deed_count != readback.record.deeds.len()
        || readback.title_count != readback.record.titles.len()
        || readback.tribute_count != readback.record.tributes.len()
        || readback.memorable_quote_count != readback.record.memorable_quotes.len()
    {
        return invalid(
            "readback.record",
            "summary fields must match the memorial record",
        );
    }
    if readback.built_in_map_required
        || readback.grants_map_or_minimap
        || readback.grants_gps_markers
    {
        return invalid(
            "readback.map_flags",
            "Hall readback cannot expose map/minimap/GPS grants",
        );
    }
    for (field, value) in [
        (
            "readback.mortality_result_sha256",
            &readback.mortality_result_sha256,
        ),
        (
            "readback.mortality_policy_sha256",
            &readback.mortality_policy_sha256,
        ),
        ("readback.policy_sha256", &readback.policy_sha256),
        ("readback.dossier_sha256", &readback.dossier_sha256),
        ("readback.tributes_sha256", &readback.tributes_sha256),
        ("readback.result_sha256", &readback.result_sha256),
    ] {
        validate_hash(field, value)?;
    }
    Ok(())
}

pub fn validate_hall_memorial_record(
    policy: &HallOfRememberedPolicy,
    record: &HallMemorialRecord,
) -> Result<(), EngineError> {
    validate_token("record.memorial_id", &record.memorial_id)?;
    validate_token(
        "record.mourning_wall_entry_id",
        &record.mourning_wall_entry_id,
    )?;
    validate_token("record.character_id", &record.character_id)?;
    validate_text("record.character_name", &record.character_name, 128)?;
    validate_token("record.race_id", &record.race_id)?;
    validate_token("record.class_id", &record.class_id)?;
    validate_token("record.faction_id", &record.faction_id)?;
    if record.lifespan_years == 0 || record.lifespan_years > 10_000 {
        return invalid("record.lifespan_years", "must be inside 1..=10000");
    }
    if !(1..=100).contains(&record.final_constitution) {
        return invalid("record.final_constitution", "must be inside 1..=100");
    }
    validate_text("record.epitaph", &record.epitaph, 240)?;
    if record.source_issue != 1065 {
        return invalid("record.source_issue", "must point at issue 1065");
    }
    if record.built_in_map_required || record.grants_map_or_minimap || record.grants_gps_markers {
        return invalid("record.map_flags", "memorial records cannot grant maps/GPS");
    }
    if !record.surfaced_in_galdmere || !record.browsable_online || !record.persistent_across_server
    {
        return invalid(
            "record.surface_flags",
            "memorial must persist and be browsable in Galdmere plus online",
        );
    }
    validate_titles(&record.titles)?;
    validate_deeds(policy, &record.deeds)?;
    validate_tributes(policy, &record.tributes)?;
    validate_text_vec("record.memorable_quotes", &record.memorable_quotes, 16, 180)
}

pub fn hall_of_remembered_policy_hash(
    policy: &HallOfRememberedPolicy,
) -> Result<String, EngineError> {
    serialize_sha256(policy)
}

pub fn hall_memorial_dossier_hash(dossier: &HallMemorialDossier) -> Result<String, EngineError> {
    serialize_sha256(dossier)
}

pub fn hall_tributes_hash(tributes: &[HallTribute]) -> Result<String, EngineError> {
    serialize_sha256(&tributes)
}

fn validate_mortality_readback(readback: &MortalityEventReadback) -> Result<(), EngineError> {
    if readback.schema != RPG_MORTALITY_SCHEMA {
        return invalid(
            "death.schema",
            format!("expected mortality schema {RPG_MORTALITY_SCHEMA}"),
        );
    }
    if !readback.permanently_dead || readback.permanent_death_reason.is_none() {
        return invalid(
            "death.permanently_dead",
            "Hall records are created only from permanent deaths",
        );
    }
    let Some(entry) = readback.mourning_wall_entry.as_ref() else {
        return invalid(
            "death.mourning_wall_entry",
            "permanent death must include Mourning Wall handoff",
        );
    };
    if readback.after_state.mourning_wall_entry_id.as_deref() != Some(entry.entry_id.as_str())
        || readback.after_state.character_id != entry.character_id
        || readback.after_state.character_name != entry.carved_name
        || readback.after_state.race_id != entry.race_id
        || readback.total_deaths_after != entry.total_deaths
        || entry.source_issue != 1060
    {
        return invalid(
            "death.mourning_wall_entry",
            "Mourning Wall entry must match the mortality readback",
        );
    }
    validate_hash("death.result_sha256", &readback.result_sha256)
}

fn validate_dossier(
    policy: &HallOfRememberedPolicy,
    dossier: &HallMemorialDossier,
) -> Result<(), EngineError> {
    validate_token("dossier.character_id", &dossier.character_id)?;
    validate_text("dossier.character_name", &dossier.character_name, 128)?;
    validate_token("dossier.race_id", &dossier.race_id)?;
    validate_token("dossier.class_id", &dossier.class_id)?;
    validate_token("dossier.faction_id", &dossier.faction_id)?;
    if dossier.lifespan_years == 0 || dossier.lifespan_years > 10_000 {
        return invalid("dossier.lifespan_years", "must be inside 1..=10000");
    }
    validate_titles(&dossier.titles)?;
    validate_deeds(policy, &dossier.deeds)?;
    validate_text_vec(
        "dossier.memorable_quotes",
        &dossier.memorable_quotes,
        16,
        180,
    )
}

fn validate_titles(titles: &[String]) -> Result<(), EngineError> {
    validate_text_vec("titles", titles, 32, 96)
}

fn validate_deeds(policy: &HallOfRememberedPolicy, deeds: &[HallDeed]) -> Result<(), EngineError> {
    if deeds.len() < policy.minimum_deed_count || deeds.len() > 64 {
        return invalid(
            "deeds",
            format!("must contain {}..=64 deeds", policy.minimum_deed_count),
        );
    }
    let mut seen = BTreeSet::new();
    for deed in deeds {
        validate_token("deeds.deed_id", &deed.deed_id)?;
        validate_text("deeds.summary", &deed.summary, 180)?;
        validate_token("deeds.source_ref", &deed.source_ref)?;
        if deed.prestige_milli == 0 || deed.prestige_milli > 1000 {
            return invalid("deeds.prestige_milli", "must be inside 1..=1000");
        }
        unique(&mut seen, deed.deed_id.as_str(), "deeds.deed_id")?;
    }
    Ok(())
}

fn validate_tributes(
    policy: &HallOfRememberedPolicy,
    tributes: &[HallTribute],
) -> Result<(), EngineError> {
    if tributes.len() > policy.maximum_tribute_count {
        return invalid("tributes", "too many public tributes");
    }
    let mut seen = BTreeSet::new();
    for tribute in tributes {
        validate_token("tributes.tribute_id", &tribute.tribute_id)?;
        validate_token("tributes.author_player_id", &tribute.author_player_id)?;
        validate_token("tributes.author_character_id", &tribute.author_character_id)?;
        validate_text("tributes.text", &tribute.text, 240)?;
        validate_token("tributes.source_ref", &tribute.source_ref)?;
        if !tribute.opted_in_publicly {
            return invalid(
                "tributes.opted_in_publicly",
                "player-written tributes must be opt-in before becoming public",
            );
        }
        unique(
            &mut seen,
            tribute.tribute_id.as_str(),
            "tributes.tribute_id",
        )?;
    }
    Ok(())
}

fn validate_text_vec(
    field: &str,
    values: &[String],
    max_count: usize,
    max_len: usize,
) -> Result<(), EngineError> {
    if values.len() > max_count {
        return invalid(field, format!("must contain at most {max_count} values"));
    }
    let mut seen = BTreeSet::new();
    for value in values {
        validate_text(field, value, max_len)?;
        unique(&mut seen, value.as_str(), field)?;
    }
    Ok(())
}

fn unique<T: Ord + Copy>(seen: &mut BTreeSet<T>, value: T, field: &str) -> Result<(), EngineError> {
    if !seen.insert(value) {
        return invalid(field, "duplicate value");
    }
    Ok(())
}

fn validate_token(field: &str, value: &str) -> Result<(), EngineError> {
    if value.is_empty() || value.len() > 96 {
        return invalid(field, "must be non-empty and <= 96 bytes");
    }
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    {
        return invalid(
            field,
            "must use ASCII letters, digits, dot, underscore, or dash",
        );
    }
    Ok(())
}

fn validate_hash(field: &str, value: &str) -> Result<(), EngineError> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return invalid(field, "must be a SHA-256 hex string");
    }
    Ok(())
}

fn validate_text(field: &str, value: &str, max_len: usize) -> Result<(), EngineError> {
    if value.trim().is_empty() {
        return invalid(field, "must be non-empty");
    }
    if value.len() > max_len {
        return invalid(field, format!("must be <= {max_len} bytes"));
    }
    Ok(())
}

fn readback_fingerprint(readback: &HallMemorialReadback) -> serde_json::Value {
    json!({
        "schema": readback.schema,
        "server_policy_id": readback.server_policy_id,
        "source_issue": readback.source_issue,
        "memorial_id": readback.memorial_id,
        "mourning_wall_entry_id": readback.mourning_wall_entry_id,
        "character_id": readback.character_id,
        "class_id": readback.class_id,
        "faction_id": readback.faction_id,
        "lifespan_years": readback.lifespan_years,
        "deed_count": readback.deed_count,
        "title_count": readback.title_count,
        "tribute_count": readback.tribute_count,
        "memorable_quote_count": readback.memorable_quote_count,
        "surfaced_in_galdmere": readback.surfaced_in_galdmere,
        "browsable_online": readback.browsable_online,
        "persistent_across_server": readback.persistent_across_server,
        "built_in_map_required": readback.built_in_map_required,
        "grants_map_or_minimap": readback.grants_map_or_minimap,
        "grants_gps_markers": readback.grants_gps_markers,
        "mortality_result_sha256": readback.mortality_result_sha256,
        "mortality_policy_sha256": readback.mortality_policy_sha256,
        "policy_sha256": readback.policy_sha256,
        "dossier_sha256": readback.dossier_sha256,
        "tributes_sha256": readback.tributes_sha256,
    })
}

fn invalid<T>(field: impl Into<String>, reason: impl std::fmt::Display) -> Result<T, EngineError> {
    Err(invalid_error(field, reason))
}

fn invalid_error(field: impl Into<String>, reason: impl std::fmt::Display) -> EngineError {
    EngineError::RpgStatsInvalidConfig {
        field: format!("hall_of_remembered.{}", field.into()),
        reason: reason.to_string(),
    }
}

fn serialize_sha256<T: Serialize>(value: &T) -> Result<String, EngineError> {
    serde_json::to_vec(value)
        .map(|bytes| sha256_hex(&bytes))
        .map_err(|error| EngineError::SerializationFailed {
            format: "json",
            reason: format!("serialize Hall of the Remembered: {error}"),
        })
}
