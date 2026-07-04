use std::collections::{BTreeMap, BTreeSet};

use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Input, Lens, LensId, Modality, Result, SlotShape,
    SlotVector, StructuredValue, decode_structured_record,
};

use crate::frozen::{FrozenLensContract, LensDType, NormPolicy, sha256_digest};
use crate::lens::ensure_input_modality;

#[derive(Clone, Debug)]
pub struct CategoricalOneHotLens {
    id: LensId,
    field: String,
    buckets: Vec<String>,
    lookup: BTreeMap<String, usize>,
    contract: FrozenLensContract,
}

impl CategoricalOneHotLens {
    pub fn new(
        name: impl Into<String>,
        field: impl Into<String>,
        buckets: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self> {
        let name = name.into();
        let field = field.into();
        validate_field(&field)?;
        let buckets = stable_buckets(buckets)?;
        let lookup = buckets
            .iter()
            .enumerate()
            .map(|(idx, bucket)| (bucket.clone(), idx))
            .collect::<BTreeMap<_, _>>();
        let bucket_fingerprint = buckets.join("\u{1f}");
        let contract = FrozenLensContract::new(
            name,
            sha256_digest(&[
                b"structured-categorical-one-hot-v1",
                field.as_bytes(),
                bucket_fingerprint.as_bytes(),
            ]),
            sha256_digest(&[b"structured-categorical-one-hot-data-oblivious"]),
            SlotShape::Dense(buckets.len() as u32),
            Modality::Structured,
            LensDType::F32,
            NormPolicy::Finite,
        );
        Ok(Self {
            id: contract.lens_id(),
            field,
            buckets,
            lookup,
            contract,
        })
    }

    pub fn from_first_appearance(
        name: impl Into<String>,
        field: impl Into<String>,
        values: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self> {
        Self::new(name, field, values)
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn buckets(&self) -> &[String] {
        &self.buckets
    }
}

impl Lens for CategoricalOneHotLens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        SlotShape::Dense(self.buckets.len() as u32)
    }

    fn modality(&self) -> Modality {
        Modality::Structured
    }

    fn measure(&self, input: &Input) -> Result<SlotVector> {
        ensure_input_modality(self, input)?;
        let record = decode_structured_record(&input.bytes)?;
        let value = record.fields.get(&self.field).ok_or_else(|| {
            schema_error(format!(
                "structured categorical field {} is missing",
                self.field
            ))
        })?;
        let category = category_value(value, &self.field)?;
        let Some(index) = self.lookup.get(&category).copied() else {
            return Err(schema_error(format!(
                "structured categorical field {} has unknown bucket {category}",
                self.field
            )));
        };
        let mut data = vec![0.0_f32; self.buckets.len()];
        data[index] = 1.0;
        Ok(SlotVector::Dense {
            dim: self.buckets.len() as u32,
            data,
        })
    }
}

fn stable_buckets(buckets: impl IntoIterator<Item = impl Into<String>>) -> Result<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for bucket in buckets {
        let bucket = bucket.into();
        validate_bucket(&bucket)?;
        if seen.insert(bucket.clone()) {
            out.push(bucket);
        }
    }
    if out.is_empty() {
        return Err(CalyxError::lens_frozen_violation(
            "structured categorical one-hot requires at least one bucket",
        ));
    }
    if out.len() > u32::MAX as usize {
        return Err(CalyxError::lens_dim_mismatch(
            "structured categorical one-hot bucket count exceeds u32",
        ));
    }
    Ok(out)
}

fn category_value(value: &StructuredValue, field: &str) -> Result<String> {
    match value {
        StructuredValue::Text(value) => {
            if value.trim().is_empty() {
                return Err(schema_error(format!(
                    "structured categorical field {field} is empty"
                )));
            }
            Ok(value.clone())
        }
        StructuredValue::Bool(value) => Ok(value.to_string()),
        StructuredValue::I64(value) => Ok(value.to_string()),
        StructuredValue::U64(value) => Ok(value.to_string()),
        _ => Err(schema_error(format!(
            "structured categorical field {field} is not a supported category value"
        ))),
    }
}

fn validate_field(field: &str) -> Result<()> {
    if field.trim().is_empty() {
        return Err(schema_error("structured categorical field name is empty"));
    }
    Ok(())
}

fn validate_bucket(bucket: &str) -> Result<()> {
    if bucket.trim().is_empty() {
        return Err(CalyxError::lens_frozen_violation(
            "structured categorical one-hot bucket is empty",
        ));
    }
    Ok(())
}

fn schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "measure a structured record containing a known categorical bucket",
    }
}
