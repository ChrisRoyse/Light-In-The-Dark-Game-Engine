use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Input, Lens, LensId, Modality, Result, SlotShape,
    SlotVector, StructuredValue, decode_structured_record,
};

use crate::frozen::{FrozenLensContract, LensDType, NormPolicy, sha256_digest};
use crate::lens::ensure_input_modality;

#[derive(Clone, Debug)]
pub struct BooleanLens {
    id: LensId,
    field: String,
    contract: FrozenLensContract,
}

impl BooleanLens {
    pub fn new(name: impl Into<String>, field: impl Into<String>) -> Result<Self> {
        let name = name.into();
        let field = field.into();
        validate_field(&field)?;
        let contract = FrozenLensContract::new(
            name,
            sha256_digest(&[b"structured-boolean-v1", field.as_bytes()]),
            sha256_digest(&[b"structured-boolean-data-oblivious"]),
            SlotShape::Dense(1),
            Modality::Structured,
            LensDType::F32,
            NormPolicy::Finite,
        );
        Ok(Self {
            id: contract.lens_id(),
            field,
            contract,
        })
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn field(&self) -> &str {
        &self.field
    }
}

impl Lens for BooleanLens {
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
            schema_error(format!(
                "structured boolean field {} is missing",
                self.field
            ))
        })?;
        let boolean = match value {
            StructuredValue::Bool(value) => *value,
            _ => {
                return Err(schema_error(format!(
                    "structured boolean field {} is not bool",
                    self.field
                )));
            }
        };
        Ok(SlotVector::Dense {
            dim: 1,
            data: vec![if boolean { 1.0 } else { 0.0 }],
        })
    }
}

fn validate_field(field: &str) -> Result<()> {
    if field.trim().is_empty() {
        return Err(schema_error("structured boolean field name is empty"));
    }
    Ok(())
}

fn schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "measure a structured record containing the requested bool field",
    }
}
