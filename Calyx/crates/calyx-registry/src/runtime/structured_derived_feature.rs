use std::collections::BTreeSet;

use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Input, Lens, LensId, Modality, Result, SlotShape,
    SlotVector, StructuredValue, decode_structured_record,
};
use serde::{Deserialize, Serialize};

use crate::frozen::{FrozenLensContract, LensDType, NormPolicy, sha256_digest};
use crate::lens::ensure_input_modality;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DerivedFeatureFormula {
    Product {
        left: String,
        right: String,
        scale: f64,
        offset: f64,
    },
    Ratio {
        numerator: String,
        denominator: String,
        scale: f64,
        offset: f64,
    },
    Difference {
        minuend: String,
        subtrahend: String,
        scale: f64,
        offset: f64,
    },
    Sum {
        fields: Vec<String>,
        scale: f64,
        offset: f64,
    },
    Linear {
        terms: Vec<DerivedFeatureTerm>,
        intercept: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DerivedFeatureTerm {
    pub field: String,
    pub coefficient: f64,
}

#[derive(Clone, Debug)]
pub struct DerivedFeatureLens {
    id: LensId,
    formula: DerivedFeatureFormula,
    contract: FrozenLensContract,
}

impl DerivedFeatureLens {
    pub fn new(name: impl Into<String>, formula: DerivedFeatureFormula) -> Result<Self> {
        let name = name.into();
        validate_formula(&formula)?;
        let contract = FrozenLensContract::new(
            name,
            sha256_digest(&[
                b"structured-derived-feature-v1",
                formula_fingerprint(&formula).as_bytes(),
            ]),
            sha256_digest(&[b"structured-derived-feature-data-oblivious"]),
            SlotShape::Dense(1),
            Modality::Structured,
            LensDType::F32,
            NormPolicy::Finite,
        );
        Ok(Self {
            id: contract.lens_id(),
            formula,
            contract,
        })
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn formula(&self) -> &DerivedFeatureFormula {
        &self.formula
    }
}

impl Lens for DerivedFeatureLens {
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
        let value = match &self.formula {
            DerivedFeatureFormula::Product {
                left,
                right,
                scale,
                offset,
            } => {
                (numeric_value(record.fields.get(left), left)?
                    * numeric_value(record.fields.get(right), right)?)
                    * scale
                    + offset
            }
            DerivedFeatureFormula::Ratio {
                numerator,
                denominator,
                scale,
                offset,
            } => {
                let denominator_value = numeric_value(record.fields.get(denominator), denominator)?;
                if denominator_value == 0.0 {
                    return Err(CalyxError::lens_numerical_invariant(format!(
                        "structured derived feature denominator field {denominator} is zero"
                    )));
                }
                (numeric_value(record.fields.get(numerator), numerator)? / denominator_value)
                    * scale
                    + offset
            }
            DerivedFeatureFormula::Difference {
                minuend,
                subtrahend,
                scale,
                offset,
            } => {
                (numeric_value(record.fields.get(minuend), minuend)?
                    - numeric_value(record.fields.get(subtrahend), subtrahend)?)
                    * scale
                    + offset
            }
            DerivedFeatureFormula::Sum {
                fields,
                scale,
                offset,
            } => {
                fields
                    .iter()
                    .map(|field| numeric_value(record.fields.get(field), field))
                    .try_fold(0.0, |acc, value| value.map(|value| acc + value))?
                    * scale
                    + offset
            }
            DerivedFeatureFormula::Linear { terms, intercept } => {
                let mut value = *intercept;
                for term in terms {
                    value += numeric_value(record.fields.get(&term.field), &term.field)?
                        * term.coefficient;
                }
                value
            }
        };
        if !value.is_finite() || value < f32::MIN as f64 || value > f32::MAX as f64 {
            return Err(CalyxError::lens_numerical_invariant(
                "structured derived feature produced non-finite f32",
            ));
        }
        Ok(SlotVector::Dense {
            dim: 1,
            data: vec![value as f32],
        })
    }
}

fn validate_formula(formula: &DerivedFeatureFormula) -> Result<()> {
    match formula {
        DerivedFeatureFormula::Product {
            left,
            right,
            scale,
            offset,
        } => {
            validate_field(left)?;
            validate_field(right)?;
            finite(*scale, "product scale")?;
            finite(*offset, "product offset")
        }
        DerivedFeatureFormula::Ratio {
            numerator,
            denominator,
            scale,
            offset,
        } => {
            validate_field(numerator)?;
            validate_field(denominator)?;
            finite(*scale, "ratio scale")?;
            finite(*offset, "ratio offset")
        }
        DerivedFeatureFormula::Difference {
            minuend,
            subtrahend,
            scale,
            offset,
        } => {
            validate_field(minuend)?;
            validate_field(subtrahend)?;
            finite(*scale, "difference scale")?;
            finite(*offset, "difference offset")
        }
        DerivedFeatureFormula::Sum {
            fields,
            scale,
            offset,
        } => {
            validate_field_list(fields, "sum")?;
            finite(*scale, "sum scale")?;
            finite(*offset, "sum offset")
        }
        DerivedFeatureFormula::Linear { terms, intercept } => {
            if terms.is_empty() {
                return Err(CalyxError::lens_frozen_violation(
                    "structured derived linear feature requires at least one term",
                ));
            }
            let mut seen = BTreeSet::new();
            for term in terms {
                validate_field(&term.field)?;
                if !seen.insert(term.field.clone()) {
                    return Err(CalyxError::lens_frozen_violation(format!(
                        "structured derived linear field {} is duplicated",
                        term.field
                    )));
                }
                finite(term.coefficient, "linear coefficient")?;
            }
            finite(*intercept, "linear intercept")
        }
    }
}

fn validate_field_list(fields: &[String], formula: &str) -> Result<()> {
    if fields.is_empty() {
        return Err(CalyxError::lens_frozen_violation(format!(
            "structured derived {formula} feature requires at least one field"
        )));
    }
    let mut seen = BTreeSet::new();
    for field in fields {
        validate_field(field)?;
        if !seen.insert(field.clone()) {
            return Err(CalyxError::lens_frozen_violation(format!(
                "structured derived {formula} field {field} is duplicated"
            )));
        }
    }
    Ok(())
}

fn validate_field(field: &str) -> Result<()> {
    if field.trim().is_empty() {
        return Err(schema_error(
            "structured derived feature field name is empty",
        ));
    }
    Ok(())
}

fn finite(value: f64, name: &str) -> Result<()> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(CalyxError::lens_frozen_violation(format!(
            "structured derived feature {name} is non-finite"
        )))
    }
}

fn numeric_value(value: Option<&StructuredValue>, field: &str) -> Result<f64> {
    let value = value.ok_or_else(|| {
        schema_error(format!(
            "structured derived feature field {field} is missing"
        ))
    })?;
    match value {
        StructuredValue::I64(value) => Ok(*value as f64),
        StructuredValue::U64(value) => Ok(*value as f64),
        StructuredValue::F64(value) if value.is_finite() => Ok(*value),
        StructuredValue::F64(_) => Err(CalyxError::lens_numerical_invariant(format!(
            "structured derived feature field {field} is non-finite"
        ))),
        _ => Err(schema_error(format!(
            "structured derived feature field {field} is not numeric"
        ))),
    }
}

fn formula_fingerprint(formula: &DerivedFeatureFormula) -> String {
    match formula {
        DerivedFeatureFormula::Product {
            left,
            right,
            scale,
            offset,
        } => format!("product:{left}:{right}:{scale:e}:{offset:e}"),
        DerivedFeatureFormula::Ratio {
            numerator,
            denominator,
            scale,
            offset,
        } => format!("ratio:{numerator}:{denominator}:{scale:e}:{offset:e}"),
        DerivedFeatureFormula::Difference {
            minuend,
            subtrahend,
            scale,
            offset,
        } => format!("difference:{minuend}:{subtrahend}:{scale:e}:{offset:e}"),
        DerivedFeatureFormula::Sum {
            fields,
            scale,
            offset,
        } => format!("sum:{}:{scale:e}:{offset:e}", fields.join("\u{1f}")),
        DerivedFeatureFormula::Linear { terms, intercept } => format!(
            "linear:{}:{intercept:e}",
            terms
                .iter()
                .map(|term| format!("{}:{:e}", term.field, term.coefficient))
                .collect::<Vec<_>>()
                .join("\u{1f}")
        ),
    }
}

fn schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "measure a structured record containing all numeric fields required by the frozen derived feature",
    }
}
