//! Private helpers for structured entity association graph materialization.

use calyx_aster::cf::ColumnFamily;
use calyx_aster::vault::AsterVault;
use calyx_core::{CalyxError, Result};
use calyx_core::{Clock, Seq};

use crate::error::{
    CALYX_LOOM_ENTITY_ASSOC_VERIFY_FAILED, CALYX_LOOM_NON_FINITE_VECTOR,
    CALYX_LOOM_ZERO_NORM_VECTOR, loom_error,
};
use crate::structured_assoc_report::StructuredEntityAssocDomainReport;

pub(crate) fn add_entity_feature(
    out: &mut [f32],
    domain: &str,
    slot_key: &str,
    component: usize,
    value: f32,
) -> Result<()> {
    if !value.is_finite() {
        return Err(loom_error(
            CALYX_LOOM_NON_FINITE_VECTOR,
            format!("entity feature {domain}/{slot_key}/{component} is non-finite"),
        ));
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"calyx-loom-entity-assoc-sketch-v1");
    hasher.update(domain.as_bytes());
    hasher.update(slot_key.as_bytes());
    hasher.update(&(component as u64).to_be_bytes());
    let hash = hasher.finalize();
    let bytes = hash.as_bytes();
    let mut bucket = [0_u8; 8];
    bucket.copy_from_slice(&bytes[..8]);
    let index = 1 + (u64::from_be_bytes(bucket) as usize % (out.len() - 1));
    let sign = if bytes[8] & 1 == 0 { 1.0 } else { -1.0 };
    out[index] += sign * value;
    Ok(())
}

pub(crate) fn normalize_entity_embedding(domain: &str, values: &mut [f32]) -> Result<()> {
    let norm = values.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm <= f32::EPSILON {
        return Err(loom_error(
            CALYX_LOOM_ZERO_NORM_VECTOR,
            format!("entity association embedding for {domain} has zero norm"),
        ));
    }
    for value in values {
        *value /= norm;
    }
    Ok(())
}

pub(crate) fn report_subject(graph_id: &str) -> Vec<u8> {
    blake3::hash(format!("structured-entity-assoc:{graph_id}").as_bytes())
        .as_bytes()
        .to_vec()
}

pub(crate) fn pending_graph_rows<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    rows: &[(Vec<u8>, Vec<u8>)],
) -> Result<Vec<(ColumnFamily, Vec<u8>, Vec<u8>)>>
where
    C: Clock,
{
    let mut pending = Vec::new();
    append_pending_graph_rows(vault, snapshot, rows, &mut pending)?;
    Ok(pending)
}

pub(crate) fn append_pending_graph_rows<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    rows: &[(Vec<u8>, Vec<u8>)],
    pending: &mut Vec<(ColumnFamily, Vec<u8>, Vec<u8>)>,
) -> Result<()>
where
    C: Clock,
{
    for (key, value) in rows {
        match vault.read_cf_at(snapshot, ColumnFamily::Graph, key)? {
            Some(existing) if existing == *value => {}
            _ => pending.push((ColumnFamily::Graph, key.clone(), value.clone())),
        }
    }
    Ok(())
}

pub(crate) fn append_report_row<C>(
    vault: &AsterVault<C>,
    snapshot: Seq,
    key: &[u8],
    value: &[u8],
    pending: &mut Vec<(ColumnFamily, Vec<u8>, Vec<u8>)>,
) -> Result<bool>
where
    C: Clock,
{
    match vault.read_cf_at(snapshot, ColumnFamily::Graph, key)? {
        Some(existing) if existing == value => Ok(false),
        _ => {
            pending.push((ColumnFamily::Graph, key.to_vec(), value.to_vec()));
            Ok(true)
        }
    }
}

pub(crate) fn count_matching_rows(
    pending_rows: &[(ColumnFamily, Vec<u8>, Vec<u8>)],
    rows: &[(Vec<u8>, Vec<u8>)],
) -> usize {
    pending_rows
        .iter()
        .filter(|(cf, key, _)| *cf == ColumnFamily::Graph && rows.iter().any(|(k, _)| k == key))
        .count()
}

pub(crate) fn verify_row<C>(
    vault: &AsterVault<C>,
    seq: Seq,
    key: &[u8],
    expected: &[u8],
    label: &str,
) -> Result<Vec<u8>>
where
    C: Clock,
{
    let actual = vault
        .read_cf_at(seq, ColumnFamily::Graph, key)?
        .ok_or_else(|| verify_failed(format!("missing {label} row {}", hash_hex(key))))?;
    if actual != expected {
        return Err(verify_failed(format!(
            "{label} row {} failed byte readback",
            hash_hex(key)
        )));
    }
    Ok(actual)
}

pub(crate) fn source_domains_hash(domains: &[StructuredEntityAssocDomainReport]) -> String {
    let mut hasher = blake3::Hasher::new();
    for domain in domains {
        hasher.update(domain.domain.as_bytes());
        hasher.update(&domain.panel_version.to_be_bytes());
        hasher.update(&(domain.active_slot_count as u64).to_be_bytes());
        for cx_id in &domain.cx_ids {
            hasher.update(cx_id.as_bytes());
        }
    }
    hasher.finalize().to_hex().to_string()
}

pub(crate) fn verify_failed(message: impl Into<String>) -> CalyxError {
    loom_error(CALYX_LOOM_ENTITY_ASSOC_VERIFY_FAILED, message)
}

pub(crate) fn hash_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}
