//! Host-owned, guest-supplied font atlases. The guest sends only copied bytes;
//! no font file handle, native font API, callback or pointer is retained.
//!
//! Exact wire layouts (all integers little-endian; all replies are checked
//! against the caller's reply capacity before any state changes):
//!
//! * Op 195 `create` request: `width u32, height u32, glyph_count u32,
//!   kern_count u32, flags u32, reserved u32` (24 bytes), followed by exactly
//!   `width * height * 4` RGBA8 pixels, then `glyph_count` glyph records of
//!   `codepoint u32, x u32, y u32, w u32, h u32, advance u32, bearing_x i32,
//!   bearing_y i32` (32 bytes each), then `kern_count` kern records of
//!   `first u32, second u32, offset i32` (12 bytes each). No trailing bytes.
//!   Reply: `font_id u64` (8 bytes).
//! * Op 196 `glyph` request: `font u64, codepoint u32, scale u32` (16 bytes).
//!   Reply: `width u32, height u32, advance u32, bearing_x i32, bearing_y i32,
//!   reserved u32` (24 bytes), followed by nearest-neighbour scaled RGBA8.
//!   `scale == 0` means original size; `1..=4` multiplies by that integer.
//! * Op 197 `measure` request: `font u64, count u32, flags u32` (16 bytes),
//!   followed by `count * u32` codepoints. Reply: `advance u32, glyph_count u32,
//!   reserved u32, reserved u32` (16 bytes). `flags` bit 0 enables signed
//!   kerning between adjacent codepoints.
//! * Op 198 `release` request: `font u64` (8 bytes). Reply is empty.
//!
//! Unknown font IDs and unknown codepoints return `Denied` consistently for
//! every operation, including release: release is deliberately **not**
//! idempotent, so a second release reports `Denied`. IDs come from
//! `super::identifier()` and are never reused, even after release.

use super::{identifier, protocol::Request, Error, Result};
use std::{collections::BTreeMap, sync::Mutex};

pub const HEADER_LEN: usize = 24;
pub const GLYPH_RECORD_LEN: usize = 32;
pub const KERN_RECORD_LEN: usize = 12;
pub const GLYPH_REPLY_HEADER_LEN: usize = 24;
pub const MEASURE_REPLY_LEN: usize = 16;
pub const MAX_DIM: u32 = 1024;
pub const MAX_PIXELS: usize = 4 * 1024 * 1024;
pub const MAX_GLYPHS: usize = 512;
pub const MAX_KERNS: usize = 8192;
pub const MAX_MEASURE: usize = 4096;
pub const MAX_ATLASES: usize = 16;
pub const MAX_ATLAS_BYTES: usize = 32 * 1024 * 1024;
pub const KERN_FLAG: u32 = 1;

fn room(capacity: usize, needed: usize) -> Result<()> {
    if capacity >= needed {
        Ok(())
    } else {
        Err(Error::Invalid)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StoredGlyph {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    advance: u32,
    bearing_x: i32,
    bearing_y: i32,
}

struct Atlas {
    width: u32,
    rgba: std::sync::Arc<[u8]>,
    glyphs: BTreeMap<u32, StoredGlyph>,
    kerns: BTreeMap<(u32, u32), i32>,
}

#[derive(Default)]
struct State {
    fonts: BTreeMap<u64, Atlas>,
    bytes: usize,
}

/// Session-owned registry of copied atlases. Clone-free and host-only: the
/// guest can only refer to opaque IDs returned by `create`.
#[derive(Default)]
pub struct Atlases {
    state: Mutex<State>,
}

impl Atlases {
    /// Op 195. Decodes and copies the whole atlas before publishing an ID.
    pub fn create(&self, bytes: &[u8], capacity: usize) -> Result<Vec<u8>> {
        room(capacity, 8)?;
        let atlas = parse(bytes)?;
        let mut state = self.state.lock().map_err(|_| Error::Failed)?;
        if state.fonts.len() >= MAX_ATLASES
            || atlas.rgba.len() > MAX_ATLAS_BYTES.saturating_sub(state.bytes)
        {
            return Err(Error::Busy);
        }
        let id = identifier()?;
        state.bytes += atlas.rgba.len();
        state.fonts.insert(id, atlas);
        Ok(id.to_le_bytes().to_vec())
    }

    /// Op 196. Returns the 24-byte glyph header followed by scaled RGBA8.
    /// Unknown font/codepoint is `Denied`; `scale > 4` is `Invalid`.
    pub fn glyph(&self, bytes: &[u8], capacity: usize) -> Result<Vec<u8>> {
        let request = decode_glyph(bytes)?;
        if request.scale > 4 {
            return Err(Error::Invalid);
        }
        let state = self.state.lock().map_err(|_| Error::Failed)?;
        let atlas = state.fonts.get(&request.font).ok_or(Error::Denied)?;
        let glyph = atlas.glyphs.get(&request.codepoint).ok_or(Error::Denied)?;
        let factor = if request.scale == 0 {
            1usize
        } else {
            request.scale as usize
        };
        let width = (glyph.w as usize).checked_mul(factor).ok_or(Error::Busy)?;
        let height = (glyph.h as usize).checked_mul(factor).ok_or(Error::Busy)?;
        let pixels = width
            .checked_mul(height)
            .and_then(|count| count.checked_mul(4))
            .ok_or(Error::Busy)?;
        if pixels > MAX_PIXELS {
            return Err(Error::Busy);
        }
        room(capacity, GLYPH_REPLY_HEADER_LEN + pixels)?;
        let mut out = Vec::with_capacity(GLYPH_REPLY_HEADER_LEN + pixels);
        out.extend((width as u32).to_le_bytes());
        out.extend((height as u32).to_le_bytes());
        out.extend(glyph.advance.to_le_bytes());
        out.extend(glyph.bearing_x.to_le_bytes());
        out.extend(glyph.bearing_y.to_le_bytes());
        out.extend(0u32.to_le_bytes());
        let stride = atlas.width as usize * 4;
        for y in 0..height {
            let source_y = glyph.y as usize + y / factor;
            let row = source_y * stride;
            for x in 0..width {
                let source_x = glyph.x as usize + x / factor;
                let at = row + source_x * 4;
                out.extend_from_slice(&atlas.rgba[at..at + 4]);
            }
        }
        Ok(out)
    }

    /// Op 197. Signed kerns are applied between adjacent codepoints, then the
    /// accumulated `i64` total is clamped into the `u32` reply.
    /// `glyph_count` is the number of resolved codepoints, i.e. `count`.
    pub fn measure(&self, bytes: &[u8], capacity: usize) -> Result<Vec<u8>> {
        room(capacity, MEASURE_REPLY_LEN)?;
        let (font, count, flags, codepoints) = decode_measure(bytes)?;
        if flags & !KERN_FLAG != 0 {
            return Err(Error::Invalid);
        }
        let state = self.state.lock().map_err(|_| Error::Failed)?;
        let atlas = state.fonts.get(&font).ok_or(Error::Denied)?;
        let mut total = 0i64;
        for (index, codepoint) in codepoints.iter().enumerate() {
            let glyph = atlas.glyphs.get(codepoint).ok_or(Error::Denied)?;
            total += i64::from(glyph.advance);
            if flags & KERN_FLAG != 0 && index > 0 {
                let pair = (codepoints[index - 1], *codepoint);
                total += i64::from(*atlas.kerns.get(&pair).unwrap_or(&0));
            }
        }
        let advance = total.clamp(0, i64::from(u32::MAX)) as u32;
        Ok([
            advance.to_le_bytes().as_slice(),
            &(count as u32).to_le_bytes(),
            &0u32.to_le_bytes(),
            &0u32.to_le_bytes(),
        ]
        .concat())
    }

    /// Op 198. Unknown/release-twice is `Denied` (not idempotent).
    pub fn release(&self, bytes: &[u8], capacity: usize) -> Result<Vec<u8>> {
        room(capacity, 0)?;
        let font = decode_release(bytes)?;
        let mut state = self.state.lock().map_err(|_| Error::Failed)?;
        let atlas = state.fonts.remove(&font).ok_or(Error::Denied)?;
        state.bytes -= atlas.rgba.len();
        Ok(Vec::new())
    }
}

/// Byte length of a complete create request with the given header counts.
pub fn atlas_len(width: u32, height: u32, glyph_count: u32, kern_count: u32) -> Result<usize> {
    if width == 0
        || height == 0
        || width > MAX_DIM
        || height > MAX_DIM
        || glyph_count > MAX_GLYPHS as u32
        || kern_count > MAX_KERNS as u32
    {
        return Err(Error::Invalid);
    }
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .and_then(|count| count.checked_mul(4))
        .ok_or(Error::Invalid)?;
    if pixels > MAX_PIXELS {
        return Err(Error::Invalid);
    }
    HEADER_LEN
        .checked_add(pixels)
        .and_then(|len| len.checked_add(glyph_count as usize * GLYPH_RECORD_LEN))
        .and_then(|len| len.checked_add(kern_count as usize * KERN_RECORD_LEN))
        .ok_or(Error::Invalid)
}

fn parse(bytes: &[u8]) -> Result<Atlas> {
    let mut r = Request(bytes);
    let width = r.u32()?;
    let height = r.u32()?;
    let glyph_count = r.u32()?;
    let kern_count = r.u32()?;
    let flags = r.u32()?;
    let reserved = r.u32()?;
    if flags != 0 || reserved != 0 {
        return Err(Error::Invalid);
    }
    let expected = atlas_len(width, height, glyph_count, kern_count)?;
    if bytes.len() != expected {
        return Err(Error::Invalid);
    }
    let pixels = (width as usize) * (height as usize) * 4;
    let rgba: std::sync::Arc<[u8]> = std::sync::Arc::from(r.bytes(pixels)?.to_vec());
    let mut glyphs = BTreeMap::new();
    for _ in 0..glyph_count {
        let codepoint = r.u32()?;
        let x = r.u32()?;
        let y = r.u32()?;
        let w = r.u32()?;
        let h = r.u32()?;
        let advance = r.u32()?;
        let bearing_x = i32::from_le_bytes(r.bytes(4)?.try_into().unwrap());
        let bearing_y = i32::from_le_bytes(r.bytes(4)?.try_into().unwrap());
        if glyphs.contains_key(&codepoint)
            || u64::from(x) + u64::from(w) > u64::from(width)
            || u64::from(y) + u64::from(h) > u64::from(height)
        {
            return Err(Error::Invalid);
        }
        glyphs.insert(
            codepoint,
            StoredGlyph {
                x,
                y,
                w,
                h,
                advance,
                bearing_x,
                bearing_y,
            },
        );
    }
    let entries: Vec<_> = glyphs.values().collect();
    for (index, first) in entries.iter().enumerate() {
        for second in entries.iter().skip(index + 1) {
            if first.w != 0
                && first.h != 0
                && second.w != 0
                && second.h != 0
                && u64::from(first.x) < u64::from(second.x) + u64::from(second.w)
                && u64::from(second.x) < u64::from(first.x) + u64::from(first.w)
                && u64::from(first.y) < u64::from(second.y) + u64::from(second.h)
                && u64::from(second.y) < u64::from(first.y) + u64::from(first.h)
            {
                return Err(Error::Invalid);
            }
        }
    }
    let mut kerns = BTreeMap::new();
    for _ in 0..kern_count {
        let first = r.u32()?;
        let second = r.u32()?;
        let offset = i32::from_le_bytes(r.bytes(4)?.try_into().unwrap());
        if kerns.insert((first, second), offset).is_some() {
            return Err(Error::Invalid);
        }
    }
    r.end()?;
    Ok(Atlas {
        width,
        rgba,
        glyphs,
        kerns,
    })
}

/// Op 196 wire fields, decoded with the shared fixed-width reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlyphRequest {
    pub font: u64,
    pub codepoint: u32,
    pub scale: u32,
}

pub fn decode_glyph(bytes: &[u8]) -> Result<GlyphRequest> {
    let mut r = Request(bytes);
    let request = GlyphRequest {
        font: r.u64()?,
        codepoint: r.u32()?,
        scale: r.u32()?,
    };
    r.end()?;
    Ok(request)
}

/// Op 197 wire fields. Codepoints are copied into an owned bounded vector so
/// no guest buffer reference survives the call.
pub fn decode_measure(bytes: &[u8]) -> Result<(u64, usize, u32, Vec<u32>)> {
    let mut r = Request(bytes);
    let font = r.u64()?;
    let count = r.u32()? as usize;
    let flags = r.u32()?;
    if count > MAX_MEASURE || count.checked_mul(4).is_none_or(|len| len > r.0.len()) {
        return Err(Error::Invalid);
    }
    let raw = r.bytes(count * 4)?;
    r.end()?;
    Ok((
        font,
        count,
        flags,
        raw.as_chunks::<4>()
            .0
            .iter()
            .map(|v| u32::from_le_bytes(*v))
            .collect(),
    ))
}

pub fn decode_release(bytes: &[u8]) -> Result<u64> {
    let mut r = Request(bytes);
    let font = r.u64()?;
    r.end()?;
    Ok(font)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(x: u8, y: u8) -> [u8; 4] {
        [x, y, x.wrapping_add(y), 255]
    }

    type GlyphRecord = (u32, u32, u32, u32, u32, u32, i32, i32);

    fn atlas(
        width: u32,
        height: u32,
        flags: u32,
        reserved: u32,
        glyphs: &[GlyphRecord],
        kerns: &[(u32, u32, i32)],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(width.to_le_bytes());
        out.extend(height.to_le_bytes());
        out.extend((glyphs.len() as u32).to_le_bytes());
        out.extend((kerns.len() as u32).to_le_bytes());
        out.extend(flags.to_le_bytes());
        out.extend(reserved.to_le_bytes());
        for y in 0..height {
            for x in 0..width {
                out.extend(pixel(x as u8, y as u8));
            }
        }
        for (codepoint, x, y, w, h, advance, bx, by) in glyphs {
            out.extend(codepoint.to_le_bytes());
            out.extend(x.to_le_bytes());
            out.extend(y.to_le_bytes());
            out.extend(w.to_le_bytes());
            out.extend(h.to_le_bytes());
            out.extend(advance.to_le_bytes());
            out.extend(bx.to_le_bytes());
            out.extend(by.to_le_bytes());
        }
        for (first, second, offset) in kerns {
            out.extend(first.to_le_bytes());
            out.extend(second.to_le_bytes());
            out.extend(offset.to_le_bytes());
        }
        out
    }

    fn create(atlases: &Atlases, bytes: &[u8]) -> u64 {
        let reply = atlases.create(bytes, 8).unwrap();
        u64::from_le_bytes(reply.try_into().unwrap())
    }

    fn glyph_request(font: u64, codepoint: u32, scale: u32) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        out.extend(font.to_le_bytes());
        out.extend(codepoint.to_le_bytes());
        out.extend(scale.to_le_bytes());
        out
    }

    #[test]
    fn exact_layout_copies_and_scales_nearest_neighbour() {
        let atlases = Atlases::default();
        let bytes = atlas(4, 2, 0, 0, &[(65, 1, 0, 2, 2, 9, -3, 4)], &[]);
        assert_eq!(bytes.len(), atlas_len(4, 2, 1, 0).unwrap());
        let font = create(&atlases, &bytes);
        let request = [
            font.to_le_bytes().as_slice(),
            &65u32.to_le_bytes(),
            &0u32.to_le_bytes(),
        ]
        .concat();
        let original = atlases.glyph(&request, 24 + 16).unwrap();
        assert_eq!(original.len(), 40);
        assert_eq!(
            &original[..24],
            [
                2u32.to_le_bytes().as_slice(),
                &2u32.to_le_bytes(),
                &9u32.to_le_bytes(),
                &(-3i32).to_le_bytes(),
                &4i32.to_le_bytes(),
                &0u32.to_le_bytes(),
            ]
            .concat()
        );
        assert_eq!(
            &original[24..],
            [
                pixel(1, 0).as_slice(),
                &pixel(2, 0),
                &pixel(1, 1),
                &pixel(2, 1),
            ]
            .concat()
        );
        let scaled_request = [
            font.to_le_bytes().as_slice(),
            &65u32.to_le_bytes(),
            &2u32.to_le_bytes(),
        ]
        .concat();
        let scaled = atlases.glyph(&scaled_request, 24 + 64).unwrap();
        assert_eq!(scaled.len(), 88);
        assert_eq!(u32::from_le_bytes(scaled[..4].try_into().unwrap()), 4);
        assert_eq!(u32::from_le_bytes(scaled[4..8].try_into().unwrap()), 4);
        for y in 0..4 {
            for x in 0..4 {
                let at = 24 + (y * 4 + x) * 4;
                assert_eq!(&scaled[at..at + 4], pixel(1 + x as u8 / 2, y as u8 / 2));
            }
        }
        // Bytes are copied: mutating the guest buffer cannot change the atlas.
        let mut changed = bytes.clone();
        changed[HEADER_LEN] = 0;
        let still = atlases.glyph(&request, 40).unwrap();
        assert_eq!(still, original);
        atlases.release(&font.to_le_bytes(), 0).unwrap();
    }

    #[test]
    fn layout_validation_rejects_bad_headers_bounds_and_duplicates() {
        let atlases = Atlases::default();
        let good = atlas(2, 2, 0, 0, &[(65, 0, 0, 1, 1, 1, 0, 0)], &[]);
        assert!(atlases.create(&good[..good.len() - 1], 8).is_err());
        let mut extra = good.clone();
        extra.push(0);
        assert!(atlases.create(&extra, 8).is_err());
        for (flags, reserved) in [(1, 0), (0, 1)] {
            assert!(atlases
                .create(&atlas(2, 2, flags, reserved, &[], &[]), 8)
                .is_err());
        }
        assert!(atlases.create(&atlas(0, 2, 0, 0, &[], &[]), 8).is_err());
        assert!(atlases.create(&atlas(1025, 1, 0, 0, &[], &[]), 8).is_err());
        assert!(atlases
            .create(&atlas(1024, 1024, 0, 0, &[], &[]), 8)
            .is_ok());
        assert!(atlases
            .create(&atlas(2, 2, 0, 0, &[(65, 1, 0, 2, 1, 1, 0, 0)], &[]), 8)
            .is_err());
        assert!(atlases
            .create(
                &atlas(
                    2,
                    2,
                    0,
                    0,
                    &[(65, 0, 0, 1, 1, 1, 0, 0), (66, 0, 0, 1, 1, 1, 0, 0)],
                    &[]
                ),
                8
            )
            .is_err());
        assert!(atlases
            .create(
                &atlas(
                    4,
                    2,
                    0,
                    0,
                    &[(65, 0, 0, 2, 2, 1, 0, 0), (66, 1, 0, 2, 2, 1, 0, 0)],
                    &[]
                ),
                8
            )
            .is_err());
        // Zero-area glyphs may share a point and must not count as overlaps.
        assert!(atlases
            .create(
                &atlas(
                    2,
                    2,
                    0,
                    0,
                    &[(65, 2, 2, 0, 0, 1, 0, 0), (66, 2, 2, 0, 0, 1, 0, 0)],
                    &[]
                ),
                8
            )
            .is_ok());
        assert!(atlases
            .create(&atlas(2, 2, 0, 0, &[], &[(65, 66, 1), (65, 66, -1)]), 8)
            .is_err());
        assert_eq!(atlas_len(1024, 1024, 513, 0), Err(Error::Invalid));
        assert_eq!(atlas_len(1024, 1024, 0, 8193), Err(Error::Invalid));
    }

    #[test]
    fn signed_kerning_measures_and_clamps() {
        let atlases = Atlases::default();
        let font = create(
            &atlases,
            &atlas(
                2,
                2,
                0,
                0,
                &[
                    (65, 0, 0, 1, 1, 100, 0, 0),
                    (66, 1, 0, 1, 1, 20, 0, 0),
                    (67, 0, 1, 1, 1, 3, 0, 0),
                ],
                &[(65, 66, -7), (66, 67, 5)],
            ),
        );
        let request = |font: u64, flags: u32, codepoints: &[u32]| {
            [
                font.to_le_bytes().as_slice(),
                &(codepoints.len() as u32).to_le_bytes(),
                &flags.to_le_bytes(),
                &codepoints
                    .iter()
                    .flat_map(|c| c.to_le_bytes())
                    .collect::<Vec<_>>(),
            ]
            .concat()
        };
        let plain = atlases
            .measure(&request(font, 0, &[65, 66, 67]), 16)
            .unwrap();
        assert_eq!(plain.len(), 16);
        assert_eq!(u32::from_le_bytes(plain[..4].try_into().unwrap()), 123);
        assert_eq!(u32::from_le_bytes(plain[4..8].try_into().unwrap()), 3);
        assert_eq!(&plain[8..], &[0; 8]);
        let kerned = atlases
            .measure(&request(font, KERN_FLAG, &[65, 66, 67]), 16)
            .unwrap();
        assert_eq!(u32::from_le_bytes(kerned[..4].try_into().unwrap()), 121);
        assert!(atlases.measure(&request(font, 2, &[65]), 16).is_err());
        assert!(atlases.measure(&request(font, 0, &[65, 999]), 16).is_err());
        assert!(atlases
            .measure(&request(font, 0, &[65]), 15)
            .is_err_and(|e| e == Error::Invalid));

        let big = create(
            &atlases,
            &atlas(1, 1, 0, 0, &[(65, 0, 0, 1, 1, u32::MAX, 0, 0)], &[]),
        );
        let reply = atlases
            .measure(&request(big, 0, &[65, 65, 65]), 16)
            .unwrap();
        assert_eq!(u32::from_le_bytes(reply[..4].try_into().unwrap()), u32::MAX);
    }

    #[test]
    fn ids_are_stable_never_reused_and_unknown_ids_are_denied() {
        let atlases = Atlases::default();
        let bytes = atlas(1, 1, 0, 0, &[(65, 0, 0, 1, 1, 1, 0, 0)], &[]);
        let first = create(&atlases, &bytes);
        let second = create(&atlases, &bytes);
        assert_ne!(first, second);
        atlases.release(&first.to_le_bytes(), 0).unwrap();
        assert_eq!(atlases.release(&first.to_le_bytes(), 0), Err(Error::Denied));
        assert_eq!(
            atlases.glyph(&glyph_request(first, 65, 0), 28),
            Err(Error::Denied)
        );
        assert_eq!(
            atlases.release(&u64::MAX.to_le_bytes(), 0),
            Err(Error::Denied)
        );
        let third = create(&atlases, &bytes);
        assert_ne!(third, first);
        assert_ne!(third, second);
        assert_eq!(
            atlases.glyph(&glyph_request(second, 999, 0), 28),
            Err(Error::Denied)
        );
        assert_eq!(
            atlases.glyph(&glyph_request(second, 65, 5), 28),
            Err(Error::Invalid)
        );
        assert_eq!(
            atlases.glyph(&glyph_request(second, 65, 0), 27),
            Err(Error::Invalid)
        );
    }
}
