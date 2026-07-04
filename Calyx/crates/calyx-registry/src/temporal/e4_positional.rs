use calyx_core::{Input, Lens, LensId, Modality, Result, SlotShape, SlotVector};
use serde::{Deserialize, Serialize};

use crate::frozen::{FrozenLensContract, LensDType, NormPolicy, sha256_digest};

use super::{TEMPORAL_FLAGS, TemporalLensFlags, parse_position_total};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SequenceDirection {
    Forward,
    Backward,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MultiAnchorMode {
    First,
    Last,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SequenceOptions {
    pub direction: SequenceDirection,
    pub multi_anchor: MultiAnchorMode,
}

impl Default for SequenceOptions {
    fn default() -> Self {
        Self {
            direction: SequenceDirection::Both,
            multi_anchor: MultiAnchorMode::All,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct E4PositionalConfig {
    pub options: SequenceOptions,
}

#[derive(Clone, Debug, PartialEq)]
pub struct E4PositionalLens {
    id: LensId,
    config: E4PositionalConfig,
    contract: FrozenLensContract,
}

impl E4PositionalLens {
    pub fn new(config: E4PositionalConfig) -> Self {
        Self::with_name("E4_positional", config)
    }

    pub fn with_name(name: impl Into<String>, config: E4PositionalConfig) -> Self {
        let name = name.into();
        let contract = temporal_contract(
            name,
            "structured-temporal-positional-v1",
            SlotShape::Dense(4),
            &[
                b"structured-temporal-positional-v1".as_slice(),
                config_fingerprint(&config).as_bytes(),
            ],
        );
        Self {
            id: contract.lens_id(),
            config,
            contract,
        }
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub const fn config(&self) -> E4PositionalConfig {
        self.config
    }

    pub const fn flags(&self) -> TemporalLensFlags {
        TEMPORAL_FLAGS
    }

    pub fn encode(&self, position: u64, total: u64) -> [f32; 4] {
        self.try_encode(position, total)
            .expect("E4PositionalLens::encode requires position <= total and total > 0")
    }

    pub fn try_encode(&self, position: u64, total: u64) -> Result<[f32; 4]> {
        parse_position_total(&packed_position_total(position, total), "E4")?;
        let denominator = total.max(1) as f32;
        let pos_ratio = (position as f32 / denominator).clamp(0.0, 1.0);
        let bwd_ratio = 1.0 - pos_ratio;
        let mut data = [
            (pos_ratio * std::f32::consts::PI).sin(),
            (pos_ratio * std::f32::consts::PI).cos(),
            (bwd_ratio * std::f32::consts::PI).sin(),
            (bwd_ratio * std::f32::consts::PI).cos(),
        ];
        match self.config.options.direction {
            SequenceDirection::Forward => {
                data[2] = 0.0;
                data[3] = 0.0;
            }
            SequenceDirection::Backward => {
                data[0] = 0.0;
                data[1] = 0.0;
            }
            SequenceDirection::Both => {}
        }
        Ok(data)
    }
}

impl Lens for E4PositionalLens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        SlotShape::Dense(4)
    }

    fn modality(&self) -> Modality {
        Modality::Structured
    }

    fn measure(&self, input: &Input) -> Result<SlotVector> {
        let (position, total) = parse_position_total(&input.bytes, "E4")?;
        Ok(SlotVector::Dense {
            dim: 4,
            data: self.try_encode(position, total)?.to_vec(),
        })
    }
}

fn temporal_contract(
    name: String,
    family: &'static str,
    shape: SlotShape,
    weight_parts: &[&[u8]],
) -> FrozenLensContract {
    FrozenLensContract::new(
        name,
        sha256_digest(weight_parts),
        sha256_digest(&[family.as_bytes(), b"data-oblivious"]),
        shape,
        Modality::Structured,
        LensDType::F32,
        NormPolicy::Finite,
    )
}

fn config_fingerprint(config: &E4PositionalConfig) -> String {
    format!(
        "direction={:?};multi_anchor={:?}",
        config.options.direction, config.options.multi_anchor
    )
}

fn packed_position_total(position: u64, total: u64) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&position.to_le_bytes());
    bytes[8..].copy_from_slice(&total.to_le_bytes());
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(position: u64, total: u64) -> Input {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&position.to_le_bytes());
        bytes.extend_from_slice(&total.to_le_bytes());
        Input::new(Modality::Structured, bytes)
    }

    #[test]
    fn midpoint_and_boundaries_match_hand_math() {
        let lens = E4PositionalLens::new(E4PositionalConfig {
            options: SequenceOptions::default(),
        });

        assert_close(&lens.encode(0, 10), &[0.0, 1.0, 0.0, -1.0], 1e-6);
        assert_close(&lens.encode(5, 10), &[1.0, 0.0, 1.0, 0.0], 1e-6);
        assert_close(&lens.encode(10, 10), &[0.0, -1.0, 0.0, 1.0], 1e-5);
    }

    #[test]
    fn direction_masks_and_edges_are_finite() {
        let forward = E4PositionalLens::new(E4PositionalConfig {
            options: SequenceOptions {
                direction: SequenceDirection::Forward,
                multi_anchor: MultiAnchorMode::All,
            },
        });
        let all = E4PositionalLens::new(E4PositionalConfig {
            options: SequenceOptions::default(),
        });

        assert_eq!(&forward.encode(5, 10)[2..4], &[0.0, 0.0]);
        assert_eq!(
            all.measure(&input(10, 0)).unwrap_err().code,
            "CALYX_LENS_DIM_MISMATCH"
        );
        assert!(
            all.encode(u64::MAX, u64::MAX)
                .iter()
                .all(|value| value.is_finite())
        );
        assert_eq!(
            all.measure(&Input::new(Modality::Structured, vec![1]))
                .unwrap_err()
                .code,
            "CALYX_LENS_DIM_MISMATCH"
        );
        assert_eq!(
            all.measure(&input(5, 10))
                .unwrap()
                .as_dense()
                .unwrap()
                .len(),
            4
        );
    }

    fn assert_close(actual: &[f32; 4], expected: &[f32; 4], tolerance: f32) {
        for (actual, expected) in actual.iter().zip(expected) {
            assert!((*actual - *expected).abs() <= tolerance);
        }
    }
}
