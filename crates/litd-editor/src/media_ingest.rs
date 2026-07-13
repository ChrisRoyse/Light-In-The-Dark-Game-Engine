//! Calyx media ingest (#795): index finished assets into a Calyx Aster media index
//! with TCT-cosine near-duplicate dedup and a provenance ledger.
//!
//! The source of truth is the real, vault-resident asset bytes. `ingest_media` reads
//! those bytes, content-addresses them by SHA-256, cross-checks the hash against the
//! asset-vault manifest record, projects the request metadata into a TCT term-count
//! vector, and blocks exact (same content) and near (metadata cosine >= tau) duplicates
//! before appending to the index and writing a provenance record. Everything persists
//! through Calyx Aster (`media_ingest_store`) with an immediate byte-for-byte readback.

use std::path::Path;

use litd_engine::EngineError;
use litd_hash::sha256_hex;

use crate::{
    asset_vault::{AssetVaultCatalog, AssetVaultRecord},
    media_ingest_store::{
        append_media_ledger, load_or_create_media_index, store_error, write_media_index,
    },
    media_ingest_types::{
        MediaDedupDecision, MediaDedupPolicy, MediaIndex, MediaIndexEntry, MediaIngestOutcome,
        MediaIngestRequest, MediaKind, MediaProvenanceRecord, MediaSearchHit,
    },
    tct_cosine::{TermCounts, cosine_milli, token_counts},
};

/// Builds the deterministic metadata text projection scored by TCT-cosine dedup and
/// search. Order is fixed (kind, title, tags, description, source refs) so the same
/// request always projects to the same tokens.
pub fn metadata_text(request: &MediaIngestRequest) -> String {
    let mut parts = vec![request.kind.label().to_string(), request.title.clone()];
    parts.extend(request.tags.iter().cloned());
    parts.push(request.description.clone());
    parts.extend(request.source_refs.iter().cloned());
    parts.join(" ")
}

fn validate_request(request: &MediaIngestRequest) -> Result<(), EngineError> {
    if request.request_id.trim().is_empty()
        || request.requested_by.trim().is_empty()
        || request.media_id.trim().is_empty()
        || request.media_id.chars().any(char::is_control)
    {
        return Err(store_error(
            "request.identity",
            "request_id, requested_by, and media_id are required and control-free",
        ));
    }
    if request.source_relative_path.trim().is_empty()
        || Path::new(&request.source_relative_path).is_absolute()
    {
        return Err(store_error(
            "request.source_relative_path",
            "source_relative_path must be a non-empty vault-relative path",
        ));
    }
    if request.title.trim().is_empty() {
        return Err(store_error("request.title", "title is required"));
    }
    Ok(())
}

fn resolve_vault_record<'catalog>(
    catalog: &'catalog AssetVaultCatalog,
    relative_path: &str,
) -> Result<&'catalog AssetVaultRecord, EngineError> {
    catalog
        .records()
        .iter()
        .find(|record| record.relative_path == relative_path)
        .ok_or_else(|| {
            store_error(
                "request.source_relative_path",
                format!("no asset-vault record for {relative_path}"),
            )
        })
}

/// Reads the real vault bytes and content-addresses them, cross-checking the hash and
/// byte length against the manifest record (independent readback of the source of truth).
fn content_address_asset(
    record: &AssetVaultRecord,
) -> Result<(String, String, u64), EngineError> {
    let bytes = std::fs::read(&record.absolute_path).map_err(|error| {
        store_error(
            "asset.read",
            format!("failed to read {}: {error}", record.absolute_path.display()),
        )
    })?;
    let sha256 = sha256_hex(&bytes);
    if sha256 != record.sha256 {
        return Err(store_error(
            "asset.sha256",
            format!(
                "{} manifest_sha256={} actual_sha256={sha256}",
                record.relative_path, record.sha256
            ),
        ));
    }
    let bytes_on_disk = bytes.len() as u64;
    if bytes_on_disk != record.bytes_on_disk {
        return Err(store_error(
            "asset.bytes",
            format!(
                "{} manifest_bytes={} actual_bytes={bytes_on_disk}",
                record.relative_path, record.bytes_on_disk
            ),
        ));
    }
    let content_address = format!("litd.media.sha256.{sha256}");
    Ok((content_address, sha256, bytes_on_disk))
}

/// Evaluates the dedup policy against the current index. Exact-content duplicates are
/// checked first (strongest signal), then same-kind metadata near-duplicates.
fn evaluate_dedup(
    index: &MediaIndex,
    kind: MediaKind,
    content_sha256: &str,
    terms: &TermCounts,
    policy: &MediaDedupPolicy,
) -> MediaDedupDecision {
    if let Some(existing) = index
        .entries
        .iter()
        .find(|entry| entry.content_sha256 == content_sha256)
    {
        return MediaDedupDecision::ExactDuplicate {
            matched_media_id: existing.media_id.clone(),
        };
    }
    let mut best: Option<(&str, u16)> = None;
    for entry in index.entries.iter().filter(|entry| entry.kind == kind) {
        let score = cosine_milli(terms, &entry.metadata_terms);
        if best.map(|(_, prev)| score > prev).unwrap_or(true) {
            best = Some((entry.media_id.as_str(), score));
        }
    }
    match best {
        Some((matched, score)) if score >= policy.tau_milli => MediaDedupDecision::NearDuplicate {
            matched_media_id: matched.to_string(),
            cosine_milli: score,
        },
        _ => MediaDedupDecision::Accepted,
    }
}

/// Ingests one finished asset. On accept, appends to the index and writes a provenance
/// record; on any duplicate, the index is left untouched but the decision is still
/// recorded in the provenance ledger (the audit trail includes rejections).
pub fn ingest_media(
    index_path: impl AsRef<Path>,
    ledger_path: impl AsRef<Path>,
    index_id: impl Into<String>,
    ledger_id: impl Into<String>,
    request: &MediaIngestRequest,
    catalog: &AssetVaultCatalog,
    policy: &MediaDedupPolicy,
) -> Result<MediaIngestOutcome, EngineError> {
    validate_request(request)?;
    let index_path = index_path.as_ref();
    let ledger_path = ledger_path.as_ref();
    let index_id = index_id.into();
    let ledger_id = ledger_id.into();

    let record = resolve_vault_record(catalog, &request.source_relative_path)?;
    let (content_address, content_sha256, bytes_on_disk) = content_address_asset(record)?;
    let text = metadata_text(request);
    let terms = token_counts(&text);
    if terms.is_empty() {
        return Err(store_error(
            "request.metadata",
            "metadata projection produced no tokens",
        ));
    }

    let mut index = load_or_create_media_index(index_path, &index_id)?;
    if index.entries.iter().any(|entry| entry.media_id == request.media_id) {
        return Err(store_error(
            "request.media_id",
            format!("media_id {} already indexed", request.media_id),
        ));
    }
    let decision = evaluate_dedup(&index, request.kind, &content_sha256, &terms, policy);

    let entry = if decision.accepted() {
        let entry = MediaIndexEntry {
            media_id: request.media_id.clone(),
            kind: request.kind,
            content_address: content_address.clone(),
            content_sha256: content_sha256.clone(),
            bytes_on_disk,
            relative_path: request.source_relative_path.clone(),
            title: request.title.clone(),
            description: request.description.clone(),
            tags: request.tags.clone(),
            source_refs: request.source_refs.clone(),
            metadata_text: text.clone(),
            metadata_terms: terms.clone(),
            ingested_seq: index.update_count + 1,
        };
        index.entries.push(entry.clone());
        index.update_count += 1;
        Some(entry)
    } else {
        None
    };

    let index_readback = write_media_index(index_path, &index)?;

    let action_summary = match &decision {
        MediaDedupDecision::Accepted => format!(
            "indexed {} ({}) at {content_address}",
            request.media_id,
            request.kind.label()
        ),
        MediaDedupDecision::ExactDuplicate { matched_media_id } => format!(
            "blocked exact duplicate of {matched_media_id} ({})",
            request.kind.label()
        ),
        MediaDedupDecision::NearDuplicate {
            matched_media_id,
            cosine_milli,
        } => format!(
            "blocked near-duplicate of {matched_media_id} at cosine={cosine_milli} (tau={})",
            policy.tau_milli
        ),
    };
    let provenance = MediaProvenanceRecord {
        request_id: request.request_id.clone(),
        requested_by: request.requested_by.clone(),
        media_id: request.media_id.clone(),
        kind: request.kind,
        content_address,
        content_sha256,
        bytes_on_disk,
        relative_path: request.source_relative_path.clone(),
        source_refs: request.source_refs.clone(),
        decision: decision.label().to_string(),
        matched_media_id: decision.matched_media_id().map(str::to_string),
        metadata_cosine_milli: decision.cosine_milli(),
        index_sha256: index_readback.sha256.clone(),
        index_bytes: index_readback.bytes,
        action_summary,
    };
    let ledger_readback = append_media_ledger(ledger_path, &ledger_id, provenance)?;

    Ok(MediaIngestOutcome {
        decision,
        entry,
        index: index_readback,
        ledger: ledger_readback,
    })
}

/// Searches the media index by TCT-cosine over a free-text query, optionally filtered
/// by kind. Returns hits with a positive score, best first. This is the query surface
/// the Asset Manager (#735) drives.
pub fn search_media_index(
    index: &MediaIndex,
    query: &str,
    kind_filter: Option<MediaKind>,
) -> Vec<MediaSearchHit> {
    let query_terms = token_counts(query);
    if query_terms.is_empty() {
        return Vec::new();
    }
    let mut hits = index
        .entries
        .iter()
        .filter(|entry| kind_filter.map(|kind| entry.kind == kind).unwrap_or(true))
        .filter_map(|entry| {
            let score = cosine_milli(&query_terms, &entry.metadata_terms);
            (score > 0).then(|| MediaSearchHit {
                media_id: entry.media_id.clone(),
                kind: entry.kind,
                content_address: entry.content_address.clone(),
                cosine_milli: score,
            })
        })
        .collect::<Vec<_>>();
    hits.sort_by(|left, right| {
        right
            .cosine_milli
            .cmp(&left.cosine_milli)
            .then_with(|| left.media_id.cmp(&right.media_id))
    });
    hits
}

#[cfg(test)]
#[path = "media_ingest_tests.rs"]
mod tests;
