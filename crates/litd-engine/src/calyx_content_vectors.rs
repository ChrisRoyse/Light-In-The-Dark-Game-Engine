use std::collections::BTreeMap;

use calyx_core::{SlotId, SlotVector};
use litd_hash::sha256_hex;

use crate::calyx_content::EngineCalyxContentError;

const NON_DENSE_SPARSE_PREVIEW_ENTRIES: usize = 64;
const NON_DENSE_MULTI_PREVIEW_TOKENS: usize = 1;

pub(crate) fn compact_non_dense_vectors_for_content_row(
    slots: &mut BTreeMap<SlotId, SlotVector>,
    metadata: &mut BTreeMap<String, String>,
) -> Result<(), EngineCalyxContentError> {
    for (slot_id, vector) in slots.iter_mut() {
        match vector {
            SlotVector::Sparse { dim, entries } => {
                let full_vector = SlotVector::Sparse {
                    dim: *dim,
                    entries: entries.clone(),
                };
                let full_bytes = serde_json::to_vec(&full_vector)
                    .map_err(|error| EngineCalyxContentError::Codec(error.to_string()))?;
                let full_sha256 = sha256_hex(&full_bytes);
                let original_entries = entries.len();
                if entries.len() > NON_DENSE_SPARSE_PREVIEW_ENTRIES {
                    entries.truncate(NON_DENSE_SPARSE_PREVIEW_ENTRIES);
                }
                let prefix = format!("non_dense_slot_{}", slot_id.get());
                metadata.insert(format!("{prefix}_kind"), "sparse".to_string());
                metadata.insert(format!("{prefix}_full_sha256"), full_sha256);
                metadata.insert(format!("{prefix}_full_bytes"), full_bytes.len().to_string());
                metadata.insert(format!("{prefix}_dim"), dim.to_string());
                metadata.insert(
                    format!("{prefix}_full_entries"),
                    original_entries.to_string(),
                );
                metadata.insert(
                    format!("{prefix}_stored_preview_entries"),
                    entries.len().to_string(),
                );
            }
            SlotVector::Multi { token_dim, tokens } => {
                let full_vector = SlotVector::Multi {
                    token_dim: *token_dim,
                    tokens: tokens.clone(),
                };
                let full_bytes = serde_json::to_vec(&full_vector)
                    .map_err(|error| EngineCalyxContentError::Codec(error.to_string()))?;
                let full_sha256 = sha256_hex(&full_bytes);
                let original_tokens = tokens.len();
                let original_floats = tokens.iter().map(Vec::len).sum::<usize>();
                if tokens.len() > NON_DENSE_MULTI_PREVIEW_TOKENS {
                    tokens.truncate(NON_DENSE_MULTI_PREVIEW_TOKENS);
                }
                let prefix = format!("non_dense_slot_{}", slot_id.get());
                metadata.insert(format!("{prefix}_kind"), "multi".to_string());
                metadata.insert(format!("{prefix}_full_sha256"), full_sha256);
                metadata.insert(format!("{prefix}_full_bytes"), full_bytes.len().to_string());
                metadata.insert(format!("{prefix}_token_dim"), token_dim.to_string());
                metadata.insert(format!("{prefix}_full_tokens"), original_tokens.to_string());
                metadata.insert(format!("{prefix}_full_floats"), original_floats.to_string());
                metadata.insert(
                    format!("{prefix}_stored_preview_tokens"),
                    tokens.len().to_string(),
                );
            }
            SlotVector::Dense { .. } | SlotVector::Absent { .. } => {}
        }
    }
    Ok(())
}
