use calyx_core::{CalyxError, Input, Result};

use super::axis::MultimodalAxis;

pub fn validate_input(axis: MultimodalAxis, input: &Input) -> Result<()> {
    if input.bytes.is_empty() {
        return Err(invalid_input(axis, "input is empty"));
    }
    match axis {
        MultimodalAxis::Image => validate_image(&input.bytes),
        MultimodalAxis::Audio => validate_audio(&input.bytes),
        MultimodalAxis::Protein => validate_alpha(&input.bytes, axis, b"ACDEFGHIKLMNPQRSTVWY"),
        MultimodalAxis::Dna => validate_alpha(&input.bytes, axis, b"ACGTN"),
        MultimodalAxis::Molecule => validate_smiles(&input.bytes),
    }
}

fn validate_image(bytes: &[u8]) -> Result<()> {
    let png = valid_png(bytes);
    let jpeg = valid_jpeg(bytes);
    if png || jpeg {
        Ok(())
    } else {
        Err(invalid_input(
            MultimodalAxis::Image,
            "expected structurally valid PNG or JPEG bytes",
        ))
    }
}

fn validate_audio(bytes: &[u8]) -> Result<()> {
    if valid_wave(bytes) {
        Ok(())
    } else {
        Err(invalid_input(
            MultimodalAxis::Audio,
            "expected structurally valid RIFF/WAVE bytes",
        ))
    }
}

fn valid_png(bytes: &[u8]) -> bool {
    if bytes.len() < 33 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return false;
    }
    let ihdr_len = u32::from_be_bytes(bytes[8..12].try_into().expect("slice length checked"));
    if ihdr_len != 13 || &bytes[12..16] != b"IHDR" {
        return false;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().expect("slice length checked"));
    let height = u32::from_be_bytes(bytes[20..24].try_into().expect("slice length checked"));
    if width == 0 || height == 0 {
        return false;
    }
    let mut cursor = 8_usize;
    while cursor.checked_add(12).is_some_and(|min| min <= bytes.len()) {
        let len = u32::from_be_bytes(
            bytes[cursor..cursor + 4]
                .try_into()
                .expect("slice length checked"),
        ) as usize;
        let kind = &bytes[cursor + 4..cursor + 8];
        let Some(next) = cursor
            .checked_add(12)
            .and_then(|base| base.checked_add(len))
        else {
            return false;
        };
        if next > bytes.len() {
            return false;
        }
        if kind == b"IEND" {
            return len == 0 && next == bytes.len();
        }
        cursor = next;
    }
    false
}

fn valid_jpeg(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes.starts_with(&[0xff, 0xd8, 0xff]) && bytes.ends_with(&[0xff, 0xd9])
}

fn valid_wave(bytes: &[u8]) -> bool {
    if bytes.len() < 44 || !bytes.starts_with(b"RIFF") || &bytes[8..12] != b"WAVE" {
        return false;
    }
    let declared = u32::from_le_bytes(bytes[4..8].try_into().expect("slice length checked"));
    declared as usize + 8 == bytes.len() && &bytes[12..16] == b"fmt "
}

fn validate_alpha(bytes: &[u8], axis: MultimodalAxis, allowed: &[u8]) -> Result<()> {
    let ok = bytes
        .iter()
        .copied()
        .all(|byte| allowed.contains(&byte.to_ascii_uppercase()));
    if ok {
        Ok(())
    } else {
        Err(invalid_input(axis, "contains unsupported sequence symbol"))
    }
}

fn validate_smiles(bytes: &[u8]) -> Result<()> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| invalid_input(MultimodalAxis::Molecule, "SMILES input is not UTF-8"))?;
    let allowed = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789[]()=#@+-/\\\\.%";
    if text.chars().any(|ch| ch.is_ascii_alphabetic())
        && text.chars().all(|ch| allowed.contains(ch))
    {
        Ok(())
    } else {
        Err(invalid_input(
            MultimodalAxis::Molecule,
            "SMILES contains unsupported token",
        ))
    }
}

fn invalid_input(axis: MultimodalAxis, message: &str) -> CalyxError {
    CalyxError::lens_dim_mismatch(format!("{} adapter {message}", axis.as_str()))
}
