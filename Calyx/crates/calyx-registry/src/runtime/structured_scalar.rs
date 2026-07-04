use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Input, Lens, LensId, Modality, Result, SlotShape,
    SlotVector, StructuredValue, decode_structured_record,
};
use serde::{Deserialize, Serialize};

use crate::frozen::{FrozenLensContract, LensDType, NormPolicy, sha256_digest};
use crate::lens::ensure_input_modality;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScalarFieldNormalization {
    Raw,
    MinMax { min: f64, max: f64 },
    ZScore { mean: f64, std_dev: f64 },
    Log { offset: f64, scale: f64 },
    RankQuantile { cutpoints: Vec<f64> },
}

#[derive(Clone, Debug)]
pub struct ScalarFieldLens {
    id: LensId,
    field: String,
    normalization: ScalarFieldNormalization,
    contract: FrozenLensContract,
}

impl ScalarFieldLens {
    pub fn new(
        name: impl Into<String>,
        field: impl Into<String>,
        normalization: ScalarFieldNormalization,
    ) -> Result<Self> {
        let name = name.into();
        let field = field.into();
        validate_field(&field)?;
        validate_normalization(&normalization)?;
        let contract = FrozenLensContract::new(
            name,
            sha256_digest(&[
                b"structured-scalar-field-v1",
                field.as_bytes(),
                normalization_fingerprint(&normalization).as_bytes(),
            ]),
            sha256_digest(&[b"structured-scalar-field-data-oblivious"]),
            SlotShape::Dense(1),
            Modality::Structured,
            LensDType::F32,
            NormPolicy::Finite,
        );
        Ok(Self {
            id: contract.lens_id(),
            field,
            normalization,
            contract,
        })
    }

    pub fn raw(name: impl Into<String>, field: impl Into<String>) -> Result<Self> {
        Self::new(name, field, ScalarFieldNormalization::Raw)
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn normalization(&self) -> &ScalarFieldNormalization {
        &self.normalization
    }
}

impl Lens for ScalarFieldLens {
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
        ensure_input_modality(self, input)?;
        let record = decode_structured_record(&input.bytes)?;
        let value = record.fields.get(&self.field).ok_or_else(|| {
            schema_error(format!("structured scalar field {} is missing", self.field))
        })?;
        let scalar = numeric_value(value, &self.field)?;
        let normalized = normalize_scalar(scalar, &self.normalization)?;
        Ok(SlotVector::Dense {
            dim: 1,
            data: vec![normalized],
        })
    }
}

fn numeric_value(value: &StructuredValue, field: &str) -> Result<f64> {
    match value {
        StructuredValue::I64(value) => Ok(*value as f64),
        StructuredValue::U64(value) => Ok(*value as f64),
        StructuredValue::F64(value) if value.is_finite() => Ok(*value),
        StructuredValue::F64(_) => Err(CalyxError::lens_numerical_invariant(format!(
            "structured scalar field {field} is non-finite"
        ))),
        _ => Err(schema_error(format!(
            "structured scalar field {field} is not numeric"
        ))),
    }
}

fn normalize_scalar(value: f64, normalization: &ScalarFieldNormalization) -> Result<f32> {
    let out = match normalization {
        ScalarFieldNormalization::Raw => value,
        ScalarFieldNormalization::MinMax { min, max } => (value - min) / (max - min),
        ScalarFieldNormalization::ZScore { mean, std_dev } => (value - mean) / std_dev,
        ScalarFieldNormalization::Log { offset, scale } => {
            let shifted = value + offset;
            if shifted <= 0.0 {
                return Err(CalyxError::lens_numerical_invariant(
                    "structured scalar log normalization requires value + offset > 0",
                ));
            }
            shifted.ln() * scale
        }
        ScalarFieldNormalization::RankQuantile { cutpoints } => {
            let rank = cutpoints.iter().filter(|cut| value >= **cut).count() as f64;
            rank / (cutpoints.len() as f64 + 1.0)
        }
    };
    if !out.is_finite() || out < f32::MIN as f64 || out > f32::MAX as f64 {
        return Err(CalyxError::lens_numerical_invariant(
            "structured scalar normalization produced non-finite f32",
        ));
    }
    Ok(out as f32)
}

fn validate_field(field: &str) -> Result<()> {
    if field.trim().is_empty() {
        return Err(schema_error("structured scalar field name is empty"));
    }
    Ok(())
}

fn validate_normalization(normalization: &ScalarFieldNormalization) -> Result<()> {
    match normalization {
        ScalarFieldNormalization::Raw => Ok(()),
        ScalarFieldNormalization::MinMax { min, max } => {
            finite(*min, "min")?;
            finite(*max, "max")?;
            if max <= min {
                return Err(CalyxError::lens_frozen_violation(
                    "structured scalar min-max normalization requires max > min",
                ));
            }
            Ok(())
        }
        ScalarFieldNormalization::ZScore { mean, std_dev } => {
            finite(*mean, "mean")?;
            finite(*std_dev, "std_dev")?;
            if *std_dev <= 0.0 {
                return Err(CalyxError::lens_frozen_violation(
                    "structured scalar z-score normalization requires std_dev > 0",
                ));
            }
            Ok(())
        }
        ScalarFieldNormalization::Log { offset, scale } => {
            finite(*offset, "offset")?;
            finite(*scale, "scale")?;
            if *scale <= 0.0 {
                return Err(CalyxError::lens_frozen_violation(
                    "structured scalar log normalization requires scale > 0",
                ));
            }
            Ok(())
        }
        ScalarFieldNormalization::RankQuantile { cutpoints } => {
            if cutpoints.is_empty() {
                return Err(CalyxError::lens_frozen_violation(
                    "structured scalar rank-quantile requires at least one cutpoint",
                ));
            }
            for window in cutpoints.windows(2) {
                if window[0] >= window[1] {
                    return Err(CalyxError::lens_frozen_violation(
                        "structured scalar rank-quantile cutpoints must be strictly increasing",
                    ));
                }
            }
            for cutpoint in cutpoints {
                finite(*cutpoint, "cutpoint")?;
            }
            Ok(())
        }
    }
}

fn finite(value: f64, name: &str) -> Result<()> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(CalyxError::lens_frozen_violation(format!(
            "structured scalar normalization {name} is non-finite"
        )))
    }
}

fn normalization_fingerprint(normalization: &ScalarFieldNormalization) -> String {
    match normalization {
        ScalarFieldNormalization::Raw => "raw".to_string(),
        ScalarFieldNormalization::MinMax { min, max } => format!("min-max:{min:e}:{max:e}"),
        ScalarFieldNormalization::ZScore { mean, std_dev } => {
            format!("z-score:{mean:e}:{std_dev:e}")
        }
        ScalarFieldNormalization::Log { offset, scale } => format!("log:{offset:e}:{scale:e}"),
        ScalarFieldNormalization::RankQuantile { cutpoints } => format!(
            "rank-quantile:{}",
            cutpoints
                .iter()
                .map(|cut| format!("{cut:e}"))
                .collect::<Vec<_>>()
                .join(",")
        ),
    }
}

fn schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "measure a structured record containing the requested finite numeric field",
    }
}
