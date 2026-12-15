use crate::launch_options::SplitArgs;
use crate::manifest::{Manifest, NativeGraphics};
#[cfg(target_os = "linux")]
use crate::port_host::owner::VerifiedAssets;
use crate::port_host::{
    admission::CheckedSources,
    graphics::{textured_v1_recipe, textured_v2_recipe, PipelineRecipe, VerifiedPipelines},
    preparation::{
        self, Artifact, Bootstrap, ExecutableReceipt, LocalLayout, Plan, Target,
        VerifiedExecutableBytes,
    },
    process::{NativeLaunch, Process},
};
use crate::registry::{InstalledVerified, VerifiedIdentity};
use anyhow::{ensure, Context, Result};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn plan(manifest: &Manifest) -> Result<Plan> {
    ensure!(
        manifest.uses_service_runtime(),
        "native compatibility requires the native service runtime"
    );
    let entry = manifest.native_service_entry.symbol();
    #[cfg(target_os = "linux")]
    let target = Target::Linux64;
    #[cfg(all(windows, target_arch = "x86_64"))]
    let target = Target::Windows64;
    #[cfg(all(windows, target_arch = "x86"))]
    let target = Target::Windows32;
    if let Some(config) = &manifest.native_runtime {
        config.validate(manifest)?;
    }
    let workers = manifest
        .native_runtime
        .as_ref()
        .map(|c| c.workers.clone())
        .unwrap_or_default();
    let regions = manifest
        .native_runtime
        .as_ref()
        .and_then(|c| c.memory.as_ref())
        .map(|m| m.regions.clone())
        .unwrap_or_default();
    Plan::new(target, entry, workers, LocalLayout::None, true)?.with_memory_regions(regions)
}

fn key(root: &Path, create: bool) -> Result<SigningKey> {
    let path = root.join(".native-build-key");
    if create && !path.exists() {
        let mut seed = [0; 32];
        crate::random::fill(&mut seed)?;
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(&seed)?;
        file.as_file().sync_all()?;
        match file.persist_noclobber(&path) {
            Ok(_) => {}
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.error.into()),
        }
    }
    let bytes = crate::files::read_regular(&path, 32, false)?;
    Ok(SigningKey::from_bytes(
        &bytes.try_into().ok().context("invalid native cache key")?,
    ))
}

fn prepare_graphics(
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

type SourceSnapshot = (
    CheckedSources,
    crate::archive::Package,
    Option<tempfile::NamedTempFile>,
);
type PreparedSources = (
    Manifest,
    VerifiedIdentity,
    crate::archive::Package,
    Option<tempfile::NamedTempFile>,
    ExecutableReceipt,
    VerifiedExecutableBytes,
);

fn source_snapshot_with_policy(root: &Path, id: &str, scan_source: bool) -> Result<SourceSnapshot> {
    let (bytes, digest) = crate::files::archive_snapshot(&root.join(format!("{id}.gamepkg")))?;
    let mut package = crate::archive::Package::open_snapshot(bytes, digest)?;
    let sources = if scan_source {
        CheckedSources::verify(&mut package)?
    } else {
        CheckedSources::verify_authenticated(&mut package)?
    };
    ensure!(
        sources.manifest().id == id,
        "installed native package ID changed"
    );
    Ok((sources, package, None))
}

fn source_snapshot(root: &Path, id: &str) -> Result<SourceSnapshot> {
    source_snapshot_with_policy(root, id, true)
}

pub(super) fn build(root: &Path, id: &str, optimized: bool) -> Result<()> {
    let _lock = crate::build::BuildChange::acquire(root, id)?;
    let (sources, package, _snapshot) = source_snapshot(root, id)?;
    let archive_digest = package.archive_digest()?;
    let identity = VerifiedIdentity {
        tree_identity: sources.identity().to_owned(),
        archive_digest: archive_digest.clone(),
    };
    let path = super::cache_path_for_identity(root, &identity, sources.manifest());
    let plan = plan(sources.manifest())?.with_optimized_runtime(optimized);
    let pipelines = if sources.manifest().has_native_graphics() {
        prepare_graphics(root, &sources, &package, &crate::settings::load()?)?
    } else {
        None
    };
    let artifact = if optimized {
        preparation::build_in_process_optimized(root, &sources, &plan, pipelines)?
    } else {
        preparation::build_in_process(root, &sources, &plan, pipelines)?
    };
    ensure!(
        crate::files::hash_archive(&root.join(format!("{id}.gamepkg")))? == archive_digest,
        "installed game changed during the build"
    );
    let receipt = serde_json::to_vec(artifact.receipt())?;
    let signature = key(root, true)?.sign(&receipt);
    let output = artifact.executable()?;
    fs::create_dir_all(path.parent().context("native cache directory")?)?;
    let bytes = crate::files::read_regular(&output, super::MAX_COMPATIBILITY_BINARY_BYTES, false)?;
    write(&path, &bytes)?;
    crate::integrity::record_build(&path, &bytes)?;
    let mut authenticated = signature.to_bytes().to_vec();
    authenticated.extend(receipt);
    write(&path.with_extension("receipt"), &authenticated)
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().context("native cache directory")?)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn receipt_policy_matches(
    receipt: &ExecutableReceipt,
    manifest: &Manifest,
    identity: &VerifiedIdentity,
    shader_preparation: &[String],
) -> Result<bool> {
    let pipeline_count = manifest
        .native_runtime
        .as_ref()
        .and_then(|c| c.graphics.as_ref())
        .map(|g| g.pipelines.len())
        .unwrap_or(usize::from(manifest.native_graphics.is_some()));
    Ok(receipt.format == preparation::RECEIPT_FORMAT
        && receipt.source.is_well_formed()
        && receipt.source.scanner_policy == crate::source::SCAN_POLICY
        && receipt.source.archive_digest == identity.archive_digest
        && receipt.source.tree_identity == identity.tree_identity
        && receipt.source.source_kit == identity.tree_identity
        && receipt.game.source_kit == identity.tree_identity
        && receipt.game.sdk == crate::port_host::build_identity()
        && receipt.game.policy == crate::build_policy::REVISION
        && receipt.plan == plan(manifest)?.with_optimized_runtime(receipt.plan.optimized_runtime())
        && receipt.bootstrap == Bootstrap::InProcess
        && receipt.game.shaders.len() == pipeline_count
        && shader_preparation.len() == usize::from(pipeline_count > 0)
        && receipt.shader_preparation.as_slice() == shader_preparation)
}

fn verified_executable(
    root: &Path,
    manifest: &Manifest,
    identity: &VerifiedIdentity,
    settings: Option<&crate::settings::Settings>,
) -> Result<(ExecutableReceipt, VerifiedExecutableBytes)> {
    let path = super::cache_path_for_identity(root, identity, manifest);
    let auth = crate::files::read_regular(&path.with_extension("receipt"), 2 * 1024 * 1024, false)
        .context("Build this game before playing")?;
    let (signature, json) = auth
        .split_at_checked(64)
        .context("invalid native build receipt")?;
    key(root, false)?
        .verifying_key()
        .verify(json, &Signature::from_slice(signature)?)?;
    let receipt: ExecutableReceipt = serde_json::from_slice(json).context(
        "native build receipt lacks a valid source attestation; rebuild from verified source",
    )?;
    ensure!(
        receipt.format == preparation::RECEIPT_FORMAT,
        "native build receipt is stale; rebuild from verified source"
    );
    let shader_preparation = if manifest.has_native_graphics() {
        let loaded;
        let settings = match settings {
            Some(settings) => settings,
            None => {
                loaded = crate::settings::load()?;
                &loaded
            }
        };
        vec![crate::shaders::native_preparation_identity(
            root,
            &identity.archive_digest,
            settings,
        )?]
    } else {
        Vec::new()
    };
    ensure!(
        receipt_policy_matches(&receipt, manifest, identity, &shader_preparation)?,
        "native build receipt is stale; rebuild from verified source"
    );
    let bytes = crate::files::read_regular(&path, super::MAX_COMPATIBILITY_BINARY_BYTES, false)?;
    let digest = crate::verify::digest(&bytes);
    ensure!(digest == receipt.binary, "native executable changed");
    let bytes = VerifiedExecutableBytes::from_digest(bytes, digest, &receipt)?;
    Ok((receipt, bytes))
}

fn prepared_authenticated(
    root: &Path,
    verified: InstalledVerified,
    settings: Option<&crate::settings::Settings>,
) -> Result<PreparedSources> {
    let InstalledVerified {
        manifest,
        identity,
        package,
        snapshot,
    } = verified;
    let (receipt, bytes) = verified_executable(root, &manifest, &identity, settings)?;
    Ok((manifest, identity, package, snapshot, receipt, bytes))
}

pub(super) fn ready_verified(
    root: &Path,
    manifest: &Manifest,
    identity: &VerifiedIdentity,
) -> bool {
    verified_executable(root, manifest, identity, None).is_ok()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn play_entry_authenticated(
    root: &Path,
    verified: InstalledVerified,
    supplied: &[PathBuf],
    settings: &crate::settings::Settings,
    graphics: crate::launch_options::LaunchArgs,
    split: SplitArgs,
    saved: Option<crate::launch_options::LaunchOptions>,
    smoke: bool,
) -> Result<()> {
    settings.validate()?;
    split.validate()?;
    let instances = split.instances();
    ensure!(
        !smoke || instances == 1,
        "split screen is not available for build checks"
    );
    ensure!(u64::from(instances) <= 8, "native session limit reached");
    let id = verified.manifest.id.clone();
    let build_lock = crate::build::BuildChange::read(root, &id)?;
    #[cfg(target_os = "linux")]
    let (manifest, identity, mut package, _snapshot, receipt, bytes) =
        prepared_authenticated(root, verified, Some(settings))?;
    #[cfg(not(target_os = "linux"))]
    let (manifest, _identity, _package, _snapshot, receipt, bytes) =
        prepared_authenticated(root, verified, Some(settings))?;
    super::require_compatibility(&manifest)?;
    let presentation = match crate::window_preferences::Session::open(
        root,
        &manifest.id,
        &manifest.creator_key,
    ) {
        Ok(session) => session.preferences.presentation(),
        Err(error) => {
            eprintln!(
                "GamePKG could not load saved window settings; using default presentation: {error:#}"
            );
            Default::default()
        }
    };
    let required_memory = manifest
        .limits
        .hard_memory_bytes
        .checked_mul(u64::from(instances))
        .ok_or_else(|| anyhow::anyhow!("split-screen memory requirement is too large"))?;
    ensure!(
        required_memory <= settings.memory_ceiling_mib * 1048576,
        "increase the memory ceiling in Settings to at least {} MiB for {} split-screen instance(s)",
        required_memory.div_ceil(1048576),
        instances
    );
    let roms = selected_roms(root, &manifest, supplied)?;
    let base_options = NativeLaunch {
        graphics,
        split,
        presentation,
        saved,
        visible: !smoke,
        mute_audio: settings.mute_audio || smoke,
        volume: settings.audio_volume,
    };
    let artifact = Artifact::from_verified_cache(manifest.clone(), receipt, bytes)?;
    #[cfg(target_os = "linux")]
    // Assets belong to every admitted native service game, independently of
    // its game-owned loop. Staging retains the verified source-kit identity.
    let assets = VerifiedAssets::stage(&mut package, &identity.tree_identity)?;
    #[cfg(target_os = "linux")]
    let game_data = if let Some(data) = &manifest.game_data {
        let path = crate::game_data::load(root, &manifest)?
            .context("select the required game-data folder in the library or use --game-data")?;
        crate::game_data::open_native_directories(data, &path)?
    } else {
        Vec::new()
    };
    #[cfg(target_os = "linux")]
    let save = manifest
        .permissions
        .save
        .then_some((root, manifest.native_save_quota()));
    let mut processes = Vec::with_capacity(usize::from(instances));
    for index in 0..instances {
        let mut options = base_options;
        options.split = if instances == 1 {
            split
        } else {
            SplitArgs::for_instance(instances, index)
        };
        let pane_roms = roms
            .iter()
            .map(|rom| rom.try_clone())
            .collect::<std::io::Result<Vec<_>>>()
            .context("duplicate ROM handles for split screen")?;
        #[cfg(target_os = "linux")]
        {
            let pane_data = game_data
                .iter()
                .map(|directory| directory.try_clone())
                .collect::<std::io::Result<Vec<_>>>()
                .context("duplicate game-data handles for split screen")?;
            processes.push(Process::start_in_process_with_data(
                &artifact,
                root,
                pane_roms,
                save,
                assets.as_ref(),
                pane_data,
                options,
            )?);
        }
        #[cfg(windows)]
        {
            processes.push(Process::start_windows(&artifact, root, pane_roms, options)?);
        }
    }
    drop(build_lock);
    let start = Instant::now();
    while !processes.is_empty() {
        let mut index = 0;
        while index < processes.len() {
            if let Some(code) = processes[index].poll()? {
                ensure!(
                    code == 0
                        && !smoke
                        && (!manifest.uses_service_runtime()
                            || processes[index].first_frame_presented()),
                    "native game (pane {}) exited before expected completion ({code}): {}",
                    index + 1,
                    processes[index].diagnostics()
                );
                processes.remove(index);
                continue;
            }
            if smoke && processes[index].first_frame_presented() {
                processes[index].stop()?;
                processes.remove(index);
                continue;
            }
            ensure!(
                processes[index].first_frame_presented()
                    || start.elapsed() < Duration::from_secs(60),
                "native game (pane {}) failed to present: {}",
                index + 1,
                processes[index].diagnostics()
            );
            index += 1;
        }
        if processes.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

fn selected_roms(root: &Path, manifest: &Manifest, supplied: &[PathBuf]) -> Result<Vec<fs::File>> {
    let remembered;
    let paths = if supplied.is_empty() {
        remembered = crate::rom_selections::load(root, manifest)?
            .into_iter()
            .filter(|path| !path.trim().is_empty())
            .map(PathBuf::from)
            .collect::<Vec<_>>();
        &remembered
    } else {
        supplied
    };
    ensure!(
        paths.len() == manifest.required_rom_count(),
        "select the required ROM in the library or supply it with --rom"
    );
    paths
        .iter()
        .enumerate()
        .map(|(index, path)| {
            let file = crate::files::open_regular(path, crate::files::MAX_NATIVE_ROM_BYTES, true)
                .with_context(|| format!("unable to open selected ROM {}", index + 1))?;
            ensure!(
                file.metadata()?.len() != 0,
                "selected ROM {} is empty",
                index + 1
            );
            Ok(file)
        })
        .collect()
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    use super::*;
    use crate::native::cache_path_for_identity;
    use crate::port_host::{
        admission::{ObjectHash, Receipt},
        preparation::SourceAttestation,
    };

    type ReceiptMutation = (&'static str, Box<dyn Fn(&mut ExecutableReceipt)>);

    fn install_minimal(root: &Path, id: &str, source: &str) {
        install_recipe(root, id, source, "native_services = true\n");
    }

    fn install_tick_service(root: &Path, id: &str, source: &str) {
        install_recipe(
            root,
            id,
            source,
            "native_services = true\nnative_service_entry = \"game_tick\"\n",
        );
    }

    fn install_recipe(root: &Path, id: &str, source: &str, profile: &str) {
        let recipe = root.join("recipe");
        fs::create_dir_all(recipe.join("source/src")).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/minimal");
        for file in [
            "CREDITS.md",
            "LICENSE",
            "NOTICE",
            "thumbnail.png",
            "source/Cargo.toml",
            "source/Cargo.lock",
        ] {
            fs::copy(fixture.join(file), recipe.join(file)).unwrap();
        }
        let manifest =
            include_str!("../../examples/minimal/manifest.toml").replace("com.gamepkg.minimal", id);
        fs::write(recipe.join("manifest.toml"), format!("{profile}{manifest}")).unwrap();
        fs::write(recipe.join("source/src/lib.rs"), source).unwrap();
        let package = root.join(format!("{id}.fixture.gamepkg"));
        crate::pack::pack(&recipe, &package, &[97; 32]).unwrap();
        crate::registry::install(root, &package, true).unwrap();
    }

    fn fake_receipt(
        manifest: &Manifest,
        identity: &VerifiedIdentity,
        binary: &[u8],
    ) -> ExecutableReceipt {
        ExecutableReceipt {
            format: preparation::RECEIPT_FORMAT,
            game: Receipt {
                policy: crate::build_policy::REVISION.into(),
                sdk: crate::port_host::build_identity().to_string(),
                source_kit: identity.tree_identity.clone(),
                compiler: "ab".repeat(32),
                auditor: "cd".repeat(32),
                target: "x86_64-unknown-linux-gnu".into(),
                shaders: Vec::new(),
                objects: vec![ObjectHash {
                    name: "game-0000.o".into(),
                    sha256: "ef".repeat(32),
                }],
            },
            plan: plan(manifest).unwrap(),
            cpu: "portable".into(),
            toolchain: "00".repeat(32),
            arguments: preparation::strings(&plan(manifest).unwrap().arguments()),
            optimized_arguments: preparation::strings(
                &preparation::optimized_arguments(&plan(manifest).unwrap()).unwrap(),
            ),
            link_arguments: preparation::strings(
                &preparation::link_arguments(&plan(manifest).unwrap()).unwrap(),
            ),
            strip_arguments: preparation::FINAL_STRIP_ARGUMENTS
                .iter()
                .map(|argument| (*argument).into())
                .collect(),
            runtime: "11".repeat(32),
            shader_preparation: Vec::new(),
            binary: crate::verify::digest(binary),
            source: SourceAttestation {
                scanner_policy: crate::source::SCAN_POLICY.into(),
                archive_digest: identity.archive_digest.clone(),
                tree_identity: identity.tree_identity.clone(),
                source_kit: identity.tree_identity.clone(),
            },
            bootstrap: Bootstrap::InProcess,
            raw_objects: vec![ObjectHash {
                name: "game-0000.o".into(),
                sha256: "ef".repeat(32),
            }],
            optimized_objects: vec![ObjectHash {
                name: "game-0000.o".into(),
                sha256: "ab".repeat(32),
            }],
            object_normalization: Default::default(),
        }
    }

    fn write_signed_receipt(root: &Path, path: &Path, json: &[u8]) {
        let signature = key(root, true).unwrap().sign(json);
        let mut authenticated = signature.to_bytes().to_vec();
        authenticated.extend(json);
        write(path, &authenticated).unwrap();
    }

    fn stage_fake_build(root: &Path, id: &str) -> (Manifest, VerifiedIdentity, PathBuf, Vec<u8>) {
        stage_fake_build_with(
            root,
            id,
            "pub fn game_main() {}",
            b"signed native fixture".to_vec(),
            false,
        )
    }

    fn stage_fake_build_with(
        root: &Path,
        id: &str,
        source: &str,
        binary: Vec<u8>,
        tick_service: bool,
    ) -> (Manifest, VerifiedIdentity, PathBuf, Vec<u8>) {
        if tick_service {
            install_tick_service(root, id, source);
        } else {
            install_minimal(root, id, source);
        }
        let (sources, package, _snapshot) = source_snapshot_with_policy(root, id, false).unwrap();
        let manifest = sources.manifest().clone();
        let identity = VerifiedIdentity {
            tree_identity: sources.identity().into(),
            archive_digest: package.archive_digest().unwrap(),
        };
        let receipt = fake_receipt(&manifest, &identity, &binary);
        let path = cache_path_for_identity(root, &identity, &manifest);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        write(&path, &binary).unwrap();
        write_signed_receipt(
            root,
            &path.with_extension("receipt"),
            &serde_json::to_vec(&receipt).unwrap(),
        );
        crate::source::scan_probe::reset();
        (manifest, identity, path, binary)
    }

    #[test]
    fn launch_preparation_authenticates_without_repeating_source_admission() {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("library");
        let id = "com.gamepkg.launch-attestation";
        let (_manifest, identity, _path, _binary) = stage_fake_build(root, id);
        let verified = crate::registry::installed_authenticated(root, id).unwrap();
        let (_, _, _, _, receipt, _) = prepared_authenticated(root, verified, None).unwrap();
        assert_eq!(crate::source::scan_probe::count(), 0);
        assert_eq!(receipt.source.archive_digest, identity.archive_digest);
        assert_eq!(receipt.source.tree_identity, identity.tree_identity);
        assert_eq!(receipt.source.source_kit, identity.tree_identity);
    }

    #[test]
    fn correctly_attested_package_prepares_without_source_scan() {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("library");
        let id = "com.gamepkg.attested-launch";
        let executable = fs::read("/bin/true").unwrap();
        let (_manifest, identity, _path, _binary) = stage_fake_build_with(
            root,
            id,
            "pub fn game_tick(_: u32, state: u64) -> u64 { state }",
            executable,
            true,
        );
        let settings = crate::settings::Settings {
            memory_ceiling_mib: 512,
            mute_audio: true,
            ..Default::default()
        };
        crate::source::scan_probe::reset();
        let verified = crate::registry::installed_authenticated(root, id).unwrap();
        let (_, _, _, _, receipt, _) =
            prepared_authenticated(root, verified, Some(&settings)).unwrap();
        assert_eq!(crate::source::scan_probe::count(), 0);
        assert_eq!(receipt.source.archive_digest, identity.archive_digest);
        assert_eq!(receipt.source.tree_identity, identity.tree_identity);
        assert_eq!(receipt.source.source_kit, identity.tree_identity);
    }

    #[test]
    fn play_entry_never_scans_source_during_launch_preparation() {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("library");
        let id = "com.gamepkg.play-no-scan";
        install_minimal(root, id, "pub fn game_main() {}");
        let settings = crate::settings::Settings {
            memory_ceiling_mib: 512,
            mute_audio: true,
            ..Default::default()
        };
        crate::source::scan_probe::reset();
        let verified = crate::registry::installed_authenticated(root, id).unwrap();
        assert!(play_entry_authenticated(
            root,
            verified,
            &[],
            &settings,
            Default::default(),
            Default::default(),
            None,
            true
        )
        .is_err());
        assert_eq!(crate::source::scan_probe::count(), 0);
    }

    #[test]
    fn split_screen_checks_the_multiplied_memory_ceiling_before_launch() {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("library");
        let id = "com.gamepkg.play-split-memory";
        stage_fake_build(root, id);
        let settings = crate::settings::Settings {
            memory_ceiling_mib: 32,
            mute_audio: true,
            ..Default::default()
        };
        let error = play_entry_authenticated(
            root,
            crate::registry::installed_authenticated(root, id).unwrap(),
            &[],
            &settings,
            Default::default(),
            SplitArgs::for_supervisor(4),
            None,
            false,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("increase the memory ceiling"));
        assert!(error.contains("4 split-screen instance(s)"));
    }

    #[test]
    fn build_admission_still_runs_the_authoritative_source_scan() {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("library");
        let id = "com.gamepkg.build-admission";
        install_minimal(root, id, "pub fn game_main() {}");
        crate::source::scan_probe::reset();
        let (bytes, digest) =
            crate::files::archive_snapshot(&root.join(format!("{id}.gamepkg"))).unwrap();
        let mut package = crate::archive::Package::open_snapshot(bytes, digest).unwrap();
        CheckedSources::verify(&mut package).unwrap();
        assert_eq!(crate::source::scan_probe::count(), 1);
    }

    #[test]
    fn modified_signed_source_fails_before_native_launch() {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("library");
        let id = "com.gamepkg.source-tamper";
        let (_manifest, _identity, _path, _binary) = stage_fake_build(root, id);

        // A fresh signed package with different admitted source but the same ID
        // must not inherit the old receipt's attestation.
        let other = temp.path().join("other-library");
        install_minimal(&other, id, "pub fn game_main() { let _ = 1; }");
        let changed = fs::read(other.join(format!("{id}.gamepkg"))).unwrap();
        write(&root.join(format!("{id}.gamepkg")), &changed).unwrap();
        let verified = crate::registry::installed_authenticated(root, id).unwrap();
        assert!(prepared_authenticated(root, verified, None).is_err());
    }

    #[test]
    fn receipt_from_another_package_fails_before_native_launch() {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("library");
        let source_id = "com.gamepkg.receipt-source";
        let target_id = "com.gamepkg.receipt-target";
        let (_, _, source_path, _) = stage_fake_build(root, source_id);
        let (_, _, target_path, _) = stage_fake_build(root, target_id);

        let receipt = fs::read(source_path.with_extension("receipt")).unwrap();
        write(&target_path.with_extension("receipt"), &receipt).unwrap();
        let verified = crate::registry::installed_authenticated(root, target_id).unwrap();
        let error = match prepared_authenticated(root, verified, None) {
            Ok(_) => panic!("receipt from another package was accepted"),
            Err(error) => error.to_string(),
        };
        assert!(error.contains("rebuild from verified source"), "{error}");
    }

    #[test]
    fn stale_tampered_and_older_receipts_fail_closed() {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("library");
        let id = "com.gamepkg.receipt-tamper";
        let (manifest, identity, path, binary) = stage_fake_build(root, id);
        let receipt_path = path.with_extension("receipt");
        let original = serde_json::to_vec(&fake_receipt(&manifest, &identity, &binary)).unwrap();
        verified_executable(root, &manifest, &identity, None).unwrap();

        let other = VerifiedIdentity {
            tree_identity: "aa".repeat(32),
            archive_digest: "bb".repeat(32),
        };
        let mutations: Vec<ReceiptMutation> = vec![
            (
                "stale scanner policy",
                Box::new(|r| r.source.scanner_policy = "v0".into()),
            ),
            (
                "previous scanner policy",
                Box::new(|r| r.source.scanner_policy = "gamepkg-source-scan-v1".into()),
            ),
            ("stale receipt format", Box::new(|r| r.format = 1)),
            ("stale SDK", Box::new(|r| r.game.sdk = "stale".into())),
            (
                "stale build policy",
                Box::new(|r| r.game.policy = "stale".into()),
            ),
            (
                "receipt from another package",
                Box::new(move |r| {
                    r.source.archive_digest = other.archive_digest.clone();
                    r.source.tree_identity = other.tree_identity.clone();
                    r.source.source_kit = other.tree_identity.clone();
                    r.game.source_kit = other.tree_identity.clone();
                }),
            ),
            (
                "unknown sampler-free bootstrap",
                Box::new(|r| r.bootstrap = Bootstrap::HistoricalPipe),
            ),
        ];
        for (label, mutate) in mutations {
            let mut altered = fake_receipt(&manifest, &identity, &binary);
            mutate(&mut altered);
            write_signed_receipt(root, &receipt_path, &serde_json::to_vec(&altered).unwrap());
            assert!(
                verified_executable(root, &manifest, &identity, None).is_err(),
                "{label} was accepted"
            );
        }

        // Receipts predating the source attestation or the optimized pass must
        // not deserialize.
        let original_json: serde_json::Value = serde_json::from_slice(&original).unwrap();
        for field in ["source", "optimized_arguments", "optimized_objects"] {
            let mut old = original_json.clone();
            old.as_object_mut().unwrap().remove(field);
            let old_json = serde_json::to_vec(&old).unwrap();
            write_signed_receipt(root, &receipt_path, &old_json);
            let error = verified_executable(root, &manifest, &identity, None)
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("rebuild from verified source"),
                "{field}: {error}"
            );
        }

        // A modified receipt must fail its signature check.
        write_signed_receipt(root, &receipt_path, &original);
        let mut tampered =
            crate::files::read_regular(&receipt_path, 2 * 1024 * 1024, false).unwrap();
        tampered[100] ^= 1;
        write(&receipt_path, &tampered).unwrap();
        assert!(verified_executable(root, &manifest, &identity, None).is_err());

        // The native executable hash remains a hard binding.
        write_signed_receipt(root, &receipt_path, &original);
        write(&path, b"changed executable").unwrap();
        let error = verified_executable(root, &manifest, &identity, None)
            .unwrap_err()
            .to_string();
        assert!(error.contains("native executable changed"), "{error}");
        write(&path, &binary).unwrap();
    }

    #[test]
    fn modified_installed_package_fails_before_native_launch() {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("library");
        let id = "com.gamepkg.package-tamper";
        let (_manifest, _identity, _path, _binary) = stage_fake_build(root, id);
        let package = root.join(format!("{id}.gamepkg"));
        let mut bytes = fs::read(&package).unwrap();
        bytes.push(0);
        write(&package, &bytes).unwrap();
        let verified = crate::registry::installed_authenticated(root, id).unwrap();
        assert!(prepared_authenticated(root, verified, None).is_err());
    }

    #[test]
    fn native_configuration_receipt_rejects_changed_memory_or_workers() {
        let mut manifest = crate::native_config::tests::fixture();
        let identity = VerifiedIdentity {
            tree_identity: "aa".repeat(32),
            archive_digest: "bb".repeat(32),
        };
        let mut receipt = fake_receipt(&manifest, &identity, b"fixture");
        receipt.game.shaders = vec!["aa".repeat(32), "bb".repeat(32)];
        receipt.shader_preparation = vec!["cc".repeat(32)];
        let preparation = receipt.shader_preparation.clone();
        assert!(receipt_policy_matches(&receipt, &manifest, &identity, &preparation).unwrap());
        let mut incomplete = receipt.clone();
        incomplete.game.shaders.pop();
        assert!(!receipt_policy_matches(&incomplete, &manifest, &identity, &preparation).unwrap());
        manifest.native_runtime.as_mut().unwrap().workers = vec!["different_worker".into()];
        assert!(!receipt_policy_matches(&receipt, &manifest, &identity, &preparation).unwrap());
        manifest.native_runtime.as_mut().unwrap().workers = vec!["reviewed_worker".into()];
        manifest
            .native_runtime
            .as_mut()
            .unwrap()
            .memory
            .as_mut()
            .unwrap()
            .regions
            .reverse();
        assert!(!receipt_policy_matches(&receipt, &manifest, &identity, &preparation).unwrap());
    }

    #[test]
    #[ignore = "builds signed native source and runs real confined RAM/workers/multiple Vulkan pipelines"]
    fn signed_native_configuration_build_and_play() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("library");
        let recipe = temp.path().join("recipe");
        fs::create_dir_all(recipe.join("source/src")).unwrap();
        fs::create_dir(recipe.join("shaders")).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/minimal");
        for file in [
            "CREDITS.md",
            "LICENSE",
            "NOTICE",
            "thumbnail.png",
            "source/Cargo.toml",
            "source/Cargo.lock",
        ] {
            fs::copy(fixture.join(file), recipe.join(file)).unwrap();
        }
        let mut manifest = crate::native_config::tests::fixture();
        manifest.id = "com.gamepkg.native-configuration-test".into();
        manifest
            .native_runtime
            .as_mut()
            .unwrap()
            .graphics
            .as_mut()
            .unwrap()
            .pipelines[1]
            .depth_write = false;
        fs::write(
            recipe.join("manifest.toml"),
            toml::to_string(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(
            recipe.join("shaders/scene.slang"),
            include_bytes!("../../tests/fixtures/windows_native_indexed.slang"),
        )
        .unwrap();
        let game = include_str!("../../tests/fixtures/windows_native_indexed.rs")
            .replace(
                "let _ = show();",
                "if configuration_probe().is_ok() { let _ = show(); }",
            )
            .replace("pipeline: 0,", "pipeline: 1,");
        fs::write(
            recipe.join("source/src/lib.rs"),
            format!(
                "{}\n{}",
                include_str!("../../tests/fixtures/native_configuration_probe.rs"),
                game
            ),
        )
        .unwrap();
        let package = temp.path().join("fixture.gamepkg");
        crate::pack::pack(&recipe, &package, &[96; 32]).unwrap();
        crate::registry::install(&root, &package, true).unwrap();
        crate::source::scan_probe::reset();
        crate::native::compile(&root, &manifest.id).unwrap();
        assert!(crate::source::scan_probe::count() > 0);
        let settings = crate::settings::Settings {
            memory_ceiling_mib: 512,
            mute_audio: true,
            ..Default::default()
        };
        let verified = crate::registry::installed_authenticated(&root, &manifest.id).unwrap();
        let (_, _, _, _, receipt, _) =
            prepared_authenticated(&root, verified, Some(&settings)).unwrap();
        assert_eq!(
            serde_json::to_value(&receipt.plan).unwrap()["memory_regions"],
            serde_json::json!([65536, 131072])
        );
        assert_eq!(
            serde_json::to_value(&receipt.plan).unwrap()["tasks"],
            serde_json::json!(["reviewed_worker"])
        );
        assert_eq!(receipt.game.shaders.len(), 2);
        assert_ne!(receipt.game.shaders[0], receipt.game.shaders[1]);
        assert_eq!(receipt.shader_preparation.len(), 1);
        if let Some(directory) = std::env::var_os("GAMEPKG_CONFIGURATION_EVIDENCE") {
            let directory = PathBuf::from(directory);
            fs::create_dir_all(&directory).unwrap();
            fs::write(
                directory.join("receipt.json"),
                serde_json::to_vec_pretty(&receipt).unwrap(),
            )
            .unwrap();
            fs::write(
                directory.join("manifest.toml"),
                toml::to_string(&manifest).unwrap(),
            )
            .unwrap();
            fs::write(
                directory.join("sdk.txt"),
                crate::port_host::build_identity(),
            )
            .unwrap();
        }
        let verified = crate::registry::installed_authenticated(&root, &manifest.id).unwrap();
        play_entry_authenticated(
            &root,
            verified,
            &[],
            &settings,
            Default::default(),
            Default::default(),
            None,
            true,
        )
        .unwrap();
        println!("PASS signed normal Build/Play: exact RAM windows, commit/write/read, worker spawn/join result 42, two distinct verified pipelines, actual confined Vulkan presentation");
    }

    #[test]
    #[ignore = "builds and runs a signed game via the confined Linux desktop launcher"]
    fn signed_game_reads_only_the_declared_installation_directories() {
        let temp = tempfile::tempdir().unwrap();
        let root = &temp.path().join("library");
        let recipe = temp.path().join("recipe");
        fs::create_dir_all(recipe.join("source/src")).unwrap();
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/minimal");
        for file in [
            "CREDITS.md",
            "LICENSE",
            "NOTICE",
            "thumbnail.png",
            "source/Cargo.toml",
            "source/Cargo.lock",
        ] {
            fs::copy(fixture.join(file), recipe.join(file)).unwrap();
        }
        let original = include_str!("../../examples/minimal/manifest.toml")
            .replace("com.gamepkg.minimal", "com.gamepkg.game-data-test")
            .replace(
                "hard_memory_bytes = 16777216",
                "hard_memory_bytes = 536870912",
            );
        fs::write(
            recipe.join("manifest.toml"),
            format!(
                r#"native_services = true
{original}
[game_data]
title = "Fixture installation"
[[game_data.layouts]]
directories = ["packages", "data"]
paths = ["data/start.cfg", "packages/picture"]
min_bytes = 1
"#
            ),
        )
        .unwrap();
        fs::write(
            recipe.join("source/src/lib.rs"),
            r#"pub fn game_main() {
    let grants = match gamepkg::grants() { Ok(v) => v, Err(_) => return };
    if grants.len() != 2 || grants[0].kind != 6 || grants[1].kind != 6 { return; }
    for (index, name, expected) in [(0, "picture", b"package"), (1, "start.cfg", b"startup")] {
        let root = grants[index].id;
        if gamepkg::file_exists(root, "private") != Ok(false) { return; }
        if gamepkg::file_open(root, true, name) != Err(-4) { return; }
        let file = match gamepkg::file_open(root, false, name) { Ok(v) => v, Err(_) => return };
        let mut bytes = [0u8;7];
        if gamepkg::file_read(file, 0, &mut bytes) != Ok(7) || &bytes != expected { return; }
        if gamepkg::file_close(file) != Ok(()) { return; }
    }
    if gamepkg::present(0x295277ff, &[]).is_err() { return; }
    loop {
        let (now, generation) = match gamepkg::monotonic() {
            Ok(value) => value, Err(_) => return,
        };
        if gamepkg::wait_until(now.saturating_add(10000000), generation).is_err() { return; }
    }
}"#,
        )
        .unwrap();

        let path = temp.path().join("fixture.gamepkg");
        crate::pack::pack(&recipe, &path, &[97; 32]).unwrap();
        let manifest = crate::registry::install(root, &path, true).unwrap();
        crate::source::scan_probe::reset();
        crate::native::compile(root, &manifest.id).unwrap();
        assert!(
            crate::source::scan_probe::count() > 0,
            "admitted build did not scan guest source"
        );
        let settings = crate::settings::Settings {
            memory_ceiling_mib: 512,
            mute_audio: true,
            ..Default::default()
        };
        let play = || {
            play_entry_authenticated(
                root,
                crate::registry::installed_authenticated(root, &manifest.id).unwrap(),
                &[],
                &settings,
                Default::default(),
                Default::default(),
                None,
                true,
            )
        };
        crate::source::scan_probe::reset();
        assert!(play()
            .unwrap_err()
            .to_string()
            .contains("select the required game-data folder"));
        assert_eq!(crate::source::scan_probe::count(), 0);
        let installation = temp.path().join("installation");
        fs::create_dir_all(installation.join("packages")).unwrap();
        fs::create_dir(installation.join("data")).unwrap();
        fs::write(installation.join("packages/picture"), b"package").unwrap();
        fs::write(installation.join("data/start.cfg"), b"startup").unwrap();
        fs::write(installation.join("private"), b"outside").unwrap();
        crate::game_data::remember(root, &manifest, &installation).unwrap();
        crate::source::scan_probe::reset();
        play().unwrap();
        assert_eq!(crate::source::scan_probe::count(), 0);
        assert_eq!(
            fs::read(installation.join("data/start.cfg")).unwrap(),
            b"startup"
        );
    }
}
