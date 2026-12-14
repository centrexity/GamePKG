//! GamePKG-owned native service builds and separately isolated game processes.
use anyhow::Context;
use anyhow::{bail, ensure, Result};
use std::path::{Path, PathBuf};
pub(crate) const MAX_COMPATIBILITY_BINARY_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) fn cpu_identity() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        #[cfg(all(windows, any(target_arch = "x86_64", target_arch = "x86")))]
        {
            #[cfg(target_arch = "x86")]
            use std::arch::x86::{__cpuid, __cpuid_count};
            #[cfg(target_arch = "x86_64")]
            use std::arch::x86_64::{__cpuid, __cpuid_count};
            let mut identity = Vec::new();
            // Exclude the per-core APIC ID; include model, features, brand and
            // OS vector-state support so native artifacts cannot cross CPUs.
            // Rust 1.89 requires unsafe CPUID calls; newer toolchains make
            // these same intrinsics safe. Keep compatibility with our MSRV.
            #[allow(unused_unsafe)]
            unsafe {
                let max = __cpuid(0).eax;
                let extended = __cpuid(0x80000000).eax;
                for leaf in [0, 1, 7, 0x80000001, 0x80000002, 0x80000003, 0x80000004] {
                    if (leaf < 0x80000000 && leaf > max) || (leaf >= 0x80000000 && leaf > extended)
                    {
                        continue;
                    }
                    let mut registers = __cpuid_count(leaf, 0);
                    if leaf == 1 {
                        registers.ebx &= 0x00ff_ffff;
                    }
                    for value in [registers.eax, registers.ebx, registers.ecx, registers.edx] {
                        identity.extend_from_slice(&value.to_le_bytes());
                    }
                }
            }
            identity.extend_from_slice(&[
                std::is_x86_feature_detected!("avx") as u8,
                std::is_x86_feature_detected!("avx2") as u8,
                std::is_x86_feature_detected!("avx512f") as u8,
            ]);
            crate::verify::digest(&identity)[..16].to_owned()
        }
        #[cfg(not(all(windows, any(target_arch = "x86_64", target_arch = "x86"))))]
        {
            use std::io::Read;
            let mut text = String::new();
            if let Ok(file) = std::fs::File::open("/proc/cpuinfo") {
                let _ = file.take(1024 * 1024).read_to_string(&mut text);
            }
            let selected = text
                .lines()
                .filter(|line| {
                    line.starts_with("flags")
                        || line.starts_with("Features")
                        || line.starts_with("model name")
                        || line.starts_with("CPU architecture")
                })
                .take(4)
                .collect::<Vec<_>>()
                .join("\n");
            crate::verify::digest(selected.as_bytes())[..16].to_owned()
        }
    })
}
/// Compare relocated app entries before packaging; this is cache compatibility,
/// not a signature or proof of the publisher's identity.
pub fn build_identity() -> serde_json::Value {
    let mut identity = serde_json::json!({
        "schema": 1,
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "architecture": std::env::consts::ARCH,
        "native_sdk": sdk_identity(),
    });
    if let Some(pin) = option_env!("GAMEPKG_NATIVE_SDK_PIN") {
        identity["native_services_source"] = pin.into();
    }
    identity
}
fn sdk_identity() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(b"shared-port-services\0");
        hash.update(crate::port_host::build_identity().as_bytes());
        hash.update(
            concat!(
                include_str!("../build_policy.rs"),
                include_str!("../source.rs"),
                include_str!("../dependencies.rs"),
                include_str!("../guest_helpers.rs.txt"),
                include_str!("../network_guest.rs.txt")
            )
            .as_bytes(),
        );
        #[cfg(windows)]
        {
            hash.update(include_str!("../windows_compiler.rs").as_bytes());
            hash.update(include_str!("../../engines/native/windows-rust.json").as_bytes());
        }
        hex::encode(hash.finalize())[..16].to_owned()
    })
}

pub fn path_for_digest(root: &Path, digest: &str) -> PathBuf {
    root.join("builds")
        .join(digest)
        .join(format!(
            "native-v1-{}-{}-{}-{}-{}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            cpu_identity(),
            sdk_identity()
        ))
        .join("game")
}
#[cfg(all(
    feature = "gui",
    any(
        all(windows, any(target_arch = "x86", target_arch = "x86_64")),
        all(target_os = "linux", target_arch = "x86_64")
    )
))]
mod services;

pub fn play_services(
    root: &Path,
    id: &str,
    roms: &[PathBuf],
    settings: &crate::settings::Settings,
    graphics: crate::launch_options::LaunchArgs,
    split: crate::launch_options::SplitArgs,
) -> Result<()> {
    // Authenticate the installed package once on a private snapshot and carry
    // that identity into play; launch preparation must not reopen and re-hash
    // the same archive a second time.
    let verified = crate::registry::installed_authenticated(root, id)?;
    require_compatibility(&verified.manifest)?;
    let saved = crate::launch_options::load(root, &verified.manifest)?;
    #[cfg(all(
        feature = "gui",
        any(
            all(windows, any(target_arch = "x86", target_arch = "x86_64")),
            all(target_os = "linux", target_arch = "x86_64")
        )
    ))]
    return services::play_entry_authenticated(
        root, verified, roms, settings, graphics, split, saved, false,
    );
    #[cfg(not(all(
        feature = "gui",
        any(
            all(windows, any(target_arch = "x86", target_arch = "x86_64")),
            all(target_os = "linux", target_arch = "x86_64")
        )
    )))]
    {
        let _ = (root, id, roms, settings, graphics, split, saved);
        bail!("native service play requires the GamePKG desktop edition for a supported platform")
    }
}

fn cache_path_for_identity(
    root: &Path,
    identity: &crate::registry::VerifiedIdentity,
    manifest: &crate::manifest::Manifest,
) -> PathBuf {
    let path = path_for_digest(root, &identity.archive_digest);
    if manifest.uses_service_runtime() {
        path.with_file_name(if cfg!(windows) {
            "compatibility-game.exe"
        } else {
            "compatibility-game"
        })
    } else {
        path
    }
}
pub fn cache_path(root: &Path, id: &str) -> Result<PathBuf> {
    let verified = crate::registry::installed_verified(root, id)?;
    Ok(cache_path_for_identity(
        root,
        &verified.identity,
        &verified.manifest,
    ))
}
pub(crate) fn is_built_verified(
    root: &Path,
    manifest: &crate::manifest::Manifest,
    identity: &crate::registry::VerifiedIdentity,
) -> Result<bool> {
    if !build_supported(manifest) {
        return Ok(false);
    }
    #[cfg(all(
        feature = "gui",
        any(
            all(windows, any(target_arch = "x86", target_arch = "x86_64")),
            all(target_os = "linux", target_arch = "x86_64")
        )
    ))]
    return Ok(services::ready_verified(root, manifest, identity));
    #[cfg(not(all(
        feature = "gui",
        any(
            all(windows, any(target_arch = "x86", target_arch = "x86_64")),
            all(target_os = "linux", target_arch = "x86_64")
        )
    )))]
    {
        let _ = (root, identity);
        Ok(false)
    }
}
pub fn is_built(root: &Path, id: &str) -> Result<bool> {
    let verified = crate::registry::installed_verified(root, id)?;
    is_built_verified(root, &verified.manifest, &verified.identity)
}
pub fn build_supported(manifest: &crate::manifest::Manifest) -> bool {
    require_compatibility(manifest).is_ok()
}
pub fn play_supported(manifest: &crate::manifest::Manifest) -> bool {
    build_supported(manifest)
}
pub(crate) fn require_compatibility(manifest: &crate::manifest::Manifest) -> Result<()> {
    crate::build_policy::require(manifest.builtin_engine.as_deref())?;
    ensure!(
        manifest.uses_service_runtime(),
        "This package requires migration to GamePKG native services before native Build or Play."
    );
    ensure!(
        !manifest.native_service_entry.is_game_tick(),
        "game_tick is no longer supported; migrate the package to native_service_entry = \"game_main\"."
    );
    ensure!(
        cfg!(all(
            feature = "gui",
            any(
                all(windows, any(target_arch = "x86", target_arch = "x86_64")),
                all(target_os = "linux", target_arch = "x86_64")
            )
        )),
        "Native compatibility requires the GamePKG desktop edition for a supported platform."
    );
    #[cfg(all(feature = "gui", windows))]
    crate::port_host::process::require_windows_compatibility(manifest)?;
    Ok(())
}
pub fn compile(root: &Path, id: &str) -> Result<()> {
    compile_with_optimization(root, id, false)
}
/// Build the audited port and fully optimized shared runtime.
pub fn compile_optimized(root: &Path, id: &str) -> Result<()> {
    compile_with_optimization(root, id, true)
}
fn compile_with_optimization(root: &Path, id: &str, optimized: bool) -> Result<()> {
    let _ = optimized;
    let manifest = crate::registry::installed_manifest(root, id)?;
    require_compatibility(&manifest)?;
    #[cfg(all(
        feature = "gui",
        any(
            all(windows, any(target_arch = "x86", target_arch = "x86_64")),
            all(target_os = "linux", target_arch = "x86_64")
        )
    ))]
    return services::build(root, id, optimized);
    #[cfg(not(all(
        feature = "gui",
        any(
            all(windows, any(target_arch = "x86", target_arch = "x86_64")),
            all(target_os = "linux", target_arch = "x86_64")
        )
    )))]
    unreachable!("require_compatibility rejects unsupported hosts")
}
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
pub(crate) fn validate_pe(bytes: &[u8], architecture: &str) -> Result<()> {
    ensure!(
        bytes.len() >= 64 && bytes.starts_with(b"MZ"),
        "compiler did not produce a Windows executable"
    );
    let offset = u32::from_le_bytes(bytes[60..64].try_into()?) as usize;
    let header = bytes
        .get(offset..)
        .context("invalid Windows executable header")?;
    ensure!(
        offset >= 64 && header.len() >= 24 && header.starts_with(b"PE\0\0"),
        "invalid Windows executable header"
    );
    let machine = u16::from_le_bytes(header[4..6].try_into()?);
    let (expected, magic) = match architecture {
        "x86_64" => (0x8664, 0x20b),
        "x86" => (0x14c, 0x10b),
        "aarch64" => (0xaa64, 0x20b),
        _ => bail!("unsupported native Windows machine"),
    };
    ensure!(
        machine == expected,
        "native artifact belongs to a different CPU"
    );
    let optional = usize::from(u16::from_le_bytes(header[20..22].try_into()?));
    let flags = u16::from_le_bytes(header[22..24].try_into()?);
    ensure!(
        optional >= 2 && header.len() >= 24 + optional && flags & 2 != 0 && flags & 0x2000 == 0,
        "native artifact is not a Windows executable"
    );
    ensure!(
        u16::from_le_bytes(header[24..26].try_into()?) == magic,
        "incompatible Windows executable width"
    );
    Ok(())
}

#[cfg(test)]
mod windows_artifact_tests {
    use super::validate_pe;
    #[test]
    fn checks_windows_format_width_machine_and_dll_flag() {
        let mut bytes = vec![0u8; 512];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60..64].copy_from_slice(&64u32.to_le_bytes());
        bytes[64..68].copy_from_slice(b"PE\0\0");
        bytes[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
        bytes[84..86].copy_from_slice(&240u16.to_le_bytes());
        bytes[86..88].copy_from_slice(&2u16.to_le_bytes());
        bytes[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
        validate_pe(&bytes, "x86_64").unwrap();
        assert!(validate_pe(&bytes, "x86").is_err());
        bytes[86..88].copy_from_slice(&0x2002u16.to_le_bytes());
        assert!(validate_pe(&bytes, "x86_64").is_err());
        bytes[86..88].copy_from_slice(&2u16.to_le_bytes());
        bytes[88..90].copy_from_slice(&0x10bu16.to_le_bytes());
        assert!(validate_pe(&bytes, "x86_64").is_err());
        for length in 0..bytes.len() {
            let _ = validate_pe(&bytes[..length], "x86_64");
        }
        bytes[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(validate_pe(&bytes, "x86_64").is_err());
    }
}
