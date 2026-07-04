use std::collections::{BTreeMap, BTreeSet};

use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, Input, Lens, LensId, Modality, Result, SlotShape,
    SlotVector, SparseEntry, StructuredValue, decode_structured_record,
};

use crate::frozen::{FrozenLensContract, LensDType, NormPolicy, sha256_digest};
use crate::lens::ensure_input_modality;

#[derive(Clone, Debug)]
pub struct SetBagLens {
    id: LensId,
    fields: Vec<String>,
    vocabulary: Vec<String>,
    lookup: BTreeMap<String, u32>,
    separator: String,
    contract: FrozenLensContract,
}

impl SetBagLens {
    pub fn new(
        name: impl Into<String>,
        fields: impl IntoIterator<Item = impl Into<String>>,
        vocabulary: impl IntoIterator<Item = impl Into<String>>,
        separator: impl Into<String>,
    ) -> Result<Self> {
        let name = name.into();
        let fields = validate_fields(fields)?;
        let vocabulary = validate_vocabulary(vocabulary)?;
        let separator = separator.into();
        if separator.is_empty() {
            return Err(CalyxError::lens_frozen_violation(
                "structured set bag separator must be non-empty",
            ));
        }
        let lookup = vocabulary
            .iter()
            .enumerate()
            .map(|(idx, token)| (token.clone(), idx as u32))
            .collect::<BTreeMap<_, _>>();
        let contract = FrozenLensContract::new(
            name,
            sha256_digest(&[
                b"structured-set-bag-v1",
                fields.join("\u{1f}").as_bytes(),
                vocabulary.join("\u{1f}").as_bytes(),
                separator.as_bytes(),
            ]),
            sha256_digest(&[b"structured-set-bag-data-oblivious"]),
            SlotShape::Sparse(vocabulary.len() as u32),
            Modality::Structured,
            LensDType::F32,
            NormPolicy::Finite,
        );
        Ok(Self {
            id: contract.lens_id(),
            fields,
            vocabulary,
            lookup,
            separator,
            contract,
        })
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn fields(&self) -> &[String] {
        &self.fields
    }

    pub fn vocabulary(&self) -> &[String] {
        &self.vocabulary
    }

    pub fn separator(&self) -> &str {
        &self.separator
    }
}

impl Lens for SetBagLens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        SlotShape::Sparse(self.vocabulary.len() as u32)
    }

    fn modality(&self) -> Modality {
        Modality::Structured
    }

    fn measure(&self, input: &Input) -> Result<SlotVector> {
        ensure_input_modality(self, input)?;
        let record = decode_structured_record(&input.bytes)?;
        let mut indices = BTreeSet::<u32>::new();
        for field in &self.fields {
            let value = record.fields.get(field).ok_or_else(|| {
                schema_error(format!("structured set bag field {field} is missing"))
            })?;
            for member in set_members(value, field, &self.separator)? {
                let Some(index) = self.lookup.get(&member).copied() else {
                    return Err(schema_error(format!(
                        "structured set bag field {field} has unknown member {member}"
                    )));
                };
                indices.insert(index);
            }
        }
        Ok(SlotVector::Sparse {
            dim: self.vocabulary.len() as u32,
            entries: indices
                .into_iter()
                .map(|idx| SparseEntry { idx, val: 1.0 })
                .collect(),
        })
    }
}

fn validate_fields(fields: impl IntoIterator<Item = impl Into<String>>) -> Result<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for field in fields {
        let field = field.into();
        if field.trim().is_empty() {
            return Err(schema_error("structured set bag field name is empty"));
        }
        if !seen.insert(field.clone()) {
            return Err(CalyxError::lens_frozen_violation(format!(
                "structured set bag field {field} is duplicated"
            )));
        }
        out.push(field);
    }
    if out.is_empty() {
        return Err(CalyxError::lens_frozen_violation(
            "structured set bag requires at least one field",
        ));
    }
    Ok(out)
}

fn validate_vocabulary(
    vocabulary: impl IntoIterator<Item = impl Into<String>>,
) -> Result<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for token in vocabulary {
        let token = token.into();
        if token.trim().is_empty() {
            return Err(CalyxError::lens_frozen_violation(
                "structured set bag vocabulary token is empty",
            ));
        }
        if !seen.insert(token.clone()) {
            return Err(CalyxError::lens_frozen_violation(format!(
                "structured set bag vocabulary token {token} is duplicated"
            )));
        }
        out.push(token);
    }
    if out.is_empty() {
        return Err(CalyxError::lens_frozen_violation(
            "structured set bag requires at least one vocabulary token",
        ));
    }
    if out.len() > u32::MAX as usize {
        return Err(CalyxError::lens_dim_mismatch(
            "structured set bag vocabulary exceeds u32",
        ));
    }
    Ok(out)
}

fn set_members(value: &StructuredValue, field: &str, separator: &str) -> Result<Vec<String>> {
    match value {
        StructuredValue::Text(value) => {
            if value.trim().is_empty() {
                return Ok(Vec::new());
            }
            value
                .split(separator)
                .map(|member| {
                    let member = member.trim();
                    if member.is_empty() {
                        Err(schema_error(format!(
                            "structured set bag field {field} contains an empty member"
                        )))
                    } else {
                        Ok(member.to_string())
                    }
                })
                .collect()
        }
        StructuredValue::Bool(value) => Ok(vec![value.to_string()]),
        StructuredValue::I64(value) => Ok(vec![value.to_string()]),
        StructuredValue::U64(value) => Ok(vec![value.to_string()]),
        _ => Err(schema_error(format!(
            "structured set bag field {field} is not a supported set value"
        ))),
    }
}

fn schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "measure a structured record containing known set members from the frozen vocabulary",
    }
}
