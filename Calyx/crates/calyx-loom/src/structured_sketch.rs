//! Deterministic fixed-width sketches for heterogeneous structured slots.

use calyx_core::{Result, SlotId, SlotVector};
use serde::{Deserialize, Serialize};

use crate::error::{
    CALYX_LOOM_NON_FINITE_VECTOR, CALYX_LOOM_UNSUPPORTED_VECTOR_SHAPE, CALYX_LOOM_ZERO_NORM_VECTOR,
    loom_error,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotSketchInputShape {
    pub slot_id: SlotId,
    pub slot_key: String,
    pub variant: String,
    pub dim: usize,
    pub nnz: usize,
    pub token_count: usize,
}

pub(crate) fn sketch_slot_vector(
    slot_id: SlotId,
    slot_key: &str,
    vector: &SlotVector,
    dim: usize,
) -> Result<(Vec<f32>, SlotSketchInputShape)> {
    vector.validate_schema()?;
    let mut out = vec![0.0_f32; dim];
    out[0] = 1.0;
    add_hashed_feature(&mut out, slot_id, b"slot-present", 1.0)?;
    let shape = match vector {
        SlotVector::Dense { dim, data } => {
            for (idx, value) in data
                .iter()
                .copied()
                .enumerate()
                .filter(|(_, value)| *value != 0.0)
            {
                let mut token = Vec::with_capacity(13);
                token.extend_from_slice(b"dense");
                token.extend_from_slice(&(idx as u64).to_be_bytes());
                add_hashed_feature(&mut out, slot_id, &token, value)?;
            }
            SlotSketchInputShape {
                slot_id,
                slot_key: slot_key.to_string(),
                variant: "dense".to_string(),
                dim: *dim as usize,
                nnz: data.iter().filter(|value| **value != 0.0).count(),
                token_count: 1,
            }
        }
        SlotVector::Sparse { dim, entries } => {
            for entry in entries {
                let mut token = Vec::with_capacity(14);
                token.extend_from_slice(b"sparse");
                token.extend_from_slice(&entry.idx.to_be_bytes());
                add_hashed_feature(&mut out, slot_id, &token, entry.val)?;
            }
            SlotSketchInputShape {
                slot_id,
                slot_key: slot_key.to_string(),
                variant: "sparse".to_string(),
                dim: *dim as usize,
                nnz: entries.len(),
                token_count: 1,
            }
        }
        SlotVector::Multi { token_dim, tokens } => {
            for (token_idx, token_values) in tokens.iter().enumerate() {
                for (value_idx, value) in token_values
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(_, value)| *value != 0.0)
                {
                    let mut token = Vec::with_capacity(21);
                    token.extend_from_slice(b"multi");
                    token.extend_from_slice(&(token_idx as u64).to_be_bytes());
                    token.extend_from_slice(&(value_idx as u64).to_be_bytes());
                    add_hashed_feature(&mut out, slot_id, &token, value)?;
                }
            }
            SlotSketchInputShape {
                slot_id,
                slot_key: slot_key.to_string(),
                variant: "multi".to_string(),
                dim: *token_dim as usize,
                nnz: tokens.iter().map(|token| token.len()).sum(),
                token_count: tokens.len(),
            }
        }
        SlotVector::Absent { .. } => {
            return Err(loom_error(
                CALYX_LOOM_UNSUPPORTED_VECTOR_SHAPE,
                format!("slot {slot_id} is absent and cannot be woven"),
            ));
        }
    };
    normalize_sketch(slot_id, &mut out)?;
    Ok((out, shape))
}

fn add_hashed_feature(out: &mut [f32], slot_id: SlotId, token: &[u8], value: f32) -> Result<()> {
    if !value.is_finite() {
        return Err(loom_error(
            CALYX_LOOM_NON_FINITE_VECTOR,
            format!("slot {} contains a non-finite sketch value", slot_id.get()),
        ));
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"calyx-loom-structured-sketch-v1");
    hasher.update(&slot_id.get().to_be_bytes());
    hasher.update(token);
    let hash = hasher.finalize();
    let bytes = hash.as_bytes();
    let mut bucket = [0_u8; 8];
    bucket.copy_from_slice(&bytes[..8]);
    let index = 1 + (u64::from_be_bytes(bucket) as usize % (out.len() - 1));
    let sign = if bytes[8] & 1 == 0 { 1.0 } else { -1.0 };
    out[index] += sign * value;
    Ok(())
}

fn normalize_sketch(slot_id: SlotId, values: &mut [f32]) -> Result<()> {
    let norm = values.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm <= f32::EPSILON {
        return Err(loom_error(
            CALYX_LOOM_ZERO_NORM_VECTOR,
            format!("slot {} sketch has zero norm", slot_id.get()),
        ));
    }
    for value in values {
        *value /= norm;
    }
    Ok(())
}
