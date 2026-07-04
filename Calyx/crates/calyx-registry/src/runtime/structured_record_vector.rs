use std::collections::BTreeSet;

use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Input, Lens, LensId, Modality, Result, SlotShape,
    SlotVector, StructuredValue, decode_structured_record,
};
use serde::{Deserialize, Serialize};

use crate::frozen::{FrozenLensContract, LensDType, NormPolicy, sha256_digest};
use crate::lens::ensure_input_modality;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordVectorField {
    pub field: String,
    pub offset: f64,
    pub scale: f64,
}

#[derive(Clone, Debug)]
pub struct RecordVectorLens {
    id: LensId,
    fields: Vec<RecordVectorField>,
    contract: FrozenLensContract,
}

impl RecordVectorLens {
    pub fn new(
        name: impl Into<String>,
        fields: impl IntoIterator<Item = RecordVectorField>,
    ) -> Result<Self> {
        let name = name.into();
        let fields = validate_fields(fields)?;
        let contract = FrozenLensContract::new(
            name,
            sha256_digest(&[
                b"structured-record-vector-v1",
                fields_fingerprint(&fields).as_bytes(),
            ]),
            sha256_digest(&[b"structured-record-vector-data-oblivious"]),
            SlotShape::Dense(fields.len() as u32),
            Modality::Structured,
            LensDType::F32,
            NormPolicy::unit(),
        );
        Ok(Self {
            id: contract.lens_id(),
            fields,
            contract,
        })
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn fields(&self) -> &[RecordVectorField] {
        &self.fields
    }
}

impl Lens for RecordVectorLens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        SlotShape::Dense(self.fields.len() as u32)
    }

    fn modality(&self) -> Modality {
        Modality::Structured
    }

    fn measure(&self, input: &Input) -> Result<SlotVector> {
        ensure_input_modality(self, input)?;
        let record = decode_structured_record(&input.bytes)?;
        let mut values = Vec::with_capacity(self.fields.len());
        for spec in &self.fields {
            let value = record.fields.get(&spec.field).ok_or_else(|| {
                schema_error(format!(
                    "structured record vector field {} is missing",
                    spec.field
                ))
            })?;
            let numeric = numeric_value(value, &spec.field)?;
            let normalized = (numeric + spec.offset) * spec.scale;
            if !normalized.is_finite()
                || normalized < f32::MIN as f64
                || normalized > f32::MAX as f64
            {
                return Err(CalyxError::lens_numerical_invariant(format!(
                    "structured record vector field {} normalized outside finite f32",
                    spec.field
                )));
            }
            values.push(normalized as f32);
        }
        normalize_unit(values)
    }
}

fn validate_fields(
    fields: impl IntoIterator<Item = RecordVectorField>,
) -> Result<Vec<RecordVectorField>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for spec in fields {
        if spec.field.trim().is_empty() {
            return Err(schema_error("structured record vector field name is empty"));
        }
        if !seen.insert(spec.field.clone()) {
            return Err(CalyxError::lens_frozen_violation(format!(
                "structured record vector field {} is duplicated",
                spec.field
            )));
        }
        finite(spec.offset, "offset", &spec.field)?;
        finite(spec.scale, "scale", &spec.field)?;
        if spec.scale == 0.0 {
            return Err(CalyxError::lens_frozen_violation(format!(
                "structured record vector field {} scale must be non-zero",
                spec.field
            )));
        }
        out.push(spec);
    }
    if out.is_empty() {
        return Err(CalyxError::lens_frozen_violation(
            "structured record vector requires at least one numeric field",
        ));
    }
    if out.len() > u32::MAX as usize {
        return Err(CalyxError::lens_dim_mismatch(
            "structured record vector field count exceeds u32",
        ));
    }
    Ok(out)
}

fn numeric_value(value: &StructuredValue, field: &str) -> Result<f64> {
    match value {
        StructuredValue::I64(value) => Ok(*value as f64),
        StructuredValue::U64(value) => Ok(*value as f64),
        StructuredValue::F64(value) if value.is_finite() => Ok(*value),
        StructuredValue::F64(_) => Err(CalyxError::lens_numerical_invariant(format!(
            "structured record vector field {field} is non-finite"
        ))),
        _ => Err(schema_error(format!(
            "structured record vector field {field} is not numeric"
        ))),
    }
}

fn normalize_unit(values: Vec<f32>) -> Result<SlotVector> {
    let norm_sq = values
        .iter()
        .map(|value| (*value as f64) * (*value as f64))
        .sum::<f64>();
    if !norm_sq.is_finite() || norm_sq <= 0.0 {
        return Err(CalyxError::lens_numerical_invariant(
            "structured record vector cannot normalize a zero or non-finite vector",
        ));
    }
    let norm = norm_sq.sqrt() as f32;
    let data = values
        .into_iter()
        .map(|value| value / norm)
        .collect::<Vec<_>>();
    Ok(SlotVector::Dense {
        dim: data.len() as u32,
        data,
    })
}

fn finite(value: f64, name: &str, field: &str) -> Result<()> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(CalyxError::lens_frozen_violation(format!(
            "structured record vector field {field} {name} is non-finite"
        )))
    }
}

fn fields_fingerprint(fields: &[RecordVectorField]) -> String {
    fields
        .iter()
        .map(|spec| format!("{}:{:e}:{:e}", spec.field, spec.offset, spec.scale))
        .collect::<Vec<_>>()
        .join("\u{1f}")
}

fn schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "measure a structured record containing all configured numeric fields",
    }
}
