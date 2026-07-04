use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Input, Lens, LensId, Modality, Result, SlotShape,
    SlotVector, StructuredValue, decode_structured_record,
};

use crate::frozen::{FrozenLensContract, LensDType, NormPolicy, sha256_digest};
use crate::lens::ensure_input_modality;

#[derive(Clone, Debug)]
pub struct HashedFeatureLens {
    id: LensId,
    field: String,
    dim: u32,
    salt: String,
    contract: FrozenLensContract,
}

impl HashedFeatureLens {
    pub fn new(
        name: impl Into<String>,
        field: impl Into<String>,
        dim: u32,
        salt: impl Into<String>,
    ) -> Result<Self> {
        let name = name.into();
        let field = field.into();
        let salt = salt.into();
        validate_field(&field)?;
        if dim == 0 {
            return Err(CalyxError::lens_frozen_violation(
                "structured hashed feature dimension must be greater than zero",
            ));
        }
        let contract = FrozenLensContract::new(
            name,
            sha256_digest(&[
                b"structured-hashed-feature-v1",
                field.as_bytes(),
                dim.to_string().as_bytes(),
                salt.as_bytes(),
            ]),
            sha256_digest(&[b"structured-hashed-feature-data-oblivious"]),
            SlotShape::Dense(dim),
            Modality::Structured,
            LensDType::F32,
            NormPolicy::unit(),
        );
        Ok(Self {
            id: contract.lens_id(),
            field,
            dim,
            salt,
            contract,
        })
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn dim(&self) -> u32 {
        self.dim
    }

    pub fn salt(&self) -> &str {
        &self.salt
    }

    pub fn bucket_and_sign(&self, value: &str) -> (usize, f32) {
        bucket_and_sign(&self.field, self.dim, &self.salt, value)
    }
}

impl Lens for HashedFeatureLens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        SlotShape::Dense(self.dim)
    }

    fn modality(&self) -> Modality {
        Modality::Structured
    }

    fn measure(&self, input: &Input) -> Result<SlotVector> {
        ensure_input_modality(self, input)?;
        let record = decode_structured_record(&input.bytes)?;
        let value = record.fields.get(&self.field).ok_or_else(|| {
            schema_error(format!(
                "structured hashed feature field {} is missing",
                self.field
            ))
        })?;
        let feature = feature_value(value, &self.field)?;
        let (bucket, sign) = self.bucket_and_sign(&feature);
        let mut data = vec![0.0_f32; self.dim as usize];
        data[bucket] = sign;
        Ok(SlotVector::Dense {
            dim: self.dim,
            data,
        })
    }
}

fn bucket_and_sign(field: &str, dim: u32, salt: &str, value: &str) -> (usize, f32) {
    let mut hasher = blake3::Hasher::new();
    for part in [
        b"structured-hashed-feature-v1".as_slice(),
        salt.as_bytes(),
        field.as_bytes(),
        value.as_bytes(),
    ] {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    let digest = hasher.finalize();
    let bytes = digest.as_bytes();
    let bucket_seed = u64::from_le_bytes(bytes[0..8].try_into().expect("bucket seed"));
    let bucket = (bucket_seed % dim as u64) as usize;
    let sign = if bytes[8] & 1 == 0 { 1.0 } else { -1.0 };
    (bucket, sign)
}

fn feature_value(value: &StructuredValue, field: &str) -> Result<String> {
    match value {
        StructuredValue::Text(value) => {
            if value.trim().is_empty() {
                return Err(schema_error(format!(
                    "structured hashed feature field {field} is empty"
                )));
            }
            Ok(value.clone())
        }
        StructuredValue::Bool(value) => Ok(value.to_string()),
        StructuredValue::I64(value) => Ok(value.to_string()),
        StructuredValue::U64(value) => Ok(value.to_string()),
        _ => Err(schema_error(format!(
            "structured hashed feature field {field} is not a supported feature value"
        ))),
    }
}

fn validate_field(field: &str) -> Result<()> {
    if field.trim().is_empty() {
        return Err(schema_error(
            "structured hashed feature field name is empty",
        ));
    }
    Ok(())
}

fn schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "measure a structured record containing a stable high-cardinality feature value",
    }
}
