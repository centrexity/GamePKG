//! Signed shader preparation and the private native pipeline payload.
use super::{
    textured_v1_recipe, textured_v2_recipe, Pipeline, PipelinePayload, RasterState, UniformPolicy,
};
use crate::manifest::NativeGraphics;
use crate::{archive::Package, manifest::Shader, port_host::admission::CheckedSources};
use anyhow::{ensure, Context, Result};
use eframe::wgpu;
use std::path::Path;

/// Reviewed host layout and exact stage selectors. A signed package only
/// supplies the Slang files named by these selectors.
pub struct PipelineRecipe {
    pub vertex: Shader,
    pub fragment: Shader,
    /// Optional host pins for fixed program catalogs. In vertex, fragment order.
    pub source_hashes: Option<[&'static str; 2]>,
    pub stride: u64,
    pub attributes: Vec<wgpu::VertexAttribute>,
    pub uniform_bytes: u64,
    pub textures: Vec<wgpu::TextureViewDimension>,
    pub blend: Option<wgpu::BlendState>,
    pub cull: Option<wgpu::Face>,
    pub depth_write: bool,
    pub depth_compare: wgpu::CompareFunction,
    pub raster: RasterState,
    pub uniform_policy: UniformPolicy,
}

/// Built only from a checked package snapshot and a host-reviewed recipe.
/// Neither bootstrap arguments nor game-facing APIs can construct this type.
pub struct VerifiedPipelines {
    source_kit: String,
    preparation: String,
    samples: u32,
    pipelines: Vec<Pipeline>,
}

impl VerifiedPipelines {
    pub fn prepare(
        cache: &Path,
        sources: &CheckedSources,
        package: &Package,
        settings: &crate::settings::Settings,
        recipes: Vec<PipelineRecipe>,
        samples: u32,
    ) -> Result<Self> {
        ensure!(
            !recipes.is_empty() && recipes.len() <= 256 && matches!(samples, 1 | 2 | 4 | 8),
            "invalid native pipeline count or samples"
        );
        ensure!(
            recipes.iter().all(
                |recipe| recipe.vertex.stage == "vertex" && recipe.fragment.stage == "fragment"
            ),
            "invalid reviewed native pipeline recipe"
        );
        // Verify and compile the same private bytes, including shader includes.
        let mut snapshot = tempfile::NamedTempFile::new()?;
        package.copy_verified_archive(&mut snapshot)?;
        let mut package = Package::open(snapshot.path())?;
        let checked = CheckedSources::verify(&mut package)?;
        let package_digest = package.archive_digest()?;
        ensure!(
            checked.identity() == sources.identity() && checked.files().eq(sources.files()),
            "shader package differs from checked game source kit"
        );
        for recipe in &recipes {
            if let Some(pins) = recipe.source_hashes {
                for (shader, expected) in [&recipe.vertex, &recipe.fragment].into_iter().zip(pins) {
                    ensure!(
                        crate::verify::digest(&package.read(&shader.source)?) == expected,
                        "shader source differs from reviewed template: {}",
                        shader.source
                    );
                }
            }
        }
        let selections = recipes
            .iter()
            .flat_map(|recipe| [&recipe.vertex, &recipe.fragment])
            .cloned()
            .collect::<Vec<_>>();
        let (stages, preparation) = crate::shaders::compile_native_sources_with_identity(
            cache,
            &package_digest,
            &mut package,
            &selections,
            settings,
        )?;
        let mut stages = stages.into_iter();
        let mut pipelines = Vec::with_capacity(recipes.len());
        for recipe in recipes {
            let vertex = stages.next().context("missing native vertex stage")?;
            let fragment = stages.next().context("missing native fragment stage")?;
            let pipeline = Pipeline {
                vertex: vertex.source,
                vertex_entry: vertex.entry,
                fragment: fragment.source,
                fragment_entry: fragment.entry,
                stride: recipe.stride,
                attributes: recipe.attributes,
                uniform_bytes: recipe.uniform_bytes,
                textures: recipe.textures,
                blend: recipe.blend,
                cull: recipe.cull,
                depth_write: recipe.depth_write,
                depth_compare: recipe.depth_compare,
                raster: recipe.raster,
                uniform_policy: recipe.uniform_policy,
            };
            pipeline.validate_layout()?;
            pipelines.push(pipeline);
        }
        Ok(Self {
            source_kit: sources.identity().into(),
            preparation,
            samples,
            pipelines,
        })
    }

    pub(crate) fn into_payload(self, sources: &CheckedSources) -> Result<PipelinePayload> {
        ensure!(
            self.source_kit == sources.identity(),
            "native pipelines belong to another source kit"
        );
        let encoded = serde_json::to_vec(&self.pipelines)?;
        ensure!(
            encoded.len() as u64 <= crate::archive::MAX_TOTAL,
            "compiled pipeline payload exceeds package budget"
        );
        let hashes = self
            .pipelines
            .iter()
            .map(|p| p.identity_with_samples(self.samples))
            .collect();
        Ok(PipelinePayload {
            encoded,
            hashes,
            samples: self.samples,
            preparation: vec![self.preparation],
        })
    }
}

pub(crate) fn prepare_for_manifest(
    root: &Path,
    sources: &CheckedSources,
    package: &crate::archive::Package,
    settings: &crate::settings::Settings,
) -> Result<Option<VerifiedPipelines>> {
    let manifest = sources.manifest();
    use eframe::wgpu;
    let stage = |stage| {
        manifest
            .shaders
            .iter()
            .find(|shader| shader.stage == stage)
            .cloned()
            .context("missing native Slang stage")
    };
    if let Some(graphics) = manifest
        .native_runtime
        .as_ref()
        .and_then(|c| c.graphics.as_ref())
    {
        graphics.validate(&manifest.shaders)?;
        let recipes = graphics
            .pipelines
            .iter()
            .map(|p| PipelineRecipe {
                vertex: p.vertex.clone(),
                fragment: p.fragment.clone(),
                source_hashes: None,
                stride: p.stride,
                attributes: p.attributes.clone(),
                uniform_bytes: p.uniform_bytes,
                textures: p.textures.clone(),
                blend: p.blend,
                cull: p.cull,
                depth_write: p.depth_write,
                depth_compare: p.depth_compare,
                raster: p.raster.clone(),
                uniform_policy: p.uniform_policy.clone(),
            })
            .collect();
        return VerifiedPipelines::prepare(
            root,
            sources,
            package,
            settings,
            recipes,
            graphics.samples,
        )
        .map(Some);
    }
    let recipe = match manifest.native_graphics {
        Some(NativeGraphics::VertexColorV1) => PipelineRecipe {
            vertex: stage("vertex")?,
            fragment: stage("fragment")?,
            source_hashes: None,
            stride: 32,
            attributes: wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4].to_vec(),
            uniform_bytes: 64,
            textures: Vec::new(),
            blend: None,
            cull: None,
            depth_write: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            raster: Default::default(),
            uniform_policy: Default::default(),
        },
        Some(NativeGraphics::TexturedV1) => textured_v1_recipe(),
        Some(NativeGraphics::TexturedV2) => textured_v2_recipe(),
        None => return Ok(None),
    };
    VerifiedPipelines::prepare(root, sources, package, settings, vec![recipe], 1).map(Some)
}
