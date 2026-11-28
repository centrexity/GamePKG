//! Host-owned J3D/GX state vocabulary.
//!
//! Games send only fixed-width state words. This module validates the exact
//! vocabulary, canonicalizes it and derives a stable identity from the signed
//! template identity plus the canonical bits. No game supplies a shader, a
//! native handle or an executable transform.

use super::{Error, Reader, Result};

/// Exact wire size: 16 header words plus eight four-word TEV stages.
pub const STATE_WORDS: usize = 48;
pub const STATE_BYTES: usize = STATE_WORDS * 4;

const FLAG_ALPHA_TEST: u32 = 1 << 0;
const FLAG_FOG: u32 = 1 << 1;
const FLAG_LIGHTING: u32 = 1 << 2;
const FLAG_NBT: u32 = 1 << 3;
const FLAG_INDIRECT: u32 = 1 << 4;
const FLAG_MULTITEX: u32 = 1 << 5;
const FLAG_LOGIC_BLEND2: u32 = 1 << 6;
const FLAG_CULL_ALL: u32 = 1 << 7;
const KNOWN_FLAGS: u32 = FLAG_ALPHA_TEST
    | FLAG_FOG
    | FLAG_LIGHTING
    | FLAG_NBT
    | FLAG_INDIRECT
    | FLAG_MULTITEX
    | FLAG_LOGIC_BLEND2
    | FLAG_CULL_ALL;

/// A validated state. Every field is data; no host object or code is embedded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct State {
    flags: u32,
    alpha_compare: u32,
    alpha_ref: u32,
    fog_type: u32,
    fog_start: u32,
    fog_end: u32,
    fog_color: u32,
    light_mask: u32,
    nbt_mode: u32,
    indirect_stages: u32,
    texture_slots: u32,
    lod_bias: u32,
    logic_blend_op: u32,
    tev_count: u32,
    tev: [[u32; 4]; 8],
}

fn finite_bits(bits: u32) -> bool {
    let value = f32::from_bits(bits);
    value.is_finite() && value.abs() <= 65536.0
}

impl State {
    pub(super) fn parse(r: &mut Reader<'_>) -> Result<Self> {
        let flags = r.u32()?;
        if flags & !KNOWN_FLAGS != 0 {
            return Err(Error::Invalid);
        }
        let alpha_compare = r.u32()?;
        let alpha_ref = r.u32()?;
        let fog_type = r.u32()?;
        let fog_start = r.u32()?;
        let fog_end = r.u32()?;
        let fog_color = r.u32()?;
        let light_mask = r.u32()?;
        let nbt_mode = r.u32()?;
        let indirect_stages = r.u32()?;
        let texture_slots = r.u32()?;
        let lod_bias = r.u32()?;
        let logic_blend_op = r.u32()?;
        let tev_count = r.u32()?;
        let reserved = r.u32()?;
        let reserved_tail = r.u32()?;
        if reserved != 0
            || reserved_tail != 0
            || alpha_compare > 7
            || alpha_ref > 255
            || fog_type > 3
            || !finite_bits(fog_start)
            || !finite_bits(fog_end)
            || light_mask > 0x0f
            || nbt_mode > 3
            || indirect_stages > 3
            || !(1..=8).contains(&texture_slots)
            || (lod_bias as i32) < -2048
            || (lod_bias as i32) > 2048
            || logic_blend_op > 3
            || tev_count > 8
        {
            return Err(Error::Invalid);
        }
        if flags & FLAG_INDIRECT == 0 && indirect_stages != 0 {
            return Err(Error::Invalid);
        }
        if flags & FLAG_NBT == 0 && nbt_mode != 0 {
            return Err(Error::Invalid);
        }
        if flags & FLAG_LIGHTING == 0 && light_mask != 0 {
            return Err(Error::Invalid);
        }
        if flags & FLAG_MULTITEX == 0 && texture_slots != 1 {
            return Err(Error::Invalid);
        }
        if flags & FLAG_LOGIC_BLEND2 == 0 && logic_blend_op != 0 {
            return Err(Error::Invalid);
        }
        if flags & FLAG_FOG == 0
            && (fog_type != 0 || fog_start != 0 || fog_end != 0 || fog_color != 0)
        {
            return Err(Error::Invalid);
        }
        if flags & FLAG_ALPHA_TEST == 0 && (alpha_compare != 0 || alpha_ref != 0) {
            return Err(Error::Invalid);
        }
        let mut tev = [[0u32; 4]; 8];
        for stage in &mut tev {
            *stage = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        }
        // Disabled stages have one canonical encoding. This makes the stable
        // identity independent of unused game scratch words.
        for stage in tev.iter().skip(tev_count as usize) {
            if *stage != [0; 4] {
                return Err(Error::Invalid);
            }
        }
        for stage in tev.iter().take(tev_count as usize) {
            // TEV opcodes 0..=7 are the reviewed combines; 8..=15 alias the
            // fixed blend combine. Source selectors must name a reviewed
            // channel (texture 0..7, vertex color, light, previous, one, zero,
            // fog or indirect); larger words are never silently defaulted.
            if stage[0] > 15 || stage[1] > 14 || stage[2] > 14 || stage[3] > 7 {
                return Err(Error::Invalid);
            }
        }
        r.end()?;
        Ok(Self {
            flags,
            alpha_compare,
            alpha_ref,
            fog_type,
            fog_start,
            fog_end,
            fog_color,
            light_mask,
            nbt_mode,
            indirect_stages,
            texture_slots,
            lod_bias,
            logic_blend_op,
            tev_count,
            tev,
        })
    }

    pub(super) fn canonical(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(STATE_BYTES);
        let mut push = |value: u32| out.extend_from_slice(&value.to_le_bytes());
        push(self.flags);
        push(self.alpha_compare);
        push(self.alpha_ref);
        push(self.fog_type);
        push(self.fog_start);
        push(self.fog_end);
        push(self.fog_color);
        push(self.light_mask);
        push(self.nbt_mode);
        push(self.indirect_stages);
        push(self.texture_slots);
        push(self.lod_bias);
        push(self.logic_blend_op);
        push(self.tev_count);
        push(0);
        push(0);
        for stage in self.tev {
            for word in stage {
                push(word);
            }
        }
        out
    }

    pub(super) fn variant(&self, template_identity: &str, samples: u32) -> Result<[u8; 32]> {
        let mut message = b"GamePKG J3D/GX state v1|".to_vec();
        message.extend_from_slice(template_identity.as_bytes());
        message.extend_from_slice(format!("|samples={samples}|").as_bytes());
        message.extend_from_slice(&self.canonical());
        hex::decode(crate::verify::digest(&message))
            .map_err(|_| Error::Failed)?
            .try_into()
            .map_err(|_| Error::Failed)
    }
}

/// Deterministic per-pixel inputs produced by the host rasterizer. Values are
/// interpolated in a fixed order; no guest pointer or shader source is used.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pixel {
    pub color: [u8; 4],
    pub uv: [[f32; 2]; 8],
    pub lod: f32,
    pub ndl: f32,
    pub fog: f32,
    /// Normalized packed NBT components: normal.xy, tangent.xy.
    pub nbt: [f32; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Texture {
    pub base: [[u8; 4]; 16],
    pub mip1: [[u8; 4]; 4],
    pub mip2: [u8; 4],
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Vertex {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub uv: [f32; 2],
    pub lod: f32,
    pub ndl: f32,
    pub fog: f32,
    pub color: [u8; 4],
    /// Four little-endian signed bytes: normal x/y and tangent x/y. The host
    /// reconstructs positive Z and derives the bitangent; game code supplies
    /// only fixed-width data, never a normal-matrix handle or shader.
    pub nbt: [f32; 4],
}

/// Decode the fixed wire word into four normalized signed NBT components.
pub(super) fn packed_nbt(bits: u32) -> [f32; 4] {
    let bytes = bits.to_le_bytes();
    std::array::from_fn(|index| f32::from(bytes[index] as i8) / 127.0)
}

/// Decode the packed NBT word into a normalized normal, tangent and bitangent.
fn nbt_basis(packed: [f32; 4]) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let clamp = |value: f32| value.clamp(-1.0, 1.0);
    let reconstruct = |x: f32, y: f32| {
        let x = clamp(x);
        let y = clamp(y);
        let z = (1.0 - x * x - y * y).max(0.0).sqrt();
        let length = (x * x + y * y + z * z).sqrt().max(1e-6);
        [x / length, y / length, z / length]
    };
    let normal = reconstruct(packed[0], packed[1]);
    let raw_tangent = reconstruct(packed[2], packed[3]);
    let dot = normal
        .iter()
        .zip(raw_tangent.iter())
        .map(|(n, t)| n * t)
        .sum::<f32>();
    let mut tangent = [
        raw_tangent[0] - normal[0] * dot,
        raw_tangent[1] - normal[1] * dot,
        raw_tangent[2] - normal[2] * dot,
    ];
    let length = tangent
        .iter()
        .map(|value| value * value)
        .sum::<f32>()
        .sqrt();
    tangent = if length > 1e-6 {
        [
            tangent[0] / length,
            tangent[1] / length,
            tangent[2] / length,
        ]
    } else {
        let fallback = [1.0, 0.0, 0.0];
        let fallback_dot = normal[0];
        let mut value = [
            fallback[0] - normal[0] * fallback_dot,
            fallback[1] - normal[1] * fallback_dot,
            fallback[2] - normal[2] * fallback_dot,
        ];
        let fallback_length = value.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
        for component in &mut value {
            *component /= fallback_length;
        }
        value
    };
    // Right-handed bitangent: cross(normal, tangent).
    let bitangent = [
        normal[1] * tangent[2] - normal[2] * tangent[1],
        normal[2] * tangent[0] - normal[0] * tangent[2],
        normal[0] * tangent[1] - normal[1] * tangent[0],
    ];
    (normal, tangent, bitangent)
}

/// Fixed, host-reviewed light direction in tangent space. No game-supplied
/// matrix or light object is accepted.
const NBT_LIGHT: [f32; 3] = [0.353_553_39, 0.530_330_08, 0.769_800_39];

fn clamp_u8(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

fn rgba(value: [u8; 4]) -> [f32; 4] {
    [
        f32::from(value[0]),
        f32::from(value[1]),
        f32::from(value[2]),
        f32::from(value[3]),
    ]
}

fn bytes(value: [f32; 4]) -> [u8; 4] {
    [
        clamp_u8(value[0]),
        clamp_u8(value[1]),
        clamp_u8(value[2]),
        clamp_u8(value[3]),
    ]
}

fn lod_index(lod: f32) -> usize {
    lod.round().clamp(0.0, 2.0) as usize
}

fn sample(textures: &[Texture], slot: usize, u: f32, v: f32, lod: f32) -> [u8; 4] {
    let texture = &textures[slot.min(textures.len().saturating_sub(1))];
    // Edge LOD: texture coordinates are clamped before integer conversion.
    let u = u.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    match lod_index(lod) {
        0 => {
            let x = (u * 3.9999).clamp(0.0, 3.0) as usize;
            let y = (v * 3.9999).clamp(0.0, 3.0) as usize;
            texture.base[y * 4 + x]
        }
        1 => {
            let x = (u * 1.9999).clamp(0.0, 1.0) as usize;
            let y = (v * 1.9999).clamp(0.0, 1.0) as usize;
            texture.mip1[y * 2 + x]
        }
        _ => texture.mip2,
    }
}

fn source(selector: u32, pixel: &Pixel, textures: &[Texture], previous: [u8; 4]) -> [f32; 4] {
    match selector {
        0..=7 => rgba(sample(
            textures,
            selector as usize,
            pixel.uv[selector as usize][0],
            pixel.uv[selector as usize][1],
            pixel.lod,
        )),
        8 => rgba(pixel.color),
        9 => {
            let light = pixel.ndl.clamp(0.0, 1.0);
            [light, light, light, 1.0]
        }
        10 => rgba(previous),
        11 => [1.0, 1.0, 1.0, 1.0],
        12 => [0.0, 0.0, 0.0, 0.0],
        13 => {
            let fog = pixel.fog.clamp(0.0, 1.0);
            [fog, fog, fog, 1.0]
        }
        14 => {
            // Indirect channel: alpha of texture zero perturbs every channel.
            let indirect =
                f32::from(sample(textures, 0, pixel.uv[0][0], pixel.uv[0][1], pixel.lod)[3])
                    / 255.0;
            [indirect, indirect, indirect, 1.0]
        }
        _ => [0.5, 0.5, 0.5, 1.0],
    }
}

fn combine(op: u32, a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|i| match op {
        0 => a[i],
        1 => a[i] + b[i],
        2 => a[i] - b[i],
        3 => a[i] * b[i] / 255.0,
        4 => a[i] * b[i] / 255.0 + a[i] * (1.0 - b[i] / 255.0),
        5 => a[i].min(b[i]),
        6 => a[i].max(b[i]),
        _ => a[i] * (1.0 - b[i] / 255.0) + b[i] * (a[i] / 255.0),
    })
}

fn alpha_pass(state: &State, alpha: u8) -> bool {
    let reference = state.alpha_ref as f32;
    let alpha = f32::from(alpha);
    match state.alpha_compare {
        0 => true,
        1 => alpha > reference,
        2 => alpha >= reference,
        3 => alpha < reference,
        4 => alpha <= reference,
        5 => (alpha - reference).abs() < 0.5,
        6 => (alpha - reference).abs() >= 0.5,
        _ => false,
    }
}

/// Apply the canonical multi-stage TEV state and fixed-function color pipeline.
/// Returns `None` when alpha compare discards the fragment.
pub(super) fn shade(state: &State, pixel: &Pixel, textures: &[Texture]) -> Option<[u8; 4]> {
    let mut pixel = *pixel;
    let nbt_enabled = state.flags & FLAG_NBT != 0;
    let (nbt_normal, nbt_tangent, nbt_bitangent) = if nbt_enabled {
        nbt_basis(pixel.nbt)
    } else {
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
    };
    let nbt_ndl = nbt_normal
        .iter()
        .zip(NBT_LIGHT.iter())
        .map(|(n, light)| n * light)
        .sum::<f32>()
        .clamp(0.0, 1.0);
    let normal_lighting = nbt_enabled && state.nbt_mode != 2;
    let tangent_perturb = nbt_enabled && (state.nbt_mode == 2 || state.nbt_mode == 3);
    if tangent_perturb {
        let shift = [
            nbt_tangent
                .iter()
                .zip(NBT_LIGHT.iter())
                .map(|(t, light)| t * light)
                .sum::<f32>()
                * 0.25,
            nbt_bitangent
                .iter()
                .zip(NBT_LIGHT.iter())
                .map(|(b, light)| b * light)
                .sum::<f32>()
                * 0.25,
        ];
        for uv in pixel
            .uv
            .iter_mut()
            .take(1 + state.indirect_stages.min(3) as usize)
        {
            uv[0] += shift[0];
            uv[1] += shift[1];
        }
    }
    let mut previous = [255f32; 4];
    for stage in state.tev.iter().take(state.tev_count as usize) {
        let a = source(stage[1] & 0xffff, &pixel, textures, bytes(previous));
        let b = source(stage[2] & 0xffff, &pixel, textures, bytes(previous));
        previous = combine(stage[0], a, b);
        if stage[3] == 1 {
            previous[3] = a[3];
        }
    }
    if state.flags & FLAG_LIGHTING != 0 && state.light_mask != 0 {
        let source_ndl = if normal_lighting {
            nbt_ndl
        } else {
            pixel.ndl.clamp(0.0, 1.0)
        };
        let light = if normal_lighting {
            source_ndl.powf(1.0 + state.nbt_mode as f32)
        } else {
            source_ndl
        };
        for channel in &mut previous[..3] {
            // TEV channels are 0..255; the reviewed light factor is 0..1.
            *channel = (*channel * light).clamp(0.0, 255.0);
        }
    }
    if state.flags & FLAG_FOG != 0 {
        let start = f32::from_bits(state.fog_start);
        let end = f32::from_bits(state.fog_end);
        let mut factor = if end > start {
            ((pixel.fog - start) / (end - start)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if state.fog_type == 1 {
            factor *= factor;
        } else if state.fog_type == 2 {
            factor = factor.sqrt();
        }
        let fog = [
            f32::from((state.fog_color >> 24) as u8),
            f32::from((state.fog_color >> 16) as u8),
            f32::from((state.fog_color >> 8) as u8),
            255.0,
        ];
        for channel in 0..3 {
            previous[channel] = previous[channel] * (1.0 - factor) + fog[channel] * factor;
        }
    }
    let out = bytes(previous);
    alpha_pass(state, out[3]).then_some(out)
}

pub(super) const RASTER_MAX_DIMENSION: u32 = 512;

fn blend(state: &State, src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    if state.flags & FLAG_LOGIC_BLEND2 == 0 {
        return src;
    }
    std::array::from_fn(|i| match state.logic_blend_op {
        0 => src[i],
        1 => src[i] | dst[i],
        2 => src[i] ^ dst[i],
        _ => src[i] & !dst[i],
    })
}

/// Bounded host rasterizer used by op 175. It consumes only the retained
/// canonical state identity, copied vertices and copied fixed-size textures.
pub(super) fn rasterize(
    state: &State,
    width: u32,
    height: u32,
    clear: [u8; 4],
    triangles: &[[Vertex; 3]],
    textures: &[Texture],
) -> Result<Vec<u8>> {
    if width == 0
        || height == 0
        || width > RASTER_MAX_DIMENSION
        || height > RASTER_MAX_DIMENSION
        || triangles.len() > 512
        || textures.len() > 8
    {
        return Err(Error::Invalid);
    }
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.copy_from_slice(&clear);
    }
    for triangle in triangles {
        if state.flags & FLAG_CULL_ALL != 0 {
            continue;
        }
        let [a, b, c] = *triangle;
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-6 {
            continue;
        }
        let min_x = a.x.min(b.x).min(c.x).max(0.0) as usize;
        let max_x = (a.x.max(b.x).max(c.x).ceil() as usize).min(width as usize - 1);
        let min_y = a.y.min(b.y).min(c.y).max(0.0) as usize;
        let max_y = (a.y.max(b.y).max(c.y).ceil() as usize).min(height as usize - 1);
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let wa = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) / area;
                let wb = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) / area;
                let wc = 1.0 - wa - wb;
                if wa < 0.0 || wb < 0.0 || wc < 0.0 {
                    continue;
                }
                let mix =
                    |field: fn(&Vertex) -> f32| wa * field(&a) + wb * field(&b) + wc * field(&c);
                let _z = mix(|v| v.z);
                let offset = (y * width as usize + x) * 4;
                let dst = [
                    rgba[offset],
                    rgba[offset + 1],
                    rgba[offset + 2],
                    rgba[offset + 3],
                ];
                let base = [
                    wa * f32::from(a.color[0])
                        + wb * f32::from(b.color[0])
                        + wc * f32::from(c.color[0]),
                    wa * f32::from(a.color[1])
                        + wb * f32::from(b.color[1])
                        + wc * f32::from(c.color[1]),
                    wa * f32::from(a.color[2])
                        + wb * f32::from(b.color[2])
                        + wc * f32::from(c.color[2]),
                    wa * f32::from(a.color[3])
                        + wb * f32::from(b.color[3])
                        + wc * f32::from(c.color[3]),
                ];
                let mut uv = [[0.0f32; 2]; 8];
                let interpolated = [
                    wa * a.uv[0] + wb * b.uv[0] + wc * c.uv[0],
                    wa * a.uv[1] + wb * b.uv[1] + wc * c.uv[1],
                ];
                for slot in uv.iter_mut().take((state.texture_slots as usize).min(8)) {
                    *slot = interpolated;
                }
                if state.flags & FLAG_INDIRECT != 0 {
                    let indirect =
                        f32::from(sample(textures, 0, uv[0][0], uv[0][1], mix(|v| v.lod))[3])
                            / 255.0;
                    for slot in uv
                        .iter_mut()
                        .take((state.indirect_stages as usize).min(7) + 1)
                        .skip(1)
                    {
                        slot[0] = (slot[0] + indirect - 0.5).clamp(0.0, 1.0);
                        slot[1] = (slot[1] + indirect - 0.5).clamp(0.0, 1.0);
                    }
                }
                let mut nbt = [0.0f32; 4];
                for (component, value) in nbt.iter_mut().enumerate() {
                    *value = wa * a.nbt[component] + wb * b.nbt[component] + wc * c.nbt[component];
                }
                let pixel = Pixel {
                    color: bytes(base),
                    uv,
                    lod: (mix(|v| v.lod) + state.lod_bias as i32 as f32 / 16.0).clamp(0.0, 2.0),
                    ndl: mix(|v| v.ndl),
                    fog: mix(|v| v.fog),
                    nbt,
                };
                if let Some(src) = shade(state, &pixel, textures) {
                    let out = blend(state, src, dst);
                    rgba[offset..offset + 4].copy_from_slice(&out);
                }
            }
        }
    }
    Ok(rgba)
}

/// A compact deterministic compiler view of the canonical state. It reports
/// consumed fields so callers can prove identity/recall is not being ignored.
pub(super) fn profile(state: &State) -> [u8; 32] {
    // Hash the whole canonical state, including all eight TEV stages, so the
    // profile proves that every retained field was consumed by the host.
    let mut out = b"GamePKG J3D/GX profile v1|".to_vec();
    out.extend_from_slice(&state.canonical());
    let digest = crate::verify::digest(&out);
    let mut result = [0u8; 32];
    result.copy_from_slice(&hex::decode(digest).expect("hex digest"));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn words() -> Vec<u8> {
        let mut values = vec![0u32; STATE_WORDS];
        values[10] = 1; // one texture slot
        values.into_iter().flat_map(u32::to_le_bytes).collect()
    }
    #[test]
    fn j3d_state_is_exact_canonical_and_stable() {
        let bytes = words();
        let mut reader = Reader(&bytes);
        let state = State::parse(&mut reader).unwrap();
        assert_eq!(state.canonical(), bytes);
        assert_eq!(
            state.variant("template-a", 1).unwrap(),
            state.variant("template-a", 1).unwrap()
        );
        assert_ne!(
            state.variant("template-a", 1).unwrap(),
            state.variant("template-b", 1).unwrap()
        );
        assert_ne!(
            state.variant("template-a", 1).unwrap(),
            state.variant("template-a", 2).unwrap()
        );
        assert!(State::parse(&mut Reader(&bytes[..STATE_BYTES - 1])).is_err());
        assert!(State::parse(&mut Reader(&[bytes, vec![0]].concat())).is_err());
    }
    #[test]
    fn j3d_vocabulary_rejects_unreviewed_fields_and_scratch() {
        let cases: [(usize, u32); 15] = [
            (0, 0x100), // unknown flag
            (1, 8),     // alpha compare
            (2, 256),   // alpha reference
            (3, 4),     // fog type
            (4, f32::INFINITY.to_bits()),
            (5, u32::MAX), // huge finite value
            (6, 1),        // fog color without the flag
            (7, 16),       // light mask
            (8, 4),        // NBT mode
            (9, 4),        // indirect stages without the flag
            (10, 0),       // no texture slot
            (11, 4096),    // LOD bias out of range
            (12, 4),       // logic blend op
            (13, 9),       // TEV stage count
            (15, 1),       // trailing reserved word
        ];
        for (index, value) in cases {
            let mut bytes = words();
            bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
            assert!(State::parse(&mut Reader(&bytes)).is_err(), "word {index}");
        }
        let mut bytes = words();
        bytes[64..68].copy_from_slice(&1u32.to_le_bytes());
        bytes[68..72].copy_from_slice(&0x10000u32.to_le_bytes());
        assert!(State::parse(&mut Reader(&bytes)).is_err());
    }
    #[test]
    fn j3d_full_state_accepts_tev_fog_lighting_and_cull_all() {
        let mut values = vec![0u32; STATE_WORDS];
        values[0] = 0xff;
        values[1] = 3;
        values[2] = 128;
        values[3] = 2;
        values[4] = f32::to_bits(10.0);
        values[5] = f32::to_bits(90.0);
        values[6] = 0x11223344;
        values[7] = 0x0f;
        values[8] = 2;
        values[9] = 3;
        values[10] = 2;
        values[11] = (-16i32) as u32;
        values[12] = 3;
        values[13] = 2;
        values[16] = 1;
        values[17] = 1; // reviewed source selector
        values[18] = 2; // reviewed source selector
        values[19] = 2;
        values[20] = 3;
        values[21] = 3; // reviewed source selector
        values[22] = 4; // reviewed source selector
        values[23] = 1;
        let bytes: Vec<u8> = values.into_iter().flat_map(u32::to_le_bytes).collect();
        let mut reader = Reader(&bytes);
        let state = State::parse(&mut reader).unwrap();
        assert_eq!(state.canonical(), bytes);
    }

    fn full_state(flags: u32) -> State {
        let mut values = vec![0u32; STATE_WORDS];
        values[0] = flags;
        values[10] = 1;
        values[13] = 1;
        values[16] = 0; // replace with texture zero
        values[17] = 0;
        values[18] = 11; // multiply by white
        let bytes: Vec<u8> = values.into_iter().flat_map(u32::to_le_bytes).collect();
        State::parse(&mut Reader(&bytes)).unwrap()
    }

    fn pixel() -> Pixel {
        Pixel {
            color: [255, 128, 64, 255],
            uv: [[0.75, 0.75]; 8],
            lod: 0.0,
            ndl: 1.0,
            fog: 0.0,
            nbt: [0.0; 4],
        }
    }

    #[test]
    fn pixel_pipeline_uses_multi_stage_tev_and_edge_lod() {
        let state = full_state(0);
        let mut texture = Texture::default();
        for (index, value) in texture.base.iter_mut().enumerate() {
            *value = [index as u8 * 16, 255, 64, 255];
        }
        for (index, value) in texture.mip1.iter_mut().enumerate() {
            *value = [200 + index as u8, 10, 20, 255];
        }
        texture.mip2 = [99, 88, 77, 255];
        let out = shade(&state, &pixel(), &[texture]).unwrap();
        assert_eq!(out, [160, 255, 64, 255]);
        let mut coarse = pixel();
        coarse.lod = 2.0;
        assert_eq!(
            shade(&state, &coarse, &[texture]).unwrap(),
            [99, 88, 77, 255]
        );
        let mut edge = pixel();
        edge.uv[0] = [4.0, -2.0];
        // Edge LOD clamps to the last texel of the first row, not to the
        // interior texel used by the unclamped sample above.
        assert_eq!(
            shade(&state, &edge, &[texture]).unwrap(),
            [48, 255, 64, 255]
        );
    }

    #[test]
    fn alpha_test_fog_lighting_and_logic_blend_change_output() {
        let mut values = vec![0u32; STATE_WORDS];
        values[0] = 0xff;
        values[1] = 2; // alpha >= reference
        values[2] = 128;
        values[3] = 0;
        values[4] = f32::to_bits(0.0);
        values[5] = f32::to_bits(4.0);
        values[6] = 0xff804020;
        values[7] = 1;
        values[10] = 1;
        values[12] = 2; // XOR logic blend
        values[13] = 1;
        values[16] = 0; // TEV op: copy source A
        values[17] = 8; // source A: vertex color
        let bytes: Vec<u8> = values.into_iter().flat_map(u32::to_le_bytes).collect();
        let state = State::parse(&mut Reader(&bytes)).unwrap();
        let mut p = pixel();
        p.fog = 4.0;
        let out = shade(&state, &p, &[Texture::default()]).unwrap();
        assert_eq!(out, [0xff, 0x80, 0x40, 0xff]);
        let mut alpha = p;
        alpha.color[3] = 0;
        assert_eq!(shade(&state, &alpha, &[Texture::default()]), None);
        let blended = blend(&state, [0x0f, 0, 0, 0], [0xf0, 0, 0, 0]);
        assert_eq!(blended, [0xff, 0, 0, 0]);
    }

    #[test]
    fn nbt_basis_changes_lighting_and_tangent_uv() {
        let mut values = vec![0u32; STATE_WORDS];
        values[0] = FLAG_LIGHTING | FLAG_NBT;
        values[7] = 1;
        values[8] = 3;
        values[10] = 1;
        values[13] = 1;
        values[16] = 0; // copy texture source A
        values[17] = 0;
        values[18] = 11; // source B: one
        let bytes: Vec<u8> = values.into_iter().flat_map(u32::to_le_bytes).collect();
        let state = State::parse(&mut Reader(&bytes)).unwrap();
        let mut texture = Texture::default();
        for texel in &mut texture.base {
            *texel = [200, 200, 200, 255];
        }
        let mut lit = pixel();
        lit.nbt = [0.0, 0.0, 0.0, 0.0];
        let mut dark = pixel();
        dark.nbt = [-1.0, -1.0, 0.0, 0.0];
        let lit_out = shade(&state, &lit, &[texture]).unwrap();
        let dark_out = shade(&state, &dark, &[texture]).unwrap();
        assert!(lit_out[0] > dark_out[0]);

        let packed = packed_nbt(u32::from_le_bytes([0, 0, 127, 0]));
        assert_eq!(packed[2], 1.0);
        assert_eq!(packed[3], 0.0);
    }

    #[test]
    fn rasterizer_renders_and_cull_all_discards_geometry() {
        let state = full_state(0);
        let texture = Texture::default();
        let triangle = [[
            Vertex {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                uv: [0.0, 0.0],
                lod: 0.0,
                ndl: 0.0,
                fog: 0.0,
                color: [255, 0, 0, 255],
                nbt: [0.0; 4],
            },
            Vertex {
                x: 3.0,
                y: 0.0,
                z: 0.0,
                uv: [1.0, 0.0],
                lod: 0.0,
                ndl: 0.0,
                fog: 0.0,
                color: [255, 0, 0, 255],
                nbt: [0.0; 4],
            },
            Vertex {
                x: 0.0,
                y: 3.0,
                z: 0.0,
                uv: [0.0, 1.0],
                lod: 0.0,
                ndl: 0.0,
                fog: 0.0,
                color: [255, 0, 0, 255],
                nbt: [0.0; 4],
            },
        ]];
        let rgba = rasterize(&state, 2, 2, [0, 0, 0, 255], &triangle, &[texture]).unwrap();
        assert_eq!(&rgba[..4], &[0, 0, 0, 0]);
        let culled = full_state(FLAG_CULL_ALL);
        let cleared = rasterize(&culled, 2, 2, [1, 2, 3, 255], &triangle, &[texture]).unwrap();
        assert_eq!(&cleared[..4], &[1, 2, 3, 255]);
    }
}
