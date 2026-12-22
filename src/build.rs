//! Offline locked Cargo builds with host-supplied bindings and no native fallback.
use crate::{
    manifest::Manifest,
    registry::{self, VerifiedIdentity},
    verify::digest,
};
use anyhow::{bail, Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// 0.4.0 supports native game_main ports only. Keep legacy package parsing
/// available so installed libraries can report migration requirements.
pub(crate) const fn tick_runtime_supported() -> bool {
    false
}
pub(crate) fn require_tick_runtime() -> Result<()> {
    anyhow::ensure!(
        tick_runtime_supported(),
        "Tick/Wasm support was retired in 0.4.0; migrate to native game_main services"
    );
    Ok(())
}

pub(crate) struct BuildChange(fs::File);
impl BuildChange {
    pub(crate) fn acquire(root: &Path, id: &str) -> Result<Self> {
        Self::lock(root, id, false)
    }
    pub(crate) fn read(root: &Path, id: &str) -> Result<Self> {
        Self::lock(root, id, true)
    }
    fn lock(root: &Path, id: &str, shared: bool) -> Result<Self> {
        let directory = root.join("build-locks");
        if directory
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink() || !m.is_dir())
        {
            bail!("build lock folder must be a real directory");
        }
        fs::create_dir_all(&directory)?;
        let path = directory.join(format!("{}.lock", digest(id.as_bytes())));
        if path
            .symlink_metadata()
            .is_ok_and(|m| !m.is_file() || m.file_type().is_symlink())
        {
            bail!("build lock must be a regular file");
        }
        let mut options = fs::OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let file = options.open(path)?;
        (if shared {
            file.try_lock_shared()
        } else {
            file.try_lock()
        })
        .map_err(|e| anyhow::anyhow!("another build or game load is active: {e}"))?;
        Ok(Self(file))
    }
}
impl Drop for BuildChange {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
pub(crate) fn cache_path_for_digest(root: &Path, archive_digest: &str) -> PathBuf {
    root.join("builds").join(archive_digest).join("game.wasm")
}
pub fn cache_path(root: &Path, id: &str) -> Result<PathBuf> {
    let verified = registry::installed_verified(root, id)?;
    Ok(cache_path_for_digest(
        root,
        &verified.identity.archive_digest,
    ))
}
pub(crate) fn is_built_verified(
    _root: &Path,
    _manifest: &Manifest,
    _identity: &VerifiedIdentity,
) -> Result<bool> {
    Ok(false)
}
pub fn is_built(root: &Path, id: &str) -> Result<bool> {
    let verified = registry::installed_verified(root, id)?;
    is_built_verified(root, &verified.manifest, &verified.identity)
}
pub(crate) fn artifact_has_tick(bytes: &[u8]) -> bool {
    if bytes.len() > 32 * 1024 * 1024 {
        return false;
    }
    let core = bytes.starts_with(b"\0asm\x01\0\0\0");
    let component = bytes.starts_with(b"\0asm\x0d\0\x01\0");
    if !core && !component {
        return false;
    }
    let Ok(types) = wasmparser::Validator::new().validate_all(bytes) else {
        return false;
    };
    let mut depth: u32 = 0;
    let mut found = false;
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        match payload {
            Ok(
                wasmparser::Payload::ModuleSection { .. }
                | wasmparser::Payload::ComponentSection { .. },
            ) => depth += 1,
            Ok(wasmparser::Payload::End(_)) => {
                depth = depth.saturating_sub(1);
            }
            Ok(wasmparser::Payload::ExportSection(exports)) if core && depth == 0 => {
                found |= exports.into_iter().any(|export| {
                    export.is_ok_and(|export| {
                        export.name == "gamepkg_tick"
                            && export.kind == wasmparser::ExternalKind::Func
                            && {
                                let function = types[types.as_ref().core_function_at(export.index)]
                                    .unwrap_func();
                                function.params()
                                    == [wasmparser::ValType::I32, wasmparser::ValType::I64]
                                    && function.results() == [wasmparser::ValType::I64]
                            }
                    })
                });
            }
            Ok(wasmparser::Payload::ComponentExportSection(exports)) if component && depth == 0 => {
                found |= exports.into_iter().any(|export| {
                    export.is_ok_and(|export| {
                        export.name.0 == "tick"
                            && export.kind == wasmparser::ComponentExternalKind::Func
                            && {
                                use wasmparser::{
                                    component_types::ComponentValType, PrimitiveValType,
                                };
                                let function =
                                    &types[types.as_ref().component_function_at(export.index)];
                                function.params.len() == 2
                                    && matches!(
                                        function.params[0].1,
                                        ComponentValType::Primitive(PrimitiveValType::U32)
                                    )
                                    && matches!(
                                        function.params[1].1,
                                        ComponentValType::Primitive(PrimitiveValType::U64)
                                    )
                                    && matches!(
                                        function.result,
                                        Some(ComponentValType::Primitive(PrimitiveValType::U64))
                                    )
                            }
                    })
                });
            }
            Err(_) => return false,
            _ => (),
        }
    }
    found
}
// Legacy cache metadata remains readable, but there is no executable tick compiler.
pub fn compile(_root: &Path, _id: &str) -> Result<()> {
    require_tick_runtime()
}
pub(crate) fn compile_for_repair(
    _root: &Path,
    _id: &str,
    _guard: &crate::registry::LibraryChange,
) -> Result<()> {
    require_tick_runtime()
}
pub(crate) fn compile_with_settings(
    _root: &Path,
    _id: &str,
    _settings: &crate::settings::Settings,
) -> Result<()> {
    require_tick_runtime()
}
pub fn package(directory: &Path, output: &Path, seed: &[u8; 32]) -> Result<()> {
    package_target(directory, output, seed, true)
}
pub fn package_target(
    directory: &Path,
    output: &Path,
    seed: &[u8; 32],
    native: bool,
) -> Result<()> {
    if !native {
        require_tick_runtime()?;
    }
    let root = fs::canonicalize(directory)?;
    let parent = fs::canonicalize(
        output
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    if parent.starts_with(&root) {
        bail!("output must be outside package directory");
    }
    let output = parent.join(
        output
            .file_name()
            .context("output must name a package file")?,
    );
    match fs::symlink_metadata(&output) {
        Ok(_) => bail!("output package already exists"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let stage = tempfile::tempdir()?;
    let candidate = stage.path().join("candidate.gamepkg");
    crate::pack::pack(directory, &candidate, seed)?;
    let library = stage.path().join("library");
    let manifest = crate::registry::install(&library, &candidate, true)?;
    if native {
        crate::native::compile(&library, &manifest.id)?;
    } else {
        compile(&library, &manifest.id)?;
    }
    let mut published = tempfile::NamedTempFile::new_in(&parent)?;
    std::io::copy(&mut fs::File::open(&candidate)?, &mut published)?;
    published.as_file().sync_all()?;
    published
        .persist_noclobber(output)
        .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::artifact_has_tick;

    #[test]
    fn tick_build_and_runtime_are_retired() {
        let root = tempfile::tempdir().unwrap();
        let error = super::compile(root.path(), "legacy").unwrap_err();
        assert!(error.to_string().contains("retired in 0.4.0"));
        assert!(super::compile_with_settings(
            root.path(),
            "legacy",
            &crate::settings::Settings::default()
        )
        .is_err());
        let manifest = crate::manifest::Manifest::parse(include_bytes!(
            "../tests/fixtures/legacy-minimal/manifest.toml"
        ))
        .unwrap();
        assert!(!crate::native::play_supported(&manifest));
        assert!(!crate::port_host::wasm::supported(&manifest));
        assert!(
            crate::web_export::export(root.path(), "legacy", &root.path().join("web")).is_err()
        );
    }
    #[test]
    fn game_build_locks_are_exclusive_and_release_on_drop() {
        let root = tempfile::tempdir().unwrap();
        let first = super::BuildChange::acquire(root.path(), "one").unwrap();
        assert!(super::BuildChange::acquire(root.path(), "one").is_err());
        let other = super::BuildChange::acquire(root.path(), "two").unwrap();
        drop(other);
        drop(first);
        let reader = super::BuildChange::read(root.path(), "one").unwrap();
        let second_reader = super::BuildChange::read(root.path(), "one").unwrap();
        assert!(super::BuildChange::acquire(root.path(), "one").is_err());
        drop(reader);
        drop(second_reader);
        super::BuildChange::acquire(root.path(), "one").unwrap();
    }
    #[test]
    fn readiness_requires_a_valid_root_tick_export() {
        assert!(!artifact_has_tick(&wat::parse_str("(module)").unwrap()));
        assert!(artifact_has_tick(&wat::parse_str("(module (func (export \"gamepkg_tick\") (param i32 i64) (result i64) local.get 1))").unwrap()));
        assert!(!artifact_has_tick(
            &wat::parse_str("(module (memory (export \"gamepkg_tick\") 1))").unwrap()
        ));
        assert!(!artifact_has_tick(
            &wat::parse_str("(component (core module (func (export \"gamepkg_tick\"))))").unwrap()
        ));
        assert!(!artifact_has_tick(
            &wat::parse_str("(module (func (export \"gamepkg_tick\")))").unwrap()
        ));
        assert!(!artifact_has_tick(b"\0asm\x01\0\0\0broken"));
    }
}
