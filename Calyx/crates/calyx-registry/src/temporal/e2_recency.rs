use calyx_core::{CalyxError, Input, Lens, LensId, Modality, Result, SlotShape, SlotVector};
use serde::{Deserialize, Serialize};

use crate::frozen::{FrozenLensContract, LensDType, NormPolicy, sha256_digest};

use super::{TEMPORAL_FLAGS, TemporalLensFlags, clamp01, parse_i64_timestamp};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecayFunction {
    Linear { max_age_secs: i64 },
    Exponential { half_life_secs: i64 },
    Step,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct E2RecencyConfig {
    pub decay: DecayFunction,
    pub reference_time: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct E2RecencyLens {
    id: LensId,
    config: E2RecencyConfig,
    contract: FrozenLensContract,
}

impl E2RecencyLens {
    pub fn new(config: E2RecencyConfig) -> Self {
        Self::with_name("E2_recency", config)
    }

    pub fn with_name(name: impl Into<String>, config: E2RecencyConfig) -> Self {
        let name = name.into();
        let contract = temporal_contract(
            name,
            "structured-temporal-recency-v1",
            SlotShape::Dense(1),
            &[
                b"structured-temporal-recency-v1".as_slice(),
                config_fingerprint(&config).as_bytes(),
            ],
        );
        Self {
            id: contract.lens_id(),
            config,
            contract,
        }
    }

    pub const fn config(&self) -> E2RecencyConfig {
        self.config
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub const fn flags(&self) -> TemporalLensFlags {
        TEMPORAL_FLAGS
    }

    pub fn score(&self, event_timestamp: i64) -> f32 {
        self.try_score(event_timestamp)
            .expect("E2RecencyLens::score requires a valid frozen config")
    }

    pub fn try_score(&self, event_timestamp: i64) -> Result<f32> {
        validate_config(&self.config)?;
        let age = (self.config.reference_time - event_timestamp).max(0);
        Ok(match self.config.decay {
            DecayFunction::Linear { max_age_secs } if max_age_secs > 0 => {
                clamp01(1.0 - age as f32 / max_age_secs as f32)
            }
            DecayFunction::Exponential { half_life_secs } if half_life_secs > 0 => {
                (-age as f32 * std::f32::consts::LN_2 / half_life_secs as f32).exp()
            }
            DecayFunction::Step if age < 3_600 => 0.8,
            DecayFunction::Step if age < 86_400 => 0.5,
            DecayFunction::Step => 0.1,
            DecayFunction::Linear { .. } | DecayFunction::Exponential { .. } => {
                unreachable!("validate_config rejects non-positive decay parameters")
            }
        })
    }
}

impl Lens for E2RecencyLens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        SlotShape::Dense(1)
    }

    fn modality(&self) -> Modality {
        Modality::Structured
    }

    fn measure(&self, input: &Input) -> Result<SlotVector> {
        let timestamp = parse_i64_timestamp(&input.bytes, "E2")?;
        Ok(SlotVector::Dense {
            dim: 1,
            data: vec![self.try_score(timestamp)?],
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

fn validate_config(config: &E2RecencyConfig) -> Result<()> {
    match config.decay {
        DecayFunction::Linear { max_age_secs } if max_age_secs <= 0 => {
            Err(CalyxError::lens_frozen_violation(
                "E2 recency linear max_age_secs must be greater than zero",
            ))
        }
        DecayFunction::Exponential { half_life_secs } if half_life_secs <= 0 => {
            Err(CalyxError::lens_frozen_violation(
                "E2 recency exponential half_life_secs must be greater than zero",
            ))
        }
        _ => Ok(()),
    }
}

fn config_fingerprint(config: &E2RecencyConfig) -> String {
    match config.decay {
        DecayFunction::Linear { max_age_secs } => {
            format!("linear:{max_age_secs}:{}", config.reference_time)
        }
        DecayFunction::Exponential { half_life_secs } => {
            format!("exponential:{half_life_secs}:{}", config.reference_time)
        }
        DecayFunction::Step => format!("step:{}", config.reference_time),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(value: i64) -> Input {
        Input::new(Modality::Structured, value.to_le_bytes().to_vec())
    }

    #[test]
    fn linear_decay_matches_hand_math() {
        let lens = E2RecencyLens::new(E2RecencyConfig {
            decay: DecayFunction::Linear {
                max_age_secs: 1_000,
            },
            reference_time: 1_000,
        });

        assert_eq!(lens.measure(&ts(0)).unwrap().as_dense().unwrap(), &[0.0]);
        assert_eq!(lens.measure(&ts(900)).unwrap().as_dense().unwrap(), &[0.9]);
    }

    #[test]
    fn exponential_and_step_decay_match_reference_values() {
        let exp = E2RecencyLens::new(E2RecencyConfig {
            decay: DecayFunction::Exponential {
                half_life_secs: 86_400,
            },
            reference_time: 86_400,
        });
        let step = E2RecencyLens::new(E2RecencyConfig {
            decay: DecayFunction::Step,
            reference_time: 200_000,
        });

        assert!((exp.score(0) - 0.5).abs() < 1e-6);
        assert_eq!(step.score(200_000 - 1_800), 0.8);
        assert_eq!(step.score(200_000 - 43_200), 0.5);
        assert_eq!(step.score(200_000 - 172_800), 0.1);
    }

    #[test]
    fn edge_cases_fail_closed_or_clamp() {
        let future = E2RecencyLens::new(E2RecencyConfig {
            decay: DecayFunction::Linear { max_age_secs: 10 },
            reference_time: 100,
        });
        let zero_linear = E2RecencyLens::new(E2RecencyConfig {
            decay: DecayFunction::Linear { max_age_secs: 0 },
            reference_time: 100,
        });
        let zero_exp = E2RecencyLens::new(E2RecencyConfig {
            decay: DecayFunction::Exponential { half_life_secs: 0 },
            reference_time: 100,
        });

        assert_eq!(future.score(200), 1.0);
        assert_eq!(
            zero_linear.measure(&ts(0)).unwrap_err().code,
            "CALYX_LENS_FROZEN_VIOLATION"
        );
        assert_eq!(
            zero_exp.measure(&ts(0)).unwrap_err().code,
            "CALYX_LENS_FROZEN_VIOLATION"
        );
        assert_eq!(
            future
                .measure(&Input::new(Modality::Structured, vec![1]))
                .unwrap_err()
                .code,
            "CALYX_LENS_DIM_MISMATCH"
        );
    }
}
