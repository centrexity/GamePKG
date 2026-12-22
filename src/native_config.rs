//! Signed, platform-neutral requests translated into reviewed host plans.
use crate::manifest::{Manifest, Shader};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use wgpu_types as wgpu;

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NativeRuntime {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<Memory>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphics: Option<Graphics>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Memory {
    pub layout: MemoryLayout,
    /// Ordered opaque read/write backings. No process or guest addresses.
    pub regions: Vec<u64>,
}
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MemoryLayout {
    BuffersV1,
}

pub(crate) fn valid_worker(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !name.starts_with("__gamepkg")
        && syn::parse_str::<syn::Ident>(name).is_ok()
}
impl NativeRuntime {
    pub fn validate(&self, manifest: &Manifest) -> Result<()> {
        ensure!(
            manifest.uses_service_runtime() && manifest.native_service_entry.is_game_main(),
            "native_runtime requires native_services and game_main"
        );
        ensure!(
            self.workers.len() <= 256,
            "too many reviewed worker entries"
        );
        let mut names = std::collections::BTreeSet::new();
        for name in &self.workers {
            ensure!(
                valid_worker(name) && name != "game_main" && names.insert(name),
                "invalid or duplicate reviewed worker entry"
            );
        }
        if let Some(memory) = &self.memory {
            validate_regions(&memory.regions)?;
            let bytes: u64 = memory.regions.iter().sum();
            ensure!(
                bytes <= manifest.limits.hard_memory_bytes,
                "native memory regions exceed the signed hard limit"
            );
        }
        let windows: Vec<_> = self
            .memory
            .as_ref()
            .map(|m| {
                m.regions
                    .iter()
                    .map(|bytes| crate::port_host::local_runtime::Window {
                        address: 0,
                        bytes: *bytes,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let charge =
            crate::port_host::local_runtime::Runtime::required_budget(&windows, 32, 1024 * 1024)
                .map_err(|error| anyhow::anyhow!("native memory layout: {error:?}"))?;
        ensure!(
            charge <= manifest.limits.hard_memory_bytes,
            "native memory, task stacks and runtime bookkeeping exceed the signed hard limit"
        );
        if let Some(graphics) = &self.graphics {
            ensure!(
                manifest.native_graphics.is_none(),
                "choose native_graphics or native_runtime.graphics"
            );
            graphics.validate(&manifest.shaders)?;
        }
        Ok(())
    }
}
pub(crate) fn validate_regions(regions: &[u64]) -> Result<()> {
    ensure!(
        !regions.is_empty() && regions.len() <= 32,
        "invalid native memory region count"
    );
    ensure!(
        regions
            .iter()
            .all(|n| *n > 0 && *n <= 1024 * 1024 * 1024 && n.is_multiple_of(65536)),
        "native memory regions must be 64 KiB-aligned sizes between 64 KiB and 1 GiB"
    );
    ensure!(
        regions.iter().sum::<u64>() <= 4 * 1024 * 1024 * 1024,
        "native memory region total exceeds 4 GiB"
    );
    Ok(())
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Graphics {
    pub samples: u32,
    pub pipelines: Vec<PipelineDefinition>,
}
impl Graphics {
    pub fn validate(&self, shaders: &[Shader]) -> Result<()> {
        ensure!(
            !self.pipelines.is_empty()
                && self.pipelines.len() <= 256
                && matches!(self.samples, 1 | 2 | 4 | 8),
            "invalid native pipeline count or samples"
        );
        for pipeline in &self.pipelines {
            ensure!(
                pipeline.vertex.stage == "vertex"
                    && pipeline.fragment.stage == "fragment"
                    && shaders.contains(&pipeline.vertex)
                    && shaders.contains(&pipeline.fragment),
                "native pipeline stages must select declared signed shaders"
            );
            pipeline.validate()?;
        }
        ensure!(
            shaders.iter().all(|s| self
                .pipelines
                .iter()
                .any(|p| &p.vertex == s || &p.fragment == s)),
            "native pipeline configuration has unused shader declarations"
        );
        Ok(())
    }
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PipelineDefinition {
    pub vertex: Shader,
    pub fragment: Shader,
    pub stride: u64,
    pub attributes: Vec<wgpu::VertexAttribute>,
    pub uniform_bytes: u64,
    pub textures: Vec<wgpu::TextureViewDimension>,
    pub blend: Option<wgpu::BlendState>,
    pub cull: Option<wgpu::Face>,
    pub depth_write: bool,
    pub depth_compare: wgpu::CompareFunction,
    #[serde(default)]
    pub raster: RasterState,
    #[serde(default)]
    pub uniform_policy: UniformPolicy,
}
impl PipelineDefinition {
    pub fn validate(&self) -> Result<()> {
        self.vertex.validate()?;
        self.fragment.validate()?;
        validate_layout(
            self.stride,
            &self.attributes,
            self.uniform_bytes,
            &self.textures,
            &self.raster,
            &self.uniform_policy,
        )
    }
}
pub(crate) fn validate_layout(
    stride: u64,
    attributes: &[wgpu::VertexAttribute],
    uniform_bytes: u64,
    textures: &[wgpu::TextureViewDimension],
    raster: &RasterState,
    policy: &UniformPolicy,
) -> Result<()> {
    ensure!(raster.validate(), "invalid verified raster state");
    ensure!(
        stride > 0
            && stride <= 256
            && stride.is_multiple_of(4)
            && uniform_bytes > 0
            && uniform_bytes <= 65536
            && uniform_bytes.is_multiple_of(16)
            && textures.len() <= 8,
        "invalid host pipeline layout"
    );
    let mut locations = std::collections::BTreeSet::new();
    ensure!(
        attributes.len() <= 16
            && attributes.iter().all(|a| a
                .offset
                .checked_add(a.format.size())
                .is_some_and(|end| end <= stride)
                && a.offset.is_multiple_of(a.format.size().min(4))
                && a.shader_location < 16
                && locations.insert(a.shader_location))
            && textures.iter().all(|d| matches!(
                d,
                wgpu::TextureViewDimension::D2 | wgpu::TextureViewDimension::Cube
            )),
        "invalid host attributes/textures"
    );
    if let UniformPolicy::Nv2aV1 { cube } = policy {
        ensure!(
            uniform_bytes == crate::shaders::nv2a::BYTES as u64
                && stride == 256
                && attributes.len() == 16
                && attributes
                    .iter()
                    .enumerate()
                    .all(|(i, a)| a.offset == i as u64 * 16
                        && a.shader_location == i as u32
                        && a.format == wgpu::VertexFormat::Float32x4)
                && textures.len() == 4
                && textures.iter().zip(cube).all(|(d, c)| *d
                    == if *c {
                        wgpu::TextureViewDimension::Cube
                    } else {
                        wgpu::TextureViewDimension::D2
                    }),
            "NVI1 requires its exact verified layout"
        );
    }
    Ok(())
}
/// Structured data admitted for a particular signed, verified shader template.
/// This validates representation, not NV2A execution/translation or fidelity.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub enum UniformPolicy {
    #[default]
    Opaque,
    Nv2aV1 {
        cube: [bool; 4],
    },
}
/// Host-verified state variants, never arbitrary game shader/pipeline input.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RasterState {
    pub topology: wgpu::PrimitiveTopology,
    pub front_face: wgpu::FrontFace,
    pub color_writes: wgpu::ColorWrites,
    pub depth_format: wgpu::TextureFormat,
    pub bias: wgpu::DepthBiasState,
    pub stencil: wgpu::StencilState,
}
impl Default for RasterState {
    fn default() -> Self {
        Self {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            color_writes: wgpu::ColorWrites::ALL,
            depth_format: wgpu::TextureFormat::Depth32Float,
            bias: Default::default(),
            stencil: Default::default(),
        }
    }
}
impl RasterState {
    pub(crate) fn validate(&self) -> bool {
        matches!(
            self.topology,
            wgpu::PrimitiveTopology::PointList
                | wgpu::PrimitiveTopology::LineList
                | wgpu::PrimitiveTopology::TriangleList
        ) && matches!(
            self.depth_format,
            wgpu::TextureFormat::Depth32Float
                | wgpu::TextureFormat::Depth24PlusStencil8
                | wgpu::TextureFormat::Depth32FloatStencil8
        ) && self.color_writes.bits() <= 15
            && self.stencil.read_mask <= 255
            && self.stencil.write_mask <= 255
            && self.bias.slope_scale.is_finite()
            && self.bias.clamp.is_finite()
            && (self.depth_format.has_stencil_aspect()
                || self.stencil == wgpu::StencilState::default())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) fn fixture() -> Manifest {
        let mut m = Manifest::parse(include_bytes!(
            "../tests/fixtures/legacy-minimal/manifest.toml"
        ))
        .unwrap();
        m.native_services = true;
        m.limits.hard_memory_bytes = 512 * 1024 * 1024;
        let vertex = Shader {
            source: "shaders/scene.slang".into(),
            entry: "vertexMain".into(),
            stage: "vertex".into(),
        };
        let fragment = Shader {
            source: "shaders/scene.slang".into(),
            entry: "fragmentMain".into(),
            stage: "fragment".into(),
        };
        m.shaders = vec![vertex.clone(), fragment.clone()];
        let pipeline = PipelineDefinition {
            vertex,
            fragment,
            stride: 32,
            attributes: vec![
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 16,
                    shader_location: 1,
                },
            ],
            uniform_bytes: 64,
            textures: vec![],
            blend: None,
            cull: None,
            depth_write: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            raster: Default::default(),
            uniform_policy: Default::default(),
        };
        m.native_runtime = Some(NativeRuntime {
            memory: Some(Memory {
                layout: MemoryLayout::BuffersV1,
                regions: vec![65536, 131072],
            }),
            workers: vec!["reviewed_worker".into()],
            graphics: Some(Graphics {
                samples: 1,
                pipelines: vec![pipeline.clone(), pipeline],
            }),
        });
        m
    }
    fn parse(m: &Manifest) -> Result<Manifest> {
        Manifest::parse(toml::to_string(m)?.as_bytes())
    }
    #[test]
    fn native_configuration_roundtrip_and_signed_bounds() {
        let m = fixture();
        let decoded = parse(&m).unwrap();
        assert_eq!(
            toml::to_string(&m).unwrap(),
            toml::to_string(&decoded).unwrap()
        );
        for regions in [
            vec![],
            vec![0],
            vec![4096],
            vec![65537],
            vec![u64::MAX],
            vec![65536; 33],
            vec![1024 * 1024 * 1024; 5],
            vec![1024 * 1024 * 1024],
        ] {
            let mut bad = m.clone();
            bad.native_runtime
                .as_mut()
                .unwrap()
                .memory
                .as_mut()
                .unwrap()
                .regions = regions;
            assert!(parse(&bad).is_err());
        }
        for workers in [
            vec!["x"; 257],
            vec!["same", "same"],
            vec!["game_main"],
            vec!["__gamepkg_bad"],
            vec!["mod"],
            vec!["x();evil"],
            vec!["9bad"],
        ] {
            let mut bad = m.clone();
            bad.native_runtime.as_mut().unwrap().workers =
                workers.into_iter().map(str::to_string).collect();
            assert!(parse(&bad).is_err());
        }
        let mut bad = m.clone();
        bad.native_services = false;
        assert!(parse(&bad).is_err());
        let mut bad = m.clone();
        bad.native_graphics = Some(crate::manifest::NativeGraphics::VertexColorV1);
        assert!(parse(&bad).is_err());
        for table in [
            "native_runtime",
            "native_runtime.memory",
            "native_runtime.graphics",
        ] {
            let mut value = toml::Value::try_from(&m).unwrap();
            let mut target = &mut value;
            for key in table.split('.') {
                target = target.get_mut(key).unwrap();
            }
            target
                .as_table_mut()
                .unwrap()
                .insert("host_address".into(), toml::Value::Integer(123));
            assert!(Manifest::parse(toml::to_string(&value).unwrap().as_bytes()).is_err());
        }
    }
    #[test]
    fn native_pipeline_rejects_invalid_or_undeclared_inputs() {
        let m = fixture();
        type GraphicsMutation = Box<dyn Fn(&mut Graphics)>;
        let mutations: Vec<GraphicsMutation> = vec![
            Box::new(|g| g.samples = 3),
            Box::new(|g| g.pipelines.clear()),
            Box::new(|g| g.pipelines = vec![g.pipelines[0].clone(); 257]),
            Box::new(|g| g.pipelines[0].vertex.source = "shaders/undeclared.slang".into()),
            Box::new(|g| g.pipelines[0].fragment.stage = "compute".into()),
            Box::new(|g| g.pipelines[0].attributes[1].shader_location = 0),
            Box::new(|g| g.pipelines[0].attributes[1].offset = u64::MAX),
            Box::new(|g| g.pipelines[0].stride = 260),
            Box::new(|g| g.pipelines[0].uniform_bytes = 65552),
            Box::new(|g| g.pipelines[0].textures = vec![wgpu::TextureViewDimension::D3]),
            Box::new(|g| g.pipelines[0].raster.bias.clamp = f32::NAN),
            Box::new(|g| {
                g.pipelines[0].uniform_policy = UniformPolicy::Nv2aV1 { cube: [false; 4] }
            }),
        ];
        for mutation in mutations {
            let mut bad = m.clone();
            mutation(
                bad.native_runtime
                    .as_mut()
                    .unwrap()
                    .graphics
                    .as_mut()
                    .unwrap(),
            );
            assert!(parse(&bad).is_err());
        }
    }
    #[test]
    #[cfg(any(target_os = "linux", windows))]
    fn native_regions_match_actual_runtime_reservation() {
        let sizes = vec![65536, 131072];
        validate_regions(&sizes).unwrap();
        let windows: Vec<_> = sizes
            .iter()
            .map(|bytes| crate::port_host::local_runtime::Window {
                address: 0,
                bytes: *bytes,
            })
            .collect();
        let budget =
            crate::port_host::local_runtime::Runtime::required_budget(&windows, 32, 1024 * 1024)
                .unwrap();
        let runtime = crate::port_host::local_runtime::Runtime::new(
            &windows,
            vec![],
            budget,
            32,
            1024 * 1024,
        )
        .unwrap();
        assert_eq!(
            runtime
                .windows()
                .unwrap()
                .iter()
                .map(|(_, size)| *size)
                .collect::<Vec<_>>(),
            sizes
        );
        assert!(validate_regions(&[4096]).is_err());
    }

    #[test]
    #[cfg(any(target_os = "linux", windows))]
    fn native_region_and_worker_changes_bind_receipt_plan() {
        use crate::port_host::preparation::{LocalLayout, Plan, Target};
        let base = Plan::new(
            Target::Linux64,
            "game_main",
            vec!["reviewed_worker".into()],
            LocalLayout::None,
            true,
        )
        .unwrap();
        let plan = base
            .clone()
            .with_memory_regions(vec![65536, 131072])
            .unwrap();
        let encoded = serde_json::to_value(&plan).unwrap();
        assert_eq!(
            serde_json::from_value::<Plan>(encoded.clone()).unwrap(),
            plan
        );
        assert_ne!(base.identity(), plan.identity());
        assert_ne!(
            plan.identity(),
            base.with_memory_regions(vec![131072, 65536])
                .unwrap()
                .identity()
        );
        let mut invalid = encoded;
        invalid["memory_regions"] = serde_json::json!([4097]);
        assert!(serde_json::from_value::<Plan>(invalid).is_err());
        assert!(Plan::new(
            Target::Linux32,
            "game_main",
            vec![],
            LocalLayout::NativeRam,
            true
        )
        .unwrap()
        .with_memory_regions(vec![65536])
        .is_err());
        assert!(Plan::new(
            Target::Linux64,
            "game_main",
            vec!["same".into(), "same".into()],
            LocalLayout::None,
            true
        )
        .is_err());
    }
}
