//! Strict validation for the Ashen Reach originalization ledger (#1670).

use std::collections::BTreeSet;

use litd_engine::EngineError;

use crate::world_originalization_ledger::{
    WORLD_ORIGINALIZATION_SCHEMA_VERSION, WorldOriginalizationEntityKind,
    WorldOriginalizationEntry, WorldOriginalizationEntryStatus, WorldOriginalizationLedger,
};

const FORBIDDEN_LEGACY_NAMES: &[&str] = &[
    "Carrion Fields",
    "Thera",
    "Galadon",
    "Voralian",
    "Hamsah",
    "Udgaard",
    "Seantryn",
    "Arkham",
    "Darsylon",
    "Tir-Talath",
];
const MAX_SOURCE_NODE_ID_BYTES: usize = 256;
const MAX_CANONICAL_SLUG_BYTES: usize = 96;
const MAX_DISPLAY_NAME_BYTES: usize = 120;
const MAX_LORE_BYTES: usize = 2_000;

/// Computes the collision-resistant fingerprint of one exact source inventory.
///
/// Each ordered identifier is length-framed so inventories such as `["a", "bc"]` and
/// `["ab", "c"]` cannot share a preimage merely because a delimiter was ambiguous.
pub fn source_inventory_fingerprint(source_inventory: &BTreeSet<String>) -> String {
    let mut framed = Vec::new();
    for node_id in source_inventory {
        framed.extend_from_slice(&(node_id.len() as u64).to_le_bytes());
        framed.extend_from_slice(node_id.as_bytes());
    }
    litd_hash::sha256_hex(&framed)
}

/// Requires a complete one-to-one mapping of the supplied source graph inventory.
pub fn validate_world_originalization_ledger(
    ledger: &WorldOriginalizationLedger,
    source_inventory: &BTreeSet<String>,
) -> Result<(), EngineError> {
    validate_world_originalization_ledger_with_forbidden_names(
        ledger,
        source_inventory,
        &BTreeSet::new(),
    )
}

/// Validates the ledger and rejects every source-corpus display name from all
/// player-facing fields. Callers must derive this set from the same real corpus
/// that produced `source_inventory`; it is not a hand-maintained deny-list.
pub fn validate_world_originalization_ledger_with_forbidden_names(
    ledger: &WorldOriginalizationLedger,
    source_inventory: &BTreeSet<String>,
    forbidden_player_facing_names: &BTreeSet<String>,
) -> Result<(), EngineError> {
    if ledger.schema_version != WORLD_ORIGINALIZATION_SCHEMA_VERSION {
        return Err(invalid(
            "schema_version",
            format!(
                "expected {}, found {}",
                WORLD_ORIGINALIZATION_SCHEMA_VERSION, ledger.schema_version
            ),
        ));
    }
    validate_opaque_id("ledger_id", &ledger.ledger_id, "worl_")?;
    if ledger.generation == 0 {
        return Err(invalid(
            "generation",
            "committed ledger generation must be greater than zero",
        ));
    }
    validate_source_inventory(source_inventory)?;
    let expected_fingerprint = source_inventory_fingerprint(source_inventory);
    if ledger.source_inventory_fingerprint != expected_fingerprint {
        return Err(invalid(
            "source_inventory_fingerprint",
            format!(
                "source inventory SHA-256 mismatch: expected {expected_fingerprint}, found {}",
                ledger.source_inventory_fingerprint
            ),
        ));
    }
    if ledger.entries.is_empty() {
        return Err(invalid(
            "entries",
            "at least one originalization entry is required",
        ));
    }

    let mut entry_ids = BTreeSet::new();
    let mut source_ids = BTreeSet::new();
    let mut active_source_ids = BTreeSet::new();
    let mut slugs = BTreeSet::new();
    let mut display_names = BTreeSet::new();
    for (index, entry) in ledger.entries.iter().enumerate() {
        validate_entry(entry, index, forbidden_player_facing_names)?;
        insert_unique(&mut entry_ids, &entry.entry_id, "entry_id", index)?;
        insert_unique(
            &mut source_ids,
            &entry.source_node_id,
            "source_node_id",
            index,
        )?;
        match entry.status {
            WorldOriginalizationEntryStatus::Active => {
                active_source_ids.insert(entry.source_node_id.clone());
                insert_unique(&mut slugs, &entry.canonical_slug, "canonical_slug", index)?;
                let folded_display_name = entry.display_name.to_lowercase();
                insert_unique(
                    &mut display_names,
                    &folded_display_name,
                    "display_name (case-insensitive)",
                    index,
                )?;
            }
            WorldOriginalizationEntryStatus::Tombstone => {
                if source_inventory.contains(&entry.source_node_id) {
                    return Err(invalid(
                        format!("entries[{index}].status"),
                        format!(
                            "tombstone source identity {} still exists in the active source inventory",
                            entry.source_node_id
                        ),
                    ));
                }
            }
        }
    }

    let missing = source_inventory
        .difference(&active_source_ids)
        .cloned()
        .collect::<Vec<_>>();
    let extra = active_source_ids
        .difference(source_inventory)
        .cloned()
        .collect::<Vec<_>>();
    if !missing.is_empty() || !extra.is_empty() {
        return Err(invalid(
            "entries.source_node_id",
            format!(
                "active ledger entries must exactly cover source inventory; missing={missing:?}, extra={extra:?}"
            ),
        ));
    }
    Ok(())
}

fn validate_source_inventory(source_inventory: &BTreeSet<String>) -> Result<(), EngineError> {
    if source_inventory.is_empty() {
        return Err(invalid(
            "source_inventory",
            "source graph inventory must not be empty",
        ));
    }
    for node_id in source_inventory {
        validate_source_node_id("source_inventory.node_id", node_id)?;
    }
    Ok(())
}

fn validate_entry(
    entry: &WorldOriginalizationEntry,
    index: usize,
    forbidden_player_facing_names: &BTreeSet<String>,
) -> Result<(), EngineError> {
    let prefix = format!("entries[{index}]");
    validate_opaque_id(&format!("{prefix}.entry_id"), &entry.entry_id, "wore_")?;
    validate_source_node_id(&format!("{prefix}.source_node_id"), &entry.source_node_id)?;
    validate_entity_kind(&prefix, entry)?;
    if entry.status == WorldOriginalizationEntryStatus::Tombstone {
        for (field, value) in [
            ("canonical_slug", entry.canonical_slug.as_str()),
            ("display_name", entry.display_name.as_str()),
            ("lore", entry.lore.as_str()),
        ] {
            if !value.is_empty() {
                return Err(invalid(
                    format!("{prefix}.{field}"),
                    "tombstone player-facing fields must be empty",
                ));
            }
        }
        return Ok(());
    }
    validate_canonical_slug(&format!("{prefix}.canonical_slug"), &entry.canonical_slug)?;
    validate_text(
        &format!("{prefix}.display_name"),
        &entry.display_name,
        MAX_DISPLAY_NAME_BYTES,
        false,
    )?;
    if entry.display_name.contains("  ")
        || !entry
            .display_name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'\'' | b'-'))
    {
        return Err(invalid(
            format!("{prefix}.display_name"),
            "must use ASCII letters, digits, canonical single spaces, apostrophes, and hyphens; Unicode display names require a future explicit normalization schema",
        ));
    }
    validate_text(&format!("{prefix}.lore"), &entry.lore, MAX_LORE_BYTES, true)?;
    reject_legacy_name(&format!("{prefix}.canonical_slug"), &entry.canonical_slug)?;
    reject_legacy_name(&format!("{prefix}.display_name"), &entry.display_name)?;
    reject_legacy_name(&format!("{prefix}.lore"), &entry.lore)?;
    reject_corpus_names(
        &format!("{prefix}.canonical_slug"),
        &entry.canonical_slug,
        forbidden_player_facing_names,
    )?;
    reject_corpus_names(
        &format!("{prefix}.display_name"),
        &entry.display_name,
        forbidden_player_facing_names,
    )?;
    reject_corpus_names(
        &format!("{prefix}.lore"),
        &entry.lore,
        forbidden_player_facing_names,
    )?;
    Ok(())
}

fn validate_entity_kind(
    prefix: &str,
    entry: &WorldOriginalizationEntry,
) -> Result<(), EngineError> {
    let expected_prefix = match entry.entity_kind {
        WorldOriginalizationEntityKind::Area => "area.",
        WorldOriginalizationEntityKind::Region => "region.",
        WorldOriginalizationEntityKind::Road => "road.",
        WorldOriginalizationEntityKind::World => "world.",
    };
    if !entry.source_node_id.starts_with(expected_prefix) {
        return Err(invalid(
            format!("{prefix}.entity_kind"),
            format!(
                "{:?} requires a source_node_id beginning with {expected_prefix}, found {}",
                entry.entity_kind, entry.source_node_id
            ),
        ));
    }
    Ok(())
}

fn validate_opaque_id(field: &str, value: &str, prefix: &str) -> Result<(), EngineError> {
    let Some(suffix) = value.strip_prefix(prefix) else {
        return Err(invalid(
            field,
            format!("must use the opaque `{prefix}<32 lowercase hex>` format"),
        ));
    };
    if suffix.len() != 32
        || !suffix
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(invalid(
            field,
            format!("must use the opaque `{prefix}<32 lowercase hex>` format"),
        ));
    }
    Ok(())
}

fn validate_source_node_id(field: &str, value: &str) -> Result<(), EngineError> {
    validate_text(field, value, MAX_SOURCE_NODE_ID_BYTES, false)?;
    if value.trim() != value
        || !value.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'.' | b'_' | b'-' | b':' | b'/')
        })
        || !value.bytes().any(|byte| byte.is_ascii_alphanumeric())
    {
        return Err(invalid(
            field,
            "must be a trimmed lowercase stable graph identifier using [a-z0-9._-:/]",
        ));
    }
    Ok(())
}

fn validate_canonical_slug(field: &str, value: &str) -> Result<(), EngineError> {
    validate_text(field, value, MAX_CANONICAL_SLUG_BYTES, false)?;
    if value.starts_with('-')
        || value.ends_with('-')
        || value.contains("--")
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(invalid(
            field,
            "must be a canonical lowercase kebab-case slug",
        ));
    }
    Ok(())
}

fn validate_text(
    field: &str,
    value: &str,
    max_bytes: usize,
    allow_newlines: bool,
) -> Result<(), EngineError> {
    if value.is_empty() || value.trim() != value {
        return Err(invalid(
            field,
            "must be non-empty and have no outer whitespace",
        ));
    }
    if value.len() > max_bytes {
        return Err(invalid(
            field,
            format!("must not exceed {max_bytes} UTF-8 bytes"),
        ));
    }
    if value.chars().any(|character| {
        character.is_control() && !(allow_newlines && matches!(character, '\n' | '\r'))
    }) {
        return Err(invalid(field, "contains a forbidden control character"));
    }
    Ok(())
}

fn reject_legacy_name(field: &str, value: &str) -> Result<(), EngineError> {
    let value_tokens = tokens(value);
    for forbidden in FORBIDDEN_LEGACY_NAMES {
        let forbidden_tokens = tokens(forbidden);
        if value_tokens
            .windows(forbidden_tokens.len())
            .any(|window| window == forbidden_tokens)
        {
            return Err(invalid(
                field,
                format!("contains forbidden legacy proper noun `{forbidden}`"),
            ));
        }
    }
    Ok(())
}

fn reject_corpus_names(
    field: &str,
    value: &str,
    forbidden_names: &BTreeSet<String>,
) -> Result<(), EngineError> {
    let value_tokens = tokens(value);
    for forbidden in forbidden_names {
        let forbidden_tokens = tokens(forbidden);
        if forbidden_tokens.is_empty() {
            return Err(invalid(
                "forbidden_player_facing_names",
                "source corpus contains an empty/non-tokenizable display name",
            ));
        }
        if value_tokens
            .windows(forbidden_tokens.len())
            .any(|window| window == forbidden_tokens)
        {
            return Err(invalid(
                field,
                format!("contains source-corpus name `{forbidden}`"),
            ));
        }
    }
    Ok(())
}

fn tokens(value: &str) -> Vec<String> {
    value
        .split(|character: char| !character.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn insert_unique(
    values: &mut BTreeSet<String>,
    value: &str,
    field: &str,
    index: usize,
) -> Result<(), EngineError> {
    if !values.insert(value.to_string()) {
        return Err(invalid(
            format!("entries[{index}].{field}"),
            format!("duplicate/colliding value `{value}`"),
        ));
    }
    Ok(())
}

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::GamePackageInvalidConfig {
        field: format!("world_originalization_ledger.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "world_originalization_validation_tests.rs"]
mod tests;
