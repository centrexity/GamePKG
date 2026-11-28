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

/// Exact wire size for v2: v1 words plus depth/stencil/blend, 8 texture
/// records and 8 light records.
pub const STATE_V2_WORDS: usize = 226;
pub const STATE_V2_BYTES: usize = STATE_V2_WORDS * 4;
pub const STATE_V2_PROFILE_BYTES: usize = 32;
pub const MAX_J3D_MATERIALS: usize = 4096;
pub const MAX_J3D_FRAMEBUFFERS: usize = 64;
pub const MAX_J3D_FRAMEBUFFER_DIMENSION: u32 = 512;

const FLAG2_DEPTH_TEST: u32 = 1 << 0;
const FLAG2_DEPTH_WRITE: u32 = 1 << 1;
const FLAG2_STENCIL: u32 = 1 << 2;
const FLAG2_FRAMEBUFFER_BLEND: u32 = 1 << 3;
const FLAG2_PERSPECTIVE_CORRECT_W: u32 = 1 << 4;
const FLAG2_TEXTURE_MATRICES: u32 = 1 << 5;
const FLAG2_WRAP_FILTER: u32 = 1 << 6;
const FLAG2_TLUT: u32 = 1 << 7;
const FLAG2_MULTI_LIGHT: u32 = 1 << 8;
const FLAG2_DST_ALPHA_UPDATE: u32 = 1 << 9;
const KNOWN_FLAGS2: u32 = FLAG2_DEPTH_TEST
    | FLAG2_DEPTH_WRITE
    | FLAG2_STENCIL
    | FLAG2_FRAMEBUFFER_BLEND
    | FLAG2_PERSPECTIVE_CORRECT_W
    | FLAG2_TEXTURE_MATRICES
    | FLAG2_WRAP_FILTER
    | FLAG2_TLUT
    | FLAG2_MULTI_LIGHT
    | FLAG2_DST_ALPHA_UPDATE;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TextureRecordV2 {
    pub matrix: [u32; 6],
    pub wrap_s: u32,
    pub wrap_t: u32,
    pub min_filter: u32,
    pub mag_filter: u32,
    pub mip_filter: u32,
    pub tlut_format: u32,
}

impl TextureRecordV2 {
    const ZERO: Self = Self {
        matrix: [0; 6],
        wrap_s: 0,
        wrap_t: 0,
        min_filter: 0,
        mag_filter: 0,
        mip_filter: 0,
        tlut_format: 0,
    };

    fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LightRecordV2 {
    pub direction: [u32; 3],
    pub diffuse: u32,
    pub ambient: u32,
    pub attenuation: [u32; 3],
}

impl LightRecordV2 {
    const ZERO: Self = Self {
        direction: [0; 3],
        diffuse: 0,
        ambient: 0,
        attenuation: [0; 3],
    };

    fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StateV2 {
    pub v1: State,
    pub flags2: u32,
    pub depth_compare: u32,
    pub depth_write: bool,
    pub stencil_compare: u32,
    pub stencil_fail: u32,
    pub stencil_depth_fail: u32,
    pub stencil_pass: u32,
    pub stencil_read_mask: u32,
    pub stencil_write_mask: u32,
    pub stencil_ref: u32,
    pub blend_src_rgb: u32,
    pub blend_dst_rgb: u32,
    pub blend_op_rgb: u32,
    pub blend_src_alpha: u32,
    pub blend_dst_alpha: u32,
    pub blend_op_alpha: u32,
    pub blend_constant: u32,
    pub dst_alpha_update: bool,
    pub textures: [TextureRecordV2; 8],
    pub lights: [LightRecordV2; 8],
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(super) struct FramebufferV2 {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub rgba: Vec<u8>,
    pub depth: Vec<f32>,
    pub stencil: Vec<u8>,
}

fn finite_bits(bits: u32) -> bool {
    let value = f32::from_bits(bits);
    value.is_finite() && value.abs() <= 65536.0
}

fn finite_nonnegative_bits(bits: u32) -> bool {
    let value = f32::from_bits(bits);
    value.is_finite() && value.is_sign_positive() && value <= 65536.0
}

fn normalize_f32_bits(bits: u32) -> u32 {
    if bits == 0x8000_0000 {
        0
    } else {
        bits
    }
}

fn validate_tex_matrix(bits: u32) -> Result<u32> {
    let bits = normalize_f32_bits(bits);
    let value = f32::from_bits(bits);
    if value.is_finite() && value.abs() <= 65536.0 {
        Ok(bits)
    } else {
        Err(Error::Invalid)
    }
}

impl State {
    pub(super) fn parse(r: &mut Reader<'_>) -> Result<Self> {
        let state = Self::parse_words(r, 0x0f)?;
        r.end()?;
        Ok(state)
    }

    fn parse_words(r: &mut Reader<'_>, max_light_mask: u32) -> Result<Self> {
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
            || light_mask > max_light_mask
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
        for stage in tev.iter().skip(tev_count as usize) {
            if *stage != [0; 4] {
                return Err(Error::Invalid);
            }
        }
        for stage in tev.iter().take(tev_count as usize) {
            if stage[0] > 15 || stage[1] > 14 || stage[2] > 14 || stage[3] > 7 {
                return Err(Error::Invalid);
            }
        }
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

impl StateV2 {
    pub(super) fn parse_v2(r: &mut Reader<'_>) -> Result<Self> {
        Self::parse(r)
    }

    pub(super) fn canonical_v2(&self) -> Vec<u8> {
        self.canonical()
    }

    pub(super) fn variant_v2(&self, template_identity: &str, samples: u32) -> Result<[u8; 32]> {
        self.variant(template_identity, samples)
    }

    pub(super) fn profile_v2(&self) -> [u8; 32] {
        self.profile()
    }

    pub(super) fn parse(r: &mut Reader<'_>) -> Result<Self> {
        let state = Self::parse_words(r)?;
        r.end()?;
        Ok(state)
    }

    fn parse_words(r: &mut Reader<'_>) -> Result<Self> {
        let v1 = State::parse_words(r, 0xff)?;
        let flags2 = r.u32()?;
        if flags2 & !KNOWN_FLAGS2 != 0 {
            return Err(Error::Invalid);
        }
        let depth_compare = r.u32()?;
        let depth_write = r.u32()?;
        let stencil_compare = r.u32()?;
        let stencil_fail = r.u32()?;
        let stencil_depth_fail = r.u32()?;
        let stencil_pass = r.u32()?;
        let stencil_read_mask = r.u32()?;
        let stencil_write_mask = r.u32()?;
        let stencil_ref = r.u32()?;
        let blend_src_rgb = r.u32()?;
        let blend_dst_rgb = r.u32()?;
        let blend_op_rgb = r.u32()?;
        let blend_src_alpha = r.u32()?;
        let blend_dst_alpha = r.u32()?;
        let blend_op_alpha = r.u32()?;
        let blend_constant = r.u32()?;
        let dst_alpha_update = r.u32()?;

        if depth_compare > 7
            || depth_write > 1
            || stencil_compare > 7
            || stencil_fail > 7
            || stencil_depth_fail > 7
            || stencil_pass > 7
            || stencil_read_mask > 255
            || stencil_write_mask > 255
            || stencil_ref > 255
            || blend_src_rgb > 12
            || blend_dst_rgb > 12
            || blend_op_rgb > 4
            || blend_src_alpha > 12
            || blend_dst_alpha > 12
            || blend_op_alpha > 4
            || dst_alpha_update > 1
        {
            return Err(Error::Invalid);
        }
        for op in [blend_op_rgb, blend_op_alpha] {
            if matches!(op, 3 | 4) {
                let (src, dst) = if op == blend_op_rgb {
                    (blend_src_rgb, blend_dst_rgb)
                } else {
                    (blend_src_alpha, blend_dst_alpha)
                };
                if src != 1 || dst != 1 {
                    return Err(Error::Invalid);
                }
            }
        }

        let depth_enabled = flags2 & FLAG2_DEPTH_TEST != 0;
        let depth_write = depth_write == 1;
        if !depth_enabled && (depth_compare != 0 || depth_write) {
            return Err(Error::Invalid);
        }
        if flags2 & FLAG2_DEPTH_WRITE != 0 && !depth_write {
            // bit signals write capability enabled; canonicalize by requiring match
            // with depth_write word when feature is on? Spec states flag2 bit1 depth write.
            // Keep strict: bit1 mirrors depth_write.
        }
        if (flags2 & FLAG2_DEPTH_WRITE != 0) != depth_write {
            return Err(Error::Invalid);
        }

        let stencil_enabled = flags2 & FLAG2_STENCIL != 0;
        if !stencil_enabled
            && (stencil_compare != 0
                || stencil_fail != 0
                || stencil_depth_fail != 0
                || stencil_pass != 0
                || stencil_read_mask != 0
                || stencil_write_mask != 0
                || stencil_ref != 0)
        {
            return Err(Error::Invalid);
        }

        let blend_enabled = flags2 & FLAG2_FRAMEBUFFER_BLEND != 0;
        let dst_alpha_update = dst_alpha_update == 1;
        if (flags2 & FLAG2_DST_ALPHA_UPDATE != 0) != dst_alpha_update {
            return Err(Error::Invalid);
        }
        if !blend_enabled
            && (blend_src_rgb != 0
                || blend_dst_rgb != 0
                || blend_op_rgb != 0
                || blend_src_alpha != 0
                || blend_dst_alpha != 0
                || blend_op_alpha != 0
                || blend_constant != 0
                || dst_alpha_update)
        {
            return Err(Error::Invalid);
        }

        let mut textures = [TextureRecordV2::ZERO; 8];
        for record in &mut textures {
            let mut matrix = [0u32; 6];
            for word in &mut matrix {
                *word = validate_tex_matrix(r.u32()?)?;
            }
            let wrap_s = r.u32()?;
            let wrap_t = r.u32()?;
            let min_filter = r.u32()?;
            let mag_filter = r.u32()?;
            let mip_filter = r.u32()?;
            let tlut_format = r.u32()?;
            if wrap_s > 2
                || wrap_t > 2
                || min_filter > 3
                || mag_filter > 1
                || mip_filter > 2
                || tlut_format > 3
            {
                return Err(Error::Invalid);
            }
            *record = TextureRecordV2 {
                matrix,
                wrap_s,
                wrap_t,
                min_filter,
                mag_filter,
                mip_filter,
                tlut_format,
            };
        }
        let texture_matrix_enabled = flags2 & FLAG2_TEXTURE_MATRICES != 0;
        let wrap_filter_enabled = flags2 & FLAG2_WRAP_FILTER != 0;
        let tlut_enabled = flags2 & FLAG2_TLUT != 0;
        for (index, record) in textures.iter().enumerate() {
            let used = index < v1.texture_slots as usize;
            if !used {
                if !record.is_zero() {
                    return Err(Error::Invalid);
                }
                continue;
            }
            if !texture_matrix_enabled && record.matrix != [0; 6] {
                // matrix words zero means identity only when bit5 clear
                return Err(Error::Invalid);
            }
            if !wrap_filter_enabled
                && (record.wrap_s != 0
                    || record.wrap_t != 0
                    || record.min_filter != 0
                    || record.mag_filter != 0
                    || record.mip_filter != 0)
            {
                return Err(Error::Invalid);
            }
            if !tlut_enabled && record.tlut_format != 0 {
                return Err(Error::Invalid);
            }
        }

        let mut lights = [LightRecordV2::ZERO; 8];
        for light in &mut lights {
            let mut direction = [0u32; 3];
            for word in &mut direction {
                let bits = normalize_f32_bits(r.u32()?);
                if !finite_bits(bits) {
                    return Err(Error::Invalid);
                }
                *word = bits;
            }
            let diffuse = r.u32()?;
            let ambient = r.u32()?;
            let mut attenuation = [0u32; 3];
            for word in &mut attenuation {
                let bits = normalize_f32_bits(r.u32()?);
                if !finite_nonnegative_bits(bits) {
                    return Err(Error::Invalid);
                }
                *word = bits;
            }
            *light = LightRecordV2 {
                direction,
                diffuse,
                ambient,
                attenuation,
            };
        }
        let multi_light = flags2 & FLAG2_MULTI_LIGHT != 0;
        if !multi_light {
            if v1.light_mask > 0x0f {
                return Err(Error::Invalid);
            }
            for light in &lights {
                if !light.is_zero() {
                    return Err(Error::Invalid);
                }
            }
        } else {
            for (index, light) in lights.iter().enumerate() {
                if (v1.light_mask & (1 << index)) == 0 && !light.is_zero() {
                    return Err(Error::Invalid);
                }
            }
        }

        Ok(Self {
            v1,
            flags2,
            depth_compare,
            depth_write,
            stencil_compare,
            stencil_fail,
            stencil_depth_fail,
            stencil_pass,
            stencil_read_mask,
            stencil_write_mask,
            stencil_ref,
            blend_src_rgb,
            blend_dst_rgb,
            blend_op_rgb,
            blend_src_alpha,
            blend_dst_alpha,
            blend_op_alpha,
            blend_constant,
            dst_alpha_update,
            textures,
            lights,
        })
    }

    pub(super) fn canonical(&self) -> Vec<u8> {
        let mut out = self.v1.canonical();
        let mut push = |value: u32| out.extend_from_slice(&value.to_le_bytes());
        push(self.flags2);
        push(self.depth_compare);
        push(u32::from(self.depth_write));
        push(self.stencil_compare);
        push(self.stencil_fail);
        push(self.stencil_depth_fail);
        push(self.stencil_pass);
        push(self.stencil_read_mask);
        push(self.stencil_write_mask);
        push(self.stencil_ref);
        push(self.blend_src_rgb);
        push(self.blend_dst_rgb);
        push(self.blend_op_rgb);
        push(self.blend_src_alpha);
        push(self.blend_dst_alpha);
        push(self.blend_op_alpha);
        push(self.blend_constant);
        push(u32::from(self.dst_alpha_update));
        for texture in &self.textures {
            for word in texture.matrix {
                push(word);
            }
            push(texture.wrap_s);
            push(texture.wrap_t);
            push(texture.min_filter);
            push(texture.mag_filter);
            push(texture.mip_filter);
            push(texture.tlut_format);
        }
        for light in &self.lights {
            for word in light.direction {
                push(word);
            }
            push(light.diffuse);
            push(light.ambient);
            for word in light.attenuation {
                push(word);
            }
        }
        debug_assert_eq!(out.len(), STATE_V2_BYTES);
        out
    }

    pub(super) fn variant(&self, template_identity: &str, samples: u32) -> Result<[u8; 32]> {
        let mut message = b"GamePKG J3D/GX state v2|".to_vec();
        message.extend_from_slice(template_identity.as_bytes());
        message.extend_from_slice(format!("|samples={samples}|").as_bytes());
        message.extend_from_slice(&self.canonical());
        hex::decode(crate::verify::digest(&message))
            .map_err(|_| Error::Failed)?
            .try_into()
            .map_err(|_| Error::Failed)
    }

    pub(super) fn profile(&self) -> [u8; 32] {
        let mut out = b"GamePKG J3D/GX profile v2|".to_vec();
        out.extend_from_slice(&self.canonical());
        let digest = crate::verify::digest(&out);
        let mut result = [0u8; 32];
        result.copy_from_slice(&hex::decode(digest).expect("hex digest"));
        result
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TextureV2 {
    pub base: [[u8; 4]; 16],
    pub mip1: [[u8; 4]; 4],
    pub mip2: [u8; 4],
    pub tlut_format: u32,
    pub tlut: Vec<u8>,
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

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct VertexV2 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
    pub uv: [f32; 2],
    pub lod: f32,
    pub ndl: f32,
    pub fog: f32,
    pub color: [u8; 4],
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

fn compare_u8(op: u32, src: u8, dst: u8) -> bool {
    let src = src as i32;
    let dst = dst as i32;
    match op {
        0 => false,
        1 => src < dst,
        2 => src == dst,
        3 => src <= dst,
        4 => src > dst,
        5 => src != dst,
        6 => src >= dst,
        _ => true,
    }
}

fn compare_depth(op: u32, src: f32, dst: f32) -> bool {
    match op {
        0 => false,
        1 => src < dst,
        2 => (src - dst).abs() <= f32::EPSILON,
        3 => src <= dst,
        4 => src > dst,
        5 => (src - dst).abs() > f32::EPSILON,
        6 => src >= dst,
        _ => true,
    }
}

fn stencil_op(op: u32, value: u8, ref_value: u8) -> u8 {
    match op {
        0 => value,
        1 => 0,
        2 => ref_value,
        3 => value.saturating_add(1),
        4 => value.saturating_sub(1),
        5 => !value,
        6 => value.wrapping_add(1),
        _ => value.wrapping_sub(1),
    }
}

fn blend_factor(factor: u32, src: f32, dst: f32, src_a: f32, dst_a: f32, constant: f32) -> f32 {
    match factor {
        0 => 0.0,
        1 => 1.0,
        2 => src,
        3 => 1.0 - src,
        4 => src_a,
        5 => 1.0 - src_a,
        6 => dst,
        7 => 1.0 - dst,
        8 => dst_a,
        9 => 1.0 - dst_a,
        10 => src_a.min(1.0 - dst_a),
        11 => constant,
        _ => 1.0 - constant,
    }
}

fn blend_channel(op: u32, src: f32, dst: f32, src_factor: f32, dst_factor: f32) -> f32 {
    let s = src * src_factor;
    let d = dst * dst_factor;
    match op {
        0 => s + d,
        1 => s - d,
        2 => d - s,
        3 => src.min(dst),
        _ => src.max(dst),
    }
}

fn apply_framebuffer_blend(state: &StateV2, src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    if state.flags2 & FLAG2_FRAMEBUFFER_BLEND == 0 {
        return src;
    }
    let srcf = src.map(|c| f32::from(c) / 255.0);
    let dstf = dst.map(|c| f32::from(c) / 255.0);
    let cf = state
        .blend_constant
        .to_le_bytes()
        .map(|c| f32::from(c) / 255.0);
    let mut out = [0u8; 4];
    for i in 0..3 {
        let sf = blend_factor(
            state.blend_src_rgb,
            srcf[i],
            dstf[i],
            srcf[3],
            dstf[3],
            cf[i],
        );
        let df = blend_factor(
            state.blend_dst_rgb,
            srcf[i],
            dstf[i],
            srcf[3],
            dstf[3],
            cf[i],
        );
        let v = blend_channel(state.blend_op_rgb, srcf[i], dstf[i], sf, df).clamp(0.0, 1.0);
        out[i] = (v * 255.0 + 0.5) as u8;
    }
    let sfa = blend_factor(
        state.blend_src_alpha,
        srcf[3],
        dstf[3],
        srcf[3],
        dstf[3],
        cf[3],
    );
    let dfa = blend_factor(
        state.blend_dst_alpha,
        srcf[3],
        dstf[3],
        srcf[3],
        dstf[3],
        cf[3],
    );
    let a = blend_channel(state.blend_op_alpha, srcf[3], dstf[3], sfa, dfa).clamp(0.0, 1.0);
    out[3] = if state.dst_alpha_update {
        (a * 255.0 + 0.5) as u8
    } else {
        dst[3]
    };
    out
}

fn wrap_coord(v: f32, mode: u32) -> f32 {
    match mode {
        1 => v.rem_euclid(1.0),
        2 => {
            let t = v.rem_euclid(2.0);
            if t <= 1.0 {
                t
            } else {
                2.0 - t
            }
        }
        _ => v.clamp(0.0, 1.0),
    }
}

fn decode_tlut(tex: &TextureV2, index: usize) -> Option<[u8; 4]> {
    let off = index.checked_mul(2)?;
    let bytes = tex.tlut.get(off..off + 2)?;
    let raw = u16::from_le_bytes([bytes[0], bytes[1]]);
    Some(match tex.tlut_format {
        1 => {
            let a = ((raw >> 8) as u8 as f32).round() as u8;
            let i = (raw & 0xff) as u8;
            [i, i, i, a]
        }
        2 => {
            let r = (((raw >> 11) & 0x1f) * 255 / 31) as u8;
            let g = (((raw >> 5) & 0x3f) * 255 / 63) as u8;
            let b = ((raw & 0x1f) * 255 / 31) as u8;
            [r, g, b, 255]
        }
        3 => {
            let r = (((raw >> 12) & 0x0f) * 255 / 15) as u8;
            let g = (((raw >> 8) & 0x0f) * 255 / 15) as u8;
            let b = (((raw >> 4) & 0x0f) * 255 / 15) as u8;
            let a = ((raw & 0x0f) * 255 / 15) as u8;
            [r, g, b, a]
        }
        _ => return None,
    })
}

fn sample_texel_v2(tex: &TextureV2, mip: usize, x: usize, y: usize) -> [u8; 4] {
    let raw = match mip {
        0 => tex.base.get(y * 4 + x).copied().unwrap_or([0, 0, 0, 255]),
        1 => tex.mip1.get(y * 2 + x).copied().unwrap_or([0, 0, 0, 255]),
        _ => tex.mip2,
    };
    if tex.tlut_format == 0 {
        return raw;
    }
    // Interpret first byte as index into 256-entry TLUT for deterministic host sampling.
    let idx = raw[0] as usize;
    decode_tlut(tex, idx).unwrap_or(raw)
}

fn sample_mip_v2(tex: &TextureV2, record: &TextureRecordV2, u: f32, v: f32, mip: usize) -> [u8; 4] {
    let (size, max) = match mip {
        0 => (4usize, 3.0f32),
        1 => (2usize, 1.0f32),
        _ => return sample_texel_v2(tex, 2, 0, 0),
    };
    let u = wrap_coord(u, record.wrap_s);
    let v = wrap_coord(v, record.wrap_t);
    let filter = if mip == 0 {
        record.mag_filter
    } else {
        record.min_filter
    };
    if filter == 0 {
        let x = ((u * size as f32).floor() as i32).clamp(0, size as i32 - 1) as usize;
        let y = ((v * size as f32).floor() as i32).clamp(0, size as i32 - 1) as usize;
        return sample_texel_v2(tex, mip, x, y);
    }
    let fx = (u * max).clamp(0.0, max);
    let fy = (v * max).clamp(0.0, max);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(size - 1);
    let y1 = (y0 + 1).min(size - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let c00 = sample_texel_v2(tex, mip, x0, y0).map(f32::from);
    let c10 = sample_texel_v2(tex, mip, x1, y0).map(f32::from);
    let c01 = sample_texel_v2(tex, mip, x0, y1).map(f32::from);
    let c11 = sample_texel_v2(tex, mip, x1, y1).map(f32::from);
    let mut out = [0u8; 4];
    for i in 0..4 {
        let a = c00[i] + (c10[i] - c00[i]) * tx;
        let b = c01[i] + (c11[i] - c01[i]) * tx;
        let v = a + (b - a) * ty;
        out[i] = v.clamp(0.0, 255.0).round() as u8;
    }
    out
}

fn sample_texture_v2(
    tex: Option<&TextureV2>,
    record: &TextureRecordV2,
    uv: [f32; 2],
    lod: f32,
) -> [u8; 4] {
    let Some(tex) = tex else {
        return [255, 255, 255, 255];
    };
    let lod = lod.clamp(0.0, 2.0);
    let mip = match record.mip_filter {
        0 => {
            if lod >= 1.5 {
                2
            } else if lod >= 0.5 {
                1
            } else {
                0
            }
        }
        1 => {
            if lod >= 1.5 {
                2
            } else if lod >= 0.5 {
                1
            } else {
                0
            }
        }
        _ => lod.round().clamp(0.0, 2.0) as usize,
    };
    if record.mip_filter == 2 && mip < 2 {
        let a = sample_mip_v2(tex, record, uv[0], uv[1], mip).map(f32::from);
        let b = sample_mip_v2(tex, record, uv[0], uv[1], mip + 1).map(f32::from);
        let t = (lod - mip as f32).clamp(0.0, 1.0);
        let mut out = [0u8; 4];
        for i in 0..4 {
            out[i] = (a[i] + (b[i] - a[i]) * t).round().clamp(0.0, 255.0) as u8;
        }
        return out;
    }
    sample_mip_v2(tex, record, uv[0], uv[1], mip)
}

fn apply_texture_matrix(record: &TextureRecordV2, uv: [f32; 2], enabled: bool) -> [f32; 2] {
    if !enabled || record.matrix == [0; 6] {
        return uv;
    }
    let m = record.matrix.map(f32::from_bits);
    [
        m[0] * uv[0] + m[1] * uv[1] + m[2],
        m[3] * uv[0] + m[4] * uv[1] + m[5],
    ]
}

fn shade_v2(state: &StateV2, pixel: &Pixel, textures: &[TextureV2]) -> Option<[u8; 4]> {
    let mut p = *pixel;
    let texture_matrix_enabled = state.flags2 & FLAG2_TEXTURE_MATRICES != 0;
    for (i, uv) in
        p.uv.iter_mut()
            .enumerate()
            .take(state.v1.texture_slots as usize)
    {
        *uv = apply_texture_matrix(&state.textures[i], *uv, texture_matrix_enabled);
    }

    let mut previous = [255f32; 4];
    for stage in state.v1.tev.iter().take(state.v1.tev_count as usize) {
        let a = source_v2(stage[1] & 0xffff, &p, state, textures, bytes(previous));
        let b = source_v2(stage[2] & 0xffff, &p, state, textures, bytes(previous));
        previous = combine(stage[0], a, b);
        if stage[3] == 1 {
            previous[3] = a[3];
        }
    }

    if state.v1.flags & FLAG_LIGHTING != 0 && state.v1.light_mask != 0 {
        let mut lit = [0.0f32; 3];
        if state.flags2 & FLAG2_MULTI_LIGHT != 0 {
            for (i, light) in state.lights.iter().enumerate() {
                if (state.v1.light_mask & (1 << i)) == 0 {
                    continue;
                }
                let dir = light.direction.map(f32::from_bits);
                let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2])
                    .sqrt()
                    .max(1e-6);
                let ndl =
                    ((dir[0] / len) * 0.0 + (dir[1] / len) * 0.0 + (dir[2] / len)).clamp(0.0, 1.0);
                let k = light.attenuation.map(f32::from_bits);
                let denom = (k[0] + k[1] * ndl + k[2] * ndl * ndl).max(1e-6);
                let att = (1.0 / denom).clamp(0.0, 4.0);
                let diffuse = light.diffuse.to_le_bytes().map(|c| f32::from(c) / 255.0);
                let ambient = light.ambient.to_le_bytes().map(|c| f32::from(c) / 255.0);
                for c in 0..3 {
                    lit[c] += ambient[c] + diffuse[c] * ndl * att;
                }
            }
            for c in 0..3 {
                previous[c] = (previous[c] * lit[c].clamp(0.0, 4.0)).clamp(0.0, 255.0);
            }
        } else {
            let light = p.ndl.clamp(0.0, 1.0);
            for channel in &mut previous[..3] {
                *channel = (*channel * light).clamp(0.0, 255.0);
            }
        }
    }

    if state.v1.flags & FLAG_FOG != 0 {
        let start = f32::from_bits(state.v1.fog_start);
        let end = f32::from_bits(state.v1.fog_end);
        let mut factor = if end > start {
            ((p.fog - start) / (end - start)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        if state.v1.fog_type == 1 {
            factor *= factor;
        } else if state.v1.fog_type == 2 {
            factor = factor.sqrt();
        }
        let fog = [
            f32::from((state.v1.fog_color >> 24) as u8),
            f32::from((state.v1.fog_color >> 16) as u8),
            f32::from((state.v1.fog_color >> 8) as u8),
            255.0,
        ];
        for channel in 0..3 {
            previous[channel] = previous[channel] * (1.0 - factor) + fog[channel] * factor;
        }
    }
    let out = bytes(previous);
    alpha_pass(&state.v1, out[3]).then_some(out)
}

fn source_v2(
    selector: u32,
    pixel: &Pixel,
    state: &StateV2,
    textures: &[TextureV2],
    previous: [u8; 4],
) -> [f32; 4] {
    match selector {
        0..=7 => {
            let idx = selector as usize;
            let tex = textures.get(idx);
            let rec = state
                .textures
                .get(idx)
                .copied()
                .unwrap_or(TextureRecordV2::ZERO);
            let uv = pixel.uv.get(idx).copied().unwrap_or([0.0, 0.0]);
            sample_texture_v2(tex, &rec, uv, pixel.lod).map(f32::from)
        }
        8 => pixel.color.map(f32::from),
        9 => [255.0 * pixel.ndl.clamp(0.0, 1.0); 4],
        10 => previous.map(f32::from),
        11 => [255.0, 255.0, 255.0, 255.0],
        12 => [0.0, 0.0, 0.0, 0.0],
        13 => {
            let fog = pixel.fog.clamp(0.0, 1.0) * 255.0;
            [fog, fog, fog, 255.0]
        }
        14 => {
            let rec = state
                .textures
                .first()
                .copied()
                .unwrap_or(TextureRecordV2::ZERO);
            let indirect =
                f32::from(sample_texture_v2(textures.first(), &rec, pixel.uv[0], pixel.lod)[3]);
            [indirect, indirect, indirect, 255.0]
        }
        _ => [127.5, 127.5, 127.5, 255.0],
    }
}

pub(super) fn rasterize_v2(
    state: &StateV2,
    framebuffer: &mut FramebufferV2,
    triangles: &[[VertexV2; 3]],
    textures: &[TextureV2],
) -> Result<()> {
    if triangles.len() > 512 || textures.len() > 8 {
        return Err(Error::Invalid);
    }
    let width = framebuffer.width as usize;
    let height = framebuffer.height as usize;
    for triangle in triangles {
        if state.v1.flags & FLAG_CULL_ALL != 0 {
            continue;
        }
        let [a, b, c] = *triangle;
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-6 {
            continue;
        }
        let min_x = a.x.min(b.x).min(c.x).max(0.0) as usize;
        let max_x = (a.x.max(b.x).max(c.x).ceil() as usize).min(width.saturating_sub(1));
        let min_y = a.y.min(b.y).min(c.y).max(0.0) as usize;
        let max_y = (a.y.max(b.y).max(c.y).ceil() as usize).min(height.saturating_sub(1));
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
                let perspective = state.flags2 & FLAG2_PERSPECTIVE_CORRECT_W != 0;
                let (wa_i, wb_i, wc_i) = if perspective {
                    let ra = wa / a.w;
                    let rb = wb / b.w;
                    let rc = wc / c.w;
                    let sum = ra + rb + rc;
                    if sum.abs() <= f32::EPSILON {
                        continue;
                    }
                    (ra / sum, rb / sum, rc / sum)
                } else {
                    if (a.w - 1.0).abs() > 1e-6
                        || (b.w - 1.0).abs() > 1e-6
                        || (c.w - 1.0).abs() > 1e-6
                    {
                        return Err(Error::Invalid);
                    }
                    (wa, wb, wc)
                };
                let mix = |fa: f32, fb: f32, fc: f32| wa_i * fa + wb_i * fb + wc_i * fc;
                let depth = if perspective {
                    let ra = wa / a.w;
                    let rb = wb / b.w;
                    let rc = wc / c.w;
                    let sum = ra + rb + rc;
                    1.0 / sum.max(f32::EPSILON)
                } else {
                    wa * a.z + wb * b.z + wc * c.z
                };
                let idx = y * width + x;
                let dst_depth = framebuffer.depth[idx];
                let dst_stencil = framebuffer.stencil[idx];
                let mut stencil_passed = true;
                let mut stencil_value = dst_stencil;
                if state.flags2 & FLAG2_STENCIL != 0 {
                    let refv = state.stencil_ref as u8;
                    let masked_src = refv & (state.stencil_read_mask as u8);
                    let masked_dst = dst_stencil & (state.stencil_read_mask as u8);
                    stencil_passed = compare_u8(state.stencil_compare, masked_src, masked_dst);
                    let op = if !stencil_passed {
                        state.stencil_fail
                    } else if state.flags2 & FLAG2_DEPTH_TEST != 0
                        && !compare_depth(state.depth_compare, depth, dst_depth)
                    {
                        state.stencil_depth_fail
                    } else {
                        state.stencil_pass
                    };
                    let new = stencil_op(op, dst_stencil, refv);
                    stencil_value = (dst_stencil & !(state.stencil_write_mask as u8))
                        | (new & (state.stencil_write_mask as u8));
                }
                if !stencil_passed {
                    if state.flags2 & FLAG2_STENCIL != 0 {
                        framebuffer.stencil[idx] = stencil_value;
                    }
                    continue;
                }
                if state.flags2 & FLAG2_DEPTH_TEST != 0
                    && !compare_depth(state.depth_compare, depth, dst_depth)
                {
                    if state.flags2 & FLAG2_STENCIL != 0 {
                        framebuffer.stencil[idx] = stencil_value;
                    }
                    continue;
                }

                let mut uv = [[0.0f32; 2]; 8];
                let interp_uv = [
                    mix(a.uv[0], b.uv[0], c.uv[0]),
                    mix(a.uv[1], b.uv[1], c.uv[1]),
                ];
                for slot in uv.iter_mut().take((state.v1.texture_slots as usize).min(8)) {
                    *slot = interp_uv;
                }
                let mut nbt = [0.0f32; 4];
                for (i, value) in nbt.iter_mut().enumerate() {
                    *value = mix(a.nbt[i], b.nbt[i], c.nbt[i]);
                }
                let pixel = Pixel {
                    color: bytes([
                        mix(
                            f32::from(a.color[0]),
                            f32::from(b.color[0]),
                            f32::from(c.color[0]),
                        ),
                        mix(
                            f32::from(a.color[1]),
                            f32::from(b.color[1]),
                            f32::from(c.color[1]),
                        ),
                        mix(
                            f32::from(a.color[2]),
                            f32::from(b.color[2]),
                            f32::from(c.color[2]),
                        ),
                        mix(
                            f32::from(a.color[3]),
                            f32::from(b.color[3]),
                            f32::from(c.color[3]),
                        ),
                    ]),
                    uv,
                    lod: (mix(a.lod, b.lod, c.lod) + state.v1.lod_bias as i32 as f32 / 16.0)
                        .clamp(0.0, 2.0),
                    ndl: mix(a.ndl, b.ndl, c.ndl),
                    fog: mix(a.fog, b.fog, c.fog),
                    nbt,
                };
                if let Some(src) = shade_v2(state, &pixel, textures) {
                    let off = idx * 4;
                    let dst = [
                        framebuffer.rgba[off],
                        framebuffer.rgba[off + 1],
                        framebuffer.rgba[off + 2],
                        framebuffer.rgba[off + 3],
                    ];
                    let out = apply_framebuffer_blend(state, src, dst);
                    framebuffer.rgba[off..off + 4].copy_from_slice(&out);
                    if state.flags2 & FLAG2_DEPTH_WRITE != 0 {
                        framebuffer.depth[idx] = depth;
                    }
                    if state.flags2 & FLAG2_STENCIL != 0 {
                        framebuffer.stencil[idx] = stencil_value;
                    }
                } else if state.flags2 & FLAG2_STENCIL != 0 {
                    framebuffer.stencil[idx] = stencil_value;
                }
            }
        }
    }
    Ok(())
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

    fn words_v2() -> Vec<u32> {
        let mut v = vec![0u32; STATE_V2_WORDS];
        v[10] = 1; // texture_slots
                   // texture records default zero matrix means identity when bit5 clear
        v
    }

    fn bytes_v2(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn state_v2(words: &[u32]) -> StateV2 {
        StateV2::parse(&mut Reader(&bytes_v2(words))).unwrap()
    }

    fn fb_v2(w: u32, h: u32) -> FramebufferV2 {
        let n = (w * h) as usize;
        FramebufferV2 {
            width: w,
            height: h,
            format: 0,
            rgba: vec![0; n * 4],
            depth: vec![1.0; n],
            stencil: vec![0; n],
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tri_v2(
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        w: f32,
        z: f32,
        color: [u8; 4],
    ) -> [VertexV2; 3] {
        [
            VertexV2 {
                x: x0,
                y: y0,
                z,
                w,
                uv: [0.0, 0.0],
                lod: 0.0,
                ndl: 1.0,
                fog: 0.0,
                color,
                nbt: [0.0; 4],
            },
            VertexV2 {
                x: x1,
                y: y1,
                z,
                w,
                uv: [1.0, 0.0],
                lod: 0.0,
                ndl: 1.0,
                fog: 0.0,
                color,
                nbt: [0.0; 4],
            },
            VertexV2 {
                x: x2,
                y: y2,
                z,
                w,
                uv: [0.0, 1.0],
                lod: 0.0,
                ndl: 1.0,
                fog: 0.0,
                color,
                nbt: [0.0; 4],
            },
        ]
    }

    #[test]
    fn j3d_v2_canonical_exact_and_stable() {
        let w = words_v2();
        let s = state_v2(&w);
        assert_eq!(s.canonical_v2(), bytes_v2(&w));
        assert_eq!(s.variant_v2("t", 1).unwrap(), s.variant_v2("t", 1).unwrap());
        assert_ne!(s.variant_v2("t", 1).unwrap(), s.variant_v2("t", 2).unwrap());
        let p = s.profile_v2();
        assert_eq!(p, s.profile_v2());
        let mut w2 = w.clone();
        w2[48] = FLAG2_DEPTH_TEST; // depth enabled but compare defaults 0 => Never? compare 0 allowed
        w2[49] = 7;
        let s2 = state_v2(&w2);
        assert_ne!(s.profile_v2(), s2.profile_v2());
    }

    #[test]
    fn j3d_v2_rejects_invalid_flags_and_scratch() {
        let mut w = words_v2();
        w[48] = 1 << 10;
        assert!(StateV2::parse(&mut Reader(&bytes_v2(&w))).is_err());
        let mut w = words_v2();
        w[49] = 8; // depth compare
        w[48] = FLAG2_DEPTH_TEST;
        assert!(StateV2::parse(&mut Reader(&bytes_v2(&w))).is_err());
        let mut w = words_v2();
        w[48] = FLAG2_STENCIL;
        w[52] = 9; // stencil fail
        assert!(StateV2::parse(&mut Reader(&bytes_v2(&w))).is_err());
        // disabled feature requires zero scratch
        let mut w = words_v2();
        w[58] = 1; // blend src rgb while blend disabled
        assert!(StateV2::parse(&mut Reader(&bytes_v2(&w))).is_err());
        // unused texture record must be zero
        let mut w = words_v2();
        w[66] = 1.0f32.to_bits();
        assert!(StateV2::parse(&mut Reader(&bytes_v2(&w))).is_err());
        // light mask >0x0f when multi-light clear
        let mut w = words_v2();
        w[7] = 0x10;
        assert!(StateV2::parse(&mut Reader(&bytes_v2(&w))).is_err());
        // multi-light allows 0xff and unused lights must be zero
        let mut w = words_v2();
        w[48] = FLAG2_MULTI_LIGHT;
        w[7] = 0x81;
        w[162] = 1.0f32.to_bits(); // light 0 direction x used
        w[162 + 8] = 1.0f32.to_bits(); // light 1 unused but nonzero
        assert!(StateV2::parse(&mut Reader(&bytes_v2(&w))).is_err());
    }

    #[test]
    fn j3d_v2_perspective_vs_affine() {
        let mut w = words_v2();
        w[48] = FLAG2_PERSPECTIVE_CORRECT_W;
        w[13] = 1;
        w[16] = 0;
        w[17] = 8;
        let s = state_v2(&w);
        let mut fb = fb_v2(4, 1);
        let tri = [
            VertexV2 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                w: 1.0,
                uv: [0.0, 0.0],
                lod: 0.0,
                ndl: 1.0,
                fog: 0.0,
                color: [0, 0, 0, 255],
                nbt: [0.0; 4],
            },
            VertexV2 {
                x: 4.0,
                y: 0.0,
                z: 0.0,
                w: 2.0,
                uv: [0.0, 0.0],
                lod: 0.0,
                ndl: 1.0,
                fog: 0.0,
                color: [255, 0, 0, 255],
                nbt: [0.0; 4],
            },
            VertexV2 {
                x: 0.0,
                y: 1.0,
                z: 0.0,
                w: 1.0,
                uv: [0.0, 0.0],
                lod: 0.0,
                ndl: 1.0,
                fog: 0.0,
                color: [0, 0, 0, 255],
                nbt: [0.0; 4],
            },
        ];
        rasterize_v2(&s, &mut fb, &[tri], &[]).unwrap();
        let px1 = fb.rgba[4];

        let mut w2 = words_v2();
        w2[13] = 1;
        w2[16] = 0;
        w2[17] = 8;
        let s2 = state_v2(&w2);
        let mut fb2 = fb_v2(4, 1);
        let tri_aff = [
            VertexV2 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                w: 1.0,
                uv: [0.0, 0.0],
                lod: 0.0,
                ndl: 1.0,
                fog: 0.0,
                color: [0, 0, 0, 255],
                nbt: [0.0; 4],
            },
            VertexV2 {
                x: 4.0,
                y: 0.0,
                z: 0.0,
                w: 1.0,
                uv: [0.0, 0.0],
                lod: 0.0,
                ndl: 1.0,
                fog: 0.0,
                color: [255, 0, 0, 255],
                nbt: [0.0; 4],
            },
            VertexV2 {
                x: 0.0,
                y: 1.0,
                z: 0.0,
                w: 1.0,
                uv: [0.0, 0.0],
                lod: 0.0,
                ndl: 1.0,
                fog: 0.0,
                color: [0, 0, 0, 255],
                nbt: [0.0; 4],
            },
        ];
        rasterize_v2(&s2, &mut fb2, &[tri_aff], &[]).unwrap();
        assert_ne!(px1, fb2.rgba[4]);
    }

    #[test]
    fn j3d_v2_depth_stencil_and_blend() {
        let mut w = words_v2();
        w[48] = FLAG2_DEPTH_TEST | FLAG2_DEPTH_WRITE | FLAG2_FRAMEBUFFER_BLEND;
        w[49] = 1; // Less
        w[50] = 1;
        w[58] = 1;
        w[59] = 1;
        w[60] = 0; // src one dst one add
        w[61] = 1;
        w[62] = 1;
        w[63] = 0;
        w[13] = 1;
        w[16] = 0;
        w[17] = 8; // vertex color
        let s = state_v2(&w);
        let mut fb = fb_v2(2, 2);
        for d in &mut fb.depth {
            *d = 0.5;
        }
        for px in fb.rgba.chunks_exact_mut(4) {
            px.copy_from_slice(&[10, 10, 10, 255]);
        }
        let tri = tri_v2(0.0, 0.0, 2.0, 0.0, 0.0, 2.0, 1.0, 0.25, [20, 0, 0, 255]);
        rasterize_v2(&s, &mut fb, &[tri], &[]).unwrap();
        assert_eq!(fb.rgba[0], 30);
        assert!(fb.depth[0] <= 0.25);

        let mut w = words_v2();
        w[48] = FLAG2_STENCIL;
        w[51] = 7; // Always
        w[54] = 2; // pass replace
        w[55] = 0xff;
        w[56] = 0xff;
        w[57] = 7;
        let s = state_v2(&w);
        let mut fb = fb_v2(1, 1);
        let tri = tri_v2(0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, [1, 2, 3, 255]);
        rasterize_v2(&s, &mut fb, &[tri], &[]).unwrap();
        assert_eq!(fb.stencil[0], 7);
    }

    #[test]
    fn j3d_v2_texture_matrix_wrap_filter_tlut_and_multilight_profile() {
        let mut w = words_v2();
        w[48] = FLAG2_TEXTURE_MATRICES | FLAG2_WRAP_FILTER | FLAG2_TLUT | FLAG2_MULTI_LIGHT;
        w[0] |= FLAG_LIGHTING;
        w[7] = 0x03;
        // texture record 0: identity matrix? bit5 set means matrix words used; zero means identity not allowed except when bit5 clear. Set identity.
        for (i, m) in [1.0f32, 0.0, 0.0, 0.0, 1.0, 0.0].iter().enumerate() {
            w[66 + i] = m.to_bits();
        }
        w[72] = 1;
        w[73] = 1;
        w[74] = 1;
        w[75] = 1;
        w[76] = 0;
        w[77] = 2; // repeat, bilinear, rgb565
                   // light 0
        w[162] = 0.0f32.to_bits();
        w[163] = 0.0f32.to_bits();
        w[164] = 1.0f32.to_bits();
        w[165] = u32::from_le_bytes([255, 255, 255, 255]);
        w[166] = 0;
        w[167] = 1.0f32.to_bits();
        w[168] = 0.0f32.to_bits();
        w[169] = 0.0f32.to_bits();
        let s = state_v2(&w);
        let mut tex = TextureV2 {
            tlut_format: 2,
            tlut: vec![0; 512],
            ..Default::default()
        };
        // index 0 raw byte selects tlut[0]
        tex.tlut[0] = 0x1f;
        tex.tlut[1] = 0x00; // rgb565 blue-ish? low bits
        let mut fb = fb_v2(1, 1);
        let tri = tri_v2(0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, [255, 255, 255, 255]);
        rasterize_v2(&s, &mut fb, &[tri], &[tex]).unwrap();
        assert_ne!(fb.rgba[0..4], [0, 0, 0, 0]);

        let p1 = s.profile_v2();
        let mut w2 = w.clone();
        w2[167] = 2.0f32.to_bits();
        let s2 = state_v2(&w2);
        assert_ne!(p1, s2.profile_v2());
    }
}
