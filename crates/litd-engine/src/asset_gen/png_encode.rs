//! Minimal, dependency-free, deterministic PNG encoder for the concept-art generator (#789).
//!
//! The engine has no raster-image crate in its dependency set, and the zero-paid / minimal-deps
//! doctrine discourages adding one just to write a debug image. A PNG is a container of length-
//! prefixed, CRC32-checked chunks whose pixel payload is a zlib stream; a *stored* (uncompressed)
//! DEFLATE block is a fully spec-valid zlib stream and needs no compressor. This module emits an
//! 8-bit RGBA (color type 6) PNG that any conformant decoder (browsers, `System.Drawing`, the
//! `image` crate) opens, which is exactly what an independent FSV readback needs.
//!
//! Output is byte-for-byte deterministic for identical pixels, satisfying the runtime freeze
//! contract (#725).

/// Encode an 8-bit RGBA image (`rgba.len() == width * height * 4`) as PNG bytes.
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err(format!("png dimensions must be non-zero, got {width}x{height}"));
    }
    let expected = width as usize * height as usize * 4;
    if rgba.len() != expected {
        return Err(format!(
            "png rgba length {} does not match {width}x{height}x4 = {expected}",
            rgba.len()
        ));
    }

    let mut out = Vec::new();
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    // IHDR: width, height, bit depth 8, color type 6 (RGBA), compression 0, filter 0, interlace 0.
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    write_chunk(&mut out, b"IHDR", &ihdr);

    // Raw scanlines: each row prefixed with filter type 0 (None).
    let stride = width as usize * 4;
    let mut raw = Vec::with_capacity(height as usize * (stride + 1));
    for row in 0..height as usize {
        raw.push(0);
        raw.extend_from_slice(&rgba[row * stride..(row + 1) * stride]);
    }

    let idat = zlib_stored(&raw);
    write_chunk(&mut out, b"IDAT", &idat);
    write_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

fn write_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let crc = crc32(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// Wrap `data` in a zlib stream using only stored (uncompressed) DEFLATE blocks. Each stored
/// block carries at most 65535 bytes; the final block sets BFINAL.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    // zlib header: CMF=0x78 (deflate, 32K window), FLG=0x01 (fastest, checkbits valid).
    out.push(0x78);
    out.push(0x01);

    let mut offset = 0usize;
    if data.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
    }
    while offset < data.len() {
        let remaining = data.len() - offset;
        let block = remaining.min(0xFFFF);
        let bfinal = if offset + block >= data.len() { 1 } else { 0 };
        out.push(bfinal); // BFINAL bit + BTYPE 00 (stored), rest of byte unused.
        let len = block as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(&data[offset..offset + block]);
        offset += block;
    }

    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// Standard PNG CRC-32 (polynomial 0xEDB88320, reflected).
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Adler-32 checksum for the zlib trailer.
pub fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in bytes {
        a = (a + byte as u32) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}
