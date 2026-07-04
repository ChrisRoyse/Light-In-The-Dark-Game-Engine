use std::collections::{BTreeMap, BTreeSet};

use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Input, Lens, LensId, Modality, Result, SlotShape,
    SlotVector, StructuredValue, decode_structured_record,
};

use crate::frozen::{FrozenLensContract, LensDType, NormPolicy, sha256_digest};
use crate::lens::ensure_input_modality;

#[derive(Clone, Debug)]
pub struct OrdinalLens {
    id: LensId,
    field: String,
    levels: Vec<String>,
    lookup: BTreeMap<String, usize>,
    contract: FrozenLensContract,
}

impl OrdinalLens {
    pub fn new(
        name: impl Into<String>,
        field: impl Into<String>,
        levels: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self> {
        let name = name.into();
        let field = field.into();
        validate_field(&field)?;
        let levels = ordered_levels(levels)?;
        let lookup = levels
            .iter()
            .enumerate()
            .map(|(idx, level)| (level.clone(), idx))
            .collect::<BTreeMap<_, _>>();
        let level_fingerprint = levels.join("\u{1f}");
        let contract = FrozenLensContract::new(
            name,
            sha256_digest(&[
                b"structured-ordinal-v1",
                field.as_bytes(),
                level_fingerprint.as_bytes(),
            ]),
            sha256_digest(&[b"structured-ordinal-data-oblivious"]),
            SlotShape::Dense(1),
            Modality::Structured,
            LensDType::F32,
            NormPolicy::Finite,
        );
        Ok(Self {
            id: contract.lens_id(),
            field,
            levels,
            lookup,
            contract,
        })
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn levels(&self) -> &[String] {
        &self.levels
    }
}

impl Lens for OrdinalLens {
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
                "structured ordinal field {} is missing",
                self.field
            ))
        })?;
        let level = ordinal_value(value, &self.field)?;
        let Some(index) = self.lookup.get(&level).copied() else {
            return Err(schema_error(format!(
                "structured ordinal field {} has unknown level {level}",
                self.field
            )));
        };
        let denominator = (self.levels.len() - 1) as f32;
        Ok(SlotVector::Dense {
            dim: 1,
            data: vec![index as f32 / denominator],
        })
    }
}

fn ordered_levels(levels: impl IntoIterator<Item = impl Into<String>>) -> Result<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for level in levels {
        let level = level.into();
        validate_level(&level)?;
        if !seen.insert(level.clone()) {
            return Err(CalyxError::lens_frozen_violation(format!(
                "structured ordinal level {level} is duplicated"
            )));
        }
        out.push(level);
    }
    if out.len() < 2 {
        return Err(CalyxError::lens_frozen_violation(
            "structured ordinal requires at least two ordered levels",
        ));
    }
    Ok(out)
}

fn ordinal_value(value: &StructuredValue, field: &str) -> Result<String> {
    match value {
        StructuredValue::Text(value) => {
            if value.trim().is_empty() {
                return Err(schema_error(format!(
                    "structured ordinal field {field} is empty"
                )));
            }
            Ok(value.clone())
        }
        StructuredValue::Bool(value) => Ok(value.to_string()),
        StructuredValue::I64(value) => Ok(value.to_string()),
        StructuredValue::U64(value) => Ok(value.to_string()),
        _ => Err(schema_error(format!(
            "structured ordinal field {field} is not a supported ordinal value"
        ))),
    }
}

fn validate_field(field: &str) -> Result<()> {
    if field.trim().is_empty() {
        return Err(schema_error("structured ordinal field name is empty"));
    }
    Ok(())
}

fn validate_level(level: &str) -> Result<()> {
    if level.trim().is_empty() {
        return Err(CalyxError::lens_frozen_violation(
            "structured ordinal level is empty",
        ));
    }
    Ok(())
}

fn schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "measure a structured record containing a known ordered category level",
    }
}
