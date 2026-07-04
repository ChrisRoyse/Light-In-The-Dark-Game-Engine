//! Canonical deterministic encoding for structured records.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, CxId, Input, InputRef, Modality, Result};

pub const STRUCTURED_ENCODING_VERSION: u8 = 1;
pub const STRUCTURED_METADATA_BYTES_LEN: &str = "structured.canonical_bytes_len";
pub const STRUCTURED_METADATA_BLAKE3: &str = "structured.canonical_blake3";

const MAGIC: &[u8; 8] = b"CXSTRC01";
const TAG_NULL: u8 = 0;
const TAG_BOOL: u8 = 1;
const TAG_I64: u8 = 2;
const TAG_U64: u8 = 3;
const TAG_F64: u8 = 4;
const TAG_TEXT: u8 = 5;
const TAG_BYTES: u8 = 6;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredRecord {
    pub entity_type: String,
    pub fields: BTreeMap<String, StructuredValue>,
}

impl StructuredRecord {
    pub fn new(
        entity_type: impl Into<String>,
        fields: BTreeMap<String, StructuredValue>,
    ) -> Result<Self> {
        let record = Self {
            entity_type: entity_type.into(),
            fields,
        };
        record.validate()?;
        Ok(record)
    }

    pub fn to_input(&self) -> Result<Input> {
        Ok(Input::new(
            Modality::Structured,
            encode_structured_record(self)?,
        ))
    }

    pub fn cx_id(&self, panel_version: u32, vault_salt: &[u8]) -> Result<CxId> {
        Ok(CxId::from_input(
            &encode_structured_record(self)?,
            panel_version,
            vault_salt,
        ))
    }

    fn validate(&self) -> Result<()> {
        if self.entity_type.is_empty() {
            return Err(schema_error("structured entity_type is empty"));
        }
        for (name, value) in &self.fields {
            if name.is_empty() {
                return Err(schema_error("structured field name is empty"));
            }
            value.validate(name)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructuredValue {
    Null,
    Bool(bool),
    I64(i64),
    U64(u64),
    F64(f64),
    Text(String),
    Bytes(Vec<u8>),
}

impl StructuredValue {
    fn validate(&self, field_name: &str) -> Result<()> {
        if let Self::F64(value) = self
            && !value.is_finite()
        {
            return Err(schema_error(format!(
                "structured field {field_name} contains non-finite f64"
            )));
        }
        Ok(())
    }
}

pub fn encode_structured_record(record: &StructuredRecord) -> Result<Vec<u8>> {
    record.validate()?;
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.push(STRUCTURED_ENCODING_VERSION);
    put_bytes(&mut out, record.entity_type.as_bytes())?;
    put_u64(&mut out, record.fields.len())?;
    for (name, value) in &record.fields {
        put_bytes(&mut out, name.as_bytes())?;
        encode_value(value, &mut out)?;
    }
    Ok(out)
}

pub fn decode_structured_record(bytes: &[u8]) -> Result<StructuredRecord> {
    let mut cursor = Cursor::new(bytes);
    cursor.expect(MAGIC)?;
    let version = cursor.u8()?;
    if version != STRUCTURED_ENCODING_VERSION {
        return Err(schema_error(format!(
            "unsupported structured encoding version {version}"
        )));
    }
    let entity_type = cursor.string()?;
    let field_count = cursor.u64()? as usize;
    let mut fields = BTreeMap::new();
    for _ in 0..field_count {
        let name = cursor.string()?;
        let value = cursor.value()?;
        if fields.insert(name.clone(), value).is_some() {
            return Err(schema_error(format!("duplicate structured field {name}")));
        }
    }
    if !cursor.is_empty() {
        return Err(schema_error("structured record has trailing bytes"));
    }
    StructuredRecord::new(entity_type, fields)
}

pub fn structured_input(record: &StructuredRecord) -> Result<Input> {
    record.to_input()
}

pub fn structured_input_ref(input: &Input) -> Result<InputRef> {
    if input.modality != Modality::Structured {
        return Err(schema_error(format!(
            "structured InputRef requires Structured modality, got {:?}",
            input.modality
        )));
    }
    Ok(InputRef {
        hash: *blake3::hash(&input.bytes).as_bytes(),
        pointer: input.pointer.clone(),
        redacted: false,
    })
}

pub fn structured_metadata(input: &Input) -> Result<BTreeMap<String, String>> {
    if input.modality != Modality::Structured {
        return Err(schema_error(format!(
            "structured metadata requires Structured modality, got {:?}",
            input.modality
        )));
    }
    let mut metadata = BTreeMap::new();
    metadata.insert(
        STRUCTURED_METADATA_BYTES_LEN.to_string(),
        input.bytes.len().to_string(),
    );
    metadata.insert(
        STRUCTURED_METADATA_BLAKE3.to_string(),
        hex(blake3::hash(&input.bytes).as_bytes()),
    );
    Ok(metadata)
}

fn encode_value(value: &StructuredValue, out: &mut Vec<u8>) -> Result<()> {
    match value {
        StructuredValue::Null => out.push(TAG_NULL),
        StructuredValue::Bool(value) => {
            out.push(TAG_BOOL);
            out.push(u8::from(*value));
        }
        StructuredValue::I64(value) => {
            out.push(TAG_I64);
            out.extend_from_slice(&value.to_be_bytes());
        }
        StructuredValue::U64(value) => {
            out.push(TAG_U64);
            out.extend_from_slice(&value.to_be_bytes());
        }
        StructuredValue::F64(value) => {
            if !value.is_finite() {
                return Err(schema_error("structured f64 contains non-finite value"));
            }
            out.push(TAG_F64);
            let canonical = if *value == 0.0 { 0.0 } else { *value };
            out.extend_from_slice(&canonical.to_bits().to_be_bytes());
        }
        StructuredValue::Text(value) => {
            out.push(TAG_TEXT);
            put_bytes(out, value.as_bytes())?;
        }
        StructuredValue::Bytes(value) => {
            out.push(TAG_BYTES);
            put_bytes(out, value)?;
        }
    }
    Ok(())
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> Result<()> {
    put_u64(out, bytes.len())?;
    out.extend_from_slice(bytes);
    Ok(())
}

fn put_u64(out: &mut Vec<u8>, value: usize) -> Result<()> {
    let value = u64::try_from(value).map_err(|_| schema_error("structured length exceeds u64"))?;
    out.extend_from_slice(&value.to_be_bytes());
    Ok(())
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn expect(&mut self, expected: &[u8]) -> Result<()> {
        let actual = self.take(expected.len())?;
        if actual == expected {
            Ok(())
        } else {
            Err(schema_error("structured record magic mismatch"))
        }
    }

    fn value(&mut self) -> Result<StructuredValue> {
        let tag = self.u8()?;
        Ok(match tag {
            TAG_NULL => StructuredValue::Null,
            TAG_BOOL => StructuredValue::Bool(self.u8()? != 0),
            TAG_I64 => StructuredValue::I64(i64::from_be_bytes(self.array()?)),
            TAG_U64 => StructuredValue::U64(u64::from_be_bytes(self.array()?)),
            TAG_F64 => {
                let value = f64::from_bits(u64::from_be_bytes(self.array()?));
                if !value.is_finite() {
                    return Err(schema_error("structured f64 contains non-finite value"));
                }
                StructuredValue::F64(value)
            }
            TAG_TEXT => StructuredValue::Text(self.string()?),
            TAG_BYTES => StructuredValue::Bytes(self.bytes()?),
            _ => return Err(schema_error(format!("unknown structured value tag {tag}"))),
        })
    }

    fn string(&mut self) -> Result<String> {
        String::from_utf8(self.bytes()?)
            .map_err(|error| schema_error(format!("structured UTF-8 error: {error}")))
    }

    fn bytes(&mut self) -> Result<Vec<u8>> {
        let len = usize::try_from(self.u64()?)
            .map_err(|_| schema_error("structured length exceeds usize"))?;
        Ok(self.take(len)?.to_vec())
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(*self
            .take(1)?
            .first()
            .expect("Cursor::take(1) returns one byte"))
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?
            .try_into()
            .map_err(|_| schema_error("structured cursor length mismatch"))
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .offset
            .checked_add(len)
            .ok_or_else(|| schema_error("structured cursor overflow"))?;
        let slice = self
            .bytes
            .get(self.offset..end)
            .ok_or_else(|| schema_error("structured record is truncated"))?;
        self.offset = end;
        Ok(slice)
    }

    fn is_empty(&self) -> bool {
        self.offset == self.bytes.len()
    }
}

fn schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "submit a structured record with non-empty names and finite typed values",
    }
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_bytes_are_field_ordered_and_typed() {
        let record = sample_record();
        let input = record.to_input().unwrap();
        let expected = [
            "435853545243303101",
            "000000000000000967616d655f756e6974",
            "0000000000000004",
            "000000000000000763616e5f666c790100",
            "00000000000000046869747303000000000000002a",
            "00000000000000046e616d65050000000000000007536b7953616765",
            "00000000000000057370656564043ff8000000000000",
        ]
        .join("");

        assert_eq!(input.modality, Modality::Structured);
        assert_eq!(hex(&input.bytes), expected);
    }

    #[test]
    fn canonical_bytes_are_deterministic_for_different_insert_order() {
        let first = sample_record();
        let mut reversed = BTreeMap::new();
        reversed.insert("speed".to_string(), StructuredValue::F64(1.5));
        reversed.insert("name".to_string(), StructuredValue::Text("SkySage".into()));
        reversed.insert("hits".to_string(), StructuredValue::U64(42));
        reversed.insert("can_fly".to_string(), StructuredValue::Bool(false));
        let second = StructuredRecord::new("game_unit", reversed).unwrap();

        assert_eq!(
            encode_structured_record(&first).unwrap(),
            encode_structured_record(&second).unwrap()
        );
    }

    #[test]
    fn canonical_bytes_decode_round_trip_and_fail_closed() {
        let record = sample_record();
        let bytes = encode_structured_record(&record).unwrap();
        assert_eq!(decode_structured_record(&bytes).unwrap(), record);
        let truncated = decode_structured_record(&bytes[..bytes.len() - 1]).unwrap_err();
        assert_eq!(truncated.code, CALYX_RECORD_SCHEMA_VIOLATION);
        let bad_magic = decode_structured_record(b"not-structured").unwrap_err();
        assert_eq!(bad_magic.code, CALYX_RECORD_SCHEMA_VIOLATION);
    }

    #[test]
    fn cx_id_uses_canonical_bytes_panel_version_and_salt() {
        let record = sample_record();
        let a = record.cx_id(7, b"vault-salt").unwrap();
        let b = record.cx_id(7, b"vault-salt").unwrap();
        let changed_panel = record.cx_id(8, b"vault-salt").unwrap();

        assert_eq!(a, b);
        assert_ne!(a, changed_panel);
    }

    #[test]
    fn edges_fail_closed() {
        let empty_entity = StructuredRecord::new("", BTreeMap::new()).unwrap_err();
        assert_eq!(empty_entity.code, CALYX_RECORD_SCHEMA_VIOLATION);

        let mut empty_field = BTreeMap::new();
        empty_field.insert("".to_string(), StructuredValue::Bool(true));
        let empty_field = StructuredRecord::new("game_unit", empty_field).unwrap_err();
        assert_eq!(empty_field.code, CALYX_RECORD_SCHEMA_VIOLATION);

        let mut nan = BTreeMap::new();
        nan.insert("speed".to_string(), StructuredValue::F64(f64::NAN));
        let nan = StructuredRecord::new("game_unit", nan).unwrap_err();
        assert_eq!(nan.code, CALYX_RECORD_SCHEMA_VIOLATION);
    }

    fn sample_record() -> StructuredRecord {
        let mut fields = BTreeMap::new();
        fields.insert("name".to_string(), StructuredValue::Text("SkySage".into()));
        fields.insert("speed".to_string(), StructuredValue::F64(1.5));
        fields.insert("can_fly".to_string(), StructuredValue::Bool(false));
        fields.insert("hits".to_string(), StructuredValue::U64(42));
        StructuredRecord::new("game_unit", fields).unwrap()
    }
}
