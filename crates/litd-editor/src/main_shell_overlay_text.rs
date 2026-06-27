use litd_engine::{
    EngineError,
    math::Vec2,
    render::{OverlayRect, ui::UiRect},
};

const GLYPH_W: usize = 5;
const GLYPH_H: usize = 7;
const ADVANCE: f32 = 6.0;

pub(super) fn add_text_centered(
    rects: &mut Vec<OverlayRect>,
    bounds: UiRect,
    text: &str,
    max_scale: f32,
    color: [f32; 4],
) -> Result<(), EngineError> {
    let scale = fit_scale(bounds, text, max_scale)?;
    let size = text_size(text, scale);
    let origin = Vec2::new(
        bounds.min.x + (bounds.size().x - size.x) * 0.5,
        bounds.min.y + (bounds.size().y - size.y) * 0.5,
    );
    add_text(rects, origin, text, scale, color)
}

pub(super) fn add_text(
    rects: &mut Vec<OverlayRect>,
    origin: Vec2,
    text: &str,
    scale: f32,
    color: [f32; 4],
) -> Result<(), EngineError> {
    if !origin.is_finite() || !scale.is_finite() || scale <= 0.0 || text.trim().is_empty() {
        return invalid_text("text", "origin, scale, and text must be valid");
    }
    let mut cursor_x = origin.x;
    for ch in text.chars() {
        if ch == ' ' {
            cursor_x += ADVANCE * scale;
            continue;
        }
        let glyph = glyph_rows(ch)?;
        for (row, bits) in glyph.iter().enumerate().take(GLYPH_H) {
            for col in 0..GLYPH_W {
                let mask = 1 << (GLYPH_W - 1 - col);
                if bits & mask != 0 {
                    let min =
                        Vec2::new(cursor_x + col as f32 * scale, origin.y + row as f32 * scale);
                    let max = min + Vec2::splat(scale);
                    rects.push(OverlayRect::new(min, max, color)?);
                }
            }
        }
        cursor_x += ADVANCE * scale;
    }
    Ok(())
}

fn fit_scale(bounds: UiRect, text: &str, max_scale: f32) -> Result<f32, EngineError> {
    let columns = text.chars().count().max(1) as f32 * ADVANCE - 1.0;
    let fit_x = bounds.size().x / columns;
    let fit_y = bounds.size().y / GLYPH_H as f32;
    let scale = max_scale.min(fit_x).min(fit_y).floor().max(1.0);
    if !scale.is_finite() || scale <= 0.0 {
        return invalid_text("fit", "text cannot fit inside target rect");
    }
    Ok(scale)
}

fn text_size(text: &str, scale: f32) -> Vec2 {
    let columns = text.chars().count().max(1) as f32 * ADVANCE - 1.0;
    Vec2::new(columns * scale, GLYPH_H as f32 * scale)
}

fn glyph_rows(ch: char) -> Result<[u8; GLYPH_H], EngineError> {
    match ch.to_ascii_uppercase() {
        'A' => Ok([
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ]),
        'B' => Ok([
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ]),
        'C' => Ok([
            0b01111, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b01111,
        ]),
        'D' => Ok([
            0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110,
        ]),
        'E' => Ok([
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ]),
        'F' => Ok([
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ]),
        'G' => Ok([
            0b01111, 0b10000, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ]),
        'H' => Ok([
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ]),
        'I' => Ok([
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b11111,
        ]),
        'J' => Ok([
            0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100,
        ]),
        'K' => Ok([
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ]),
        'L' => Ok([
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ]),
        'M' => Ok([
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ]),
        'N' => Ok([
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ]),
        'O' => Ok([
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ]),
        'P' => Ok([
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ]),
        'Q' => Ok([
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ]),
        'R' => Ok([
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ]),
        'S' => Ok([
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ]),
        'T' => Ok([
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ]),
        'U' => Ok([
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ]),
        'V' => Ok([
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ]),
        'W' => Ok([
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010,
        ]),
        'X' => Ok([
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ]),
        'Y' => Ok([
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ]),
        'Z' => Ok([
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ]),
        '0' => Ok([
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ]),
        '1' => Ok([
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ]),
        '2' => Ok([
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ]),
        '3' => Ok([
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ]),
        '4' => Ok([
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ]),
        '5' => Ok([
            0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110,
        ]),
        '6' => Ok([
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ]),
        '7' => Ok([
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ]),
        '8' => Ok([
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ]),
        '9' => Ok([
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ]),
        '-' => Ok([
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ]),
        ':' => Ok([
            0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000,
        ]),
        '/' => Ok([
            0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000,
        ]),
        '.' => Ok([
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100,
        ]),
        _ => invalid_text("glyph", format!("unsupported overlay glyph '{ch}'")),
    }
}

fn invalid_text<T>(field: impl Into<String>, reason: impl Into<String>) -> Result<T, EngineError> {
    Err(EngineError::UiRenderInvalidConfig {
        field: format!("editor.shell.text.{}", field.into()),
        reason: reason.into(),
    })
}
