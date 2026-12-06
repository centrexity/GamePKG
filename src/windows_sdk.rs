//! Managed, checksum-pinned native Windows build tools. Extraction never runs
//! SDK installers or downloaded game code. The same installer is fixture-tested
//! on Linux; the installed executables are Windows programs.
#![cfg_attr(test, allow(dead_code))]
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Seek},
    path::{Path, PathBuf},
};
#[cfg(test)]
const PINS: &str = include_str!("../engines/native-services/windows-dependencies.json");
const MAX_ARCHIVE: u64 = crate::compiler::MAX_TOOL_BYTES;
const MAX_FILE: u64 = crate::compiler::MAX_TOOL_BYTES;
const MAX_TOTAL: u64 = 4 * 1024 * 1048576;
const MAX_FILES: usize = 100_000;
const INVENTORY: &str = "gamepkg-sdk.json";

/// Rust filesystem canonicalization uses verbatim Windows paths. The bundled
/// GNU linker does not understand that prefix in output/search arguments.
/// Preserve drive/UNC identity and spaces while using its ordinary path syntax.
/// Executable paths must retain their verbatim form to launch beyond MAX_PATH.
pub(crate) fn compiler_path(path: &Path) -> Result<PathBuf> {
    let text = path
        .to_str()
        .context("native Windows build tools require Unicode paths")?;
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        return Ok(PathBuf::from(format!(r"\\{unc}")));
    }
    if let Some(drive) = text.strip_prefix(r"\\?\") {
        ensure!(
            drive.as_bytes().get(1) == Some(&b':')
                && drive
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphabetic),
            "native Windows build tools require a drive or UNC path"
        );
        return Ok(PathBuf::from(drive));
    }
    Ok(path.to_path_buf())
}
#[derive(Clone, Deserialize)]
struct Download {
    url: String,
    sha256: String,
}
#[derive(Clone)]
enum Layout {
    Zip(usize),
    // Only the pinned Microsoft DXC SDK uses vendor Windows separators.
    WindowsZip,
    #[cfg(test)]
    Tar(usize),
    Rust(String),
    RustSelected(String, Vec<String>),
}
#[derive(Clone)]
struct Part {
    download: Download,
    destination: String,
    layout: Layout,
}
#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
struct Entry {
    bytes: u64,
    sha256: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    format: String,
    recipe: String,
    files: BTreeMap<String, Entry>,
}
#[cfg(test)]
fn plan() -> Result<Vec<Part>> {
    let pins: serde_json::Value = serde_json::from_str(PINS)?;
    let rust = &pins["rust"];
    let mut out = Vec::new();
    for (name, record) in rust["components"]
        .as_object()
        .context("missing Rust components")?
    {
        out.push(Part {
            download: serde_json::from_value(record["gzip"].clone())?,
            destination: format!(
                "rust-{}-windows-gnu",
                rust["version"].as_str().context("missing Rust version")?
            ),
            layout: Layout::Rust(if name == "rust-std" {
                format!(
                    "rust-std-{}",
                    rust["target"].as_str().context("missing Rust target")?
                )
            } else {
                name.clone()
            }),
        });
    }
    for (key, variant, destination, layout) in [
        (
            "llvm_mingw",
            Some("windows_x86_64"),
            "llvm-mingw-windows",
            Layout::Zip(1),
        ),
        (
            "cmake",
            Some("windows_x86_64"),
            "cmake-windows",
            Layout::Zip(1),
        ),
        (
            "ninja",
            Some("windows_x86_64"),
            "ninja-windows",
            Layout::Zip(0),
        ),
        ("sdl2", Some("mingw"), "SDL2", Layout::Tar(1)),
        ("vulkan_headers", None, "vulkan-src", Layout::Tar(1)),
        ("glslang", None, "glslang-src", Layout::Tar(1)),
    ] {
        let record = if let Some(variant) = variant {
            &pins[key][variant]
        } else {
            &pins[key]
        };
        out.push(Part {
            download: serde_json::from_value(record.clone())?,
            destination: destination.into(),
            layout,
        });
    }
    for part in &out {
        ensure!(
            part.download.url.starts_with("https://")
                && part.download.sha256.len() == 64
                && part
                    .download
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "invalid reviewed SDK pin"
        );
    }
    Ok(out)
}
#[cfg(test)]
fn recipe() -> String {
    crate::verify::digest(format!("GamePKG native Windows SDK extraction v1\0{PINS}").as_bytes())
}
fn real_directory(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_dir() && !metadata.file_type().is_symlink(),
        "SDK path must be a real directory"
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(
            metadata.file_attributes() & 0x400 == 0,
            "SDK directory must not be a reparse point"
        );
    }
    Ok(())
}
fn make_directory(path: &Path) -> Result<()> {
    if !path.exists() {
        fs::create_dir(path)?;
    }
    real_directory(path)
}
fn digest_file(path: &Path) -> Result<Entry> {
    let mut file = crate::files::open_regular(path, MAX_FILE, false)?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    let mut bytes = 0;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        ensure!(bytes <= MAX_FILE, "SDK file grew while verifying");
        hash.update(&buffer[..n]);
    }
    Ok(Entry {
        bytes,
        sha256: hex::encode(hash.finalize()),
    })
}
fn relative(name: &str, strip: usize) -> Result<Option<String>> {
    let name = name.strip_suffix('/').unwrap_or(name);
    ensure!(
        crate::archive::valid_path(name),
        "unsafe SDK archive path: {name}"
    );
    let parts: Vec<_> = name.split('/').collect();
    if parts.len() <= strip {
        return Ok(None);
    }
    Ok(Some(parts[strip..].join("/")))
}
// Vendor-specific normalization happens before the same strict portable path
// validation. Never apply this to game packages or ordinary ZIP toolchains.
fn windows_zip_name(raw: &str) -> Result<String> {
    ensure!(
        !raw.starts_with(['/', '\\']),
        "absolute Windows SDK archive path"
    );
    let normalized = raw.replace('\\', "/");
    let name = normalized
        .split('/')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("/");
    ensure!(
        crate::archive::valid_path(&name),
        "unsafe Windows SDK archive path: {raw}"
    );
    Ok(name)
}
fn publish_file(
    root: &Path,
    name: &str,
    size: u64,
    reader: &mut impl Read,
    inventory: &mut BTreeMap<String, Entry>,
    total: &mut u64,
    names: &mut BTreeMap<String, String>,
) -> Result<()> {
    ensure!(
        crate::archive::valid_path(name) && name != INVENTORY && size <= MAX_FILE,
        "invalid SDK payload"
    );
    ensure!(
        inventory.len() < MAX_FILES,
        "SDK file inventory exceeds bound"
    );
    *total = total
        .checked_add(size)
        .context("SDK payload size overflow")?;
    ensure!(*total <= MAX_TOTAL, "SDK payload exceeds bound");
    let target = root.join(name);
    fs::create_dir_all(target.parent().context("invalid SDK payload path")?)?;
    let mut file = tempfile::NamedTempFile::new_in(target.parent().unwrap())?;
    ensure!(
        std::io::copy(&mut reader.take(size + 1), file.as_file_mut())? == size,
        "SDK member length differs"
    );
    let entry = digest_file(file.path())?;
    if let Some(prior) = inventory.get(name) {
        ensure!(prior == &entry, "conflicting SDK component file: {name}");
        return Ok(());
    }
    let mut prefix = String::new();
    for component in name.split('/') {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(component);
        let folded = prefix.to_ascii_lowercase();
        if let Some(prior) = names.get(&folded) {
            ensure!(prior == &prefix, "SDK payload has a case alias");
        }
        names.insert(folded, prefix.clone());
    }
    file.persist(&target).map_err(|e| e.error)?;
    inventory.insert(name.into(), entry);
    Ok(())
}
fn unpack_zip(
    reader: impl Read + Seek,
    part: &Part,
    root: &Path,
    inventory: &mut BTreeMap<String, Entry>,
    total: &mut u64,
    strip: usize,
    names: &mut BTreeMap<String, String>,
) -> Result<()> {
    let mut zip = zip::ZipArchive::new(reader)?;
    ensure!(zip.len() <= MAX_FILES, "SDK archive has too many members");
    zip.validate_header_consistency()?;
    let windows = matches!(part.layout, Layout::WindowsZip);
    let mut unique = BTreeSet::new();
    for index in 0..zip.len() {
        let mut item = zip.by_index(index)?;
        let archive_name = item.name()?.into_owned();
        let name = if windows {
            let name = windows_zip_name(&archive_name)?;
            ensure!(
                unique.insert(name.to_ascii_lowercase()),
                "duplicate Windows SDK archive path"
            );
            name
        } else {
            let Some(name) = relative(&archive_name, strip)? else {
                continue;
            };
            name
        };
        let kind = item.unix_mode().unwrap_or(0) & 0o170000;
        ensure!(
            kind == 0 || kind == 0o100000 || (kind == 0o040000 && item.is_dir()),
            "SDK archive contains a link or special file"
        );
        if item.is_dir() {
            continue;
        }
        let size = item.size();
        publish_file(
            root,
            &format!("{}/{name}", part.destination),
            size,
            &mut item,
            inventory,
            total,
            names,
        )?;
    }
    Ok(())
}
fn unpack_tar(
    reader: impl Read,
    part: &Part,
    root: &Path,
    inventory: &mut BTreeMap<String, Entry>,
    total: &mut u64,
    names: &mut BTreeMap<String, String>,
) -> Result<()> {
    let decoder = flate2::read::MultiGzDecoder::new(reader);
    let mut archive = tar::Archive::new(decoder.take(MAX_TOTAL + 32 * 1048576));
    archive.set_ignore_zeros(true);
    let mut count = 0;
    for item in archive.entries()? {
        let mut item = item?;
        count += 1;
        ensure!(count <= MAX_FILES, "SDK archive has too many members");
        let raw = std::str::from_utf8(item.path_bytes().as_ref())?.to_owned();
        // Validate before stripping any vendor prefix, including skipped metadata.
        relative(&raw, 0)?;
        let kind = item.header().entry_type();
        // GitHub source archives carry their commit as a PAX global comment.
        // It is metadata, never an extracted file or a path/link override.
        if kind.is_pax_global_extensions() {
            ensure!(item.size() <= 65536, "SDK archive metadata is too large");
            if let Some(records) = item.pax_extensions()? {
                for record in records {
                    ensure!(
                        record?.key_bytes() == b"comment",
                        "unsupported SDK global archive metadata"
                    );
                }
            }
            continue;
        }
        ensure!(
            kind.is_file() || kind.is_dir(),
            "SDK archive contains a link or special file: {raw}"
        );
        if kind.is_dir() {
            continue;
        }
        let name = match &part.layout {
            #[cfg(test)]
            Layout::Tar(strip) => relative(&raw, *strip)?,
            Layout::Rust(payload) | Layout::RustSelected(payload, _) => {
                let parts: Vec<_> = raw.split('/').collect();
                if parts.len() >= 3 && parts[1] == payload {
                    if parts.last() == Some(&"manifest.in") {
                        continue;
                    }
                    let name = parts[2..].join("/");
                    if let Layout::RustSelected(_, allowed) = &part.layout {
                        if !allowed.contains(&name) {
                            continue;
                        }
                        Some(format!("bin/{}", parts.last().unwrap()))
                    } else {
                        Some(name)
                    }
                } else if parts.len() == 2 {
                    Some(format!("gamepkg-notices/{payload}/{}", parts[1]))
                } else {
                    None
                }
            }
            _ => unreachable!(),
        };
        if let Some(name) = name {
            let size = item.size();
            publish_file(
                root,
                &format!("{}/{name}", part.destination),
                size,
                &mut item,
                inventory,
                total,
                names,
            )?;
        }
    }
    Ok(())
}
fn unpack(
    path: &Path,
    part: &Part,
    root: &Path,
    inventory: &mut BTreeMap<String, Entry>,
    total: &mut u64,
    names: &mut BTreeMap<String, String>,
) -> Result<()> {
    // Keep the verified handle, rewind it, and extract those same bytes.
    let mut file = crate::files::open_regular(path, MAX_ARCHIVE, false)?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash)?;
    ensure!(
        hex::encode(hash.finalize()) == part.download.sha256,
        "SDK download integrity failed"
    );
    file.rewind()?;
    match part.layout {
        Layout::Zip(strip) => unpack_zip(file, part, root, inventory, total, strip, names),
        Layout::WindowsZip => unpack_zip(file, part, root, inventory, total, 0, names),
        _ => unpack_tar(file, part, root, inventory, total, names),
    }
}
fn scan(root: &Path, dir: &Path, out: &mut BTreeMap<String, Entry>, total: &mut u64) -> Result<()> {
    real_directory(dir)?;
    for item in fs::read_dir(dir)? {
        let path = item?.path();
        let metadata = fs::symlink_metadata(&path)?;
        ensure!(
            !metadata.file_type().is_symlink(),
            "SDK cache contains a link"
        );
        if metadata.is_dir() {
            scan(root, &path, out, total)?;
        } else {
            let name = path
                .strip_prefix(root)?
                .to_str()
                .context("invalid SDK cache filename")?
                .replace('\\', "/");
            if name == INVENTORY {
                continue;
            }
            ensure!(
                crate::archive::valid_path(&name) && out.len() < MAX_FILES,
                "invalid SDK cache inventory"
            );
            let entry = digest_file(&path)?;
            *total = total
                .checked_add(entry.bytes)
                .context("SDK inventory size overflow")?;
            ensure!(*total <= MAX_TOTAL, "SDK cache exceeds bound");
            out.insert(name, entry);
        }
    }
    Ok(())
}
fn payload_digest(files: &BTreeMap<String, Entry>) -> Result<String> {
    Ok(crate::verify::digest(&serde_json::to_vec(files)?))
}
fn verify(root: &Path, expected_recipe: &str, expected_payload: &str) -> Result<()> {
    let saved: Inventory = serde_json::from_slice(&crate::files::read_regular(
        &root.join(INVENTORY),
        32 * 1048576,
        false,
    )?)?;
    ensure!(
        saved.format == "gamepkg-native-windows-sdk-v1"
            && saved.recipe == expected_recipe
            && !saved.files.is_empty(),
        "SDK cache recipe differs"
    );
    ensure!(
        payload_digest(&saved.files)? == expected_payload,
        "SDK inventory is not the reviewed official payload"
    );
    let mut actual = BTreeMap::new();
    scan(root, root, &mut actual, &mut 0)?;
    ensure!(actual == saved.files, "SDK cache integrity failed");
    Ok(())
}
fn install(
    root: &Path,
    parts: &[Part],
    identity: &str,
    expected_payload: &str,
    mut fetch: impl FnMut(&Download) -> Result<PathBuf>,
) -> Result<PathBuf> {
    fs::create_dir_all(root)?;
    let root = root.canonicalize()?;
    let cache = root.join("native-sdk");
    make_directory(&cache)?;
    let _lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(cache.join(format!("{identity}.lock")))?;
    _lock.lock()?;
    let target = cache.join(identity);
    if target.exists() && verify(&target, identity, expected_payload).is_ok() {
        return Ok(target);
    }
    let staging = tempfile::Builder::new()
        .prefix(".install-")
        .tempdir_in(&cache)?;
    let mut inventory = BTreeMap::new();
    let mut total = 0;
    let mut names = BTreeMap::new();
    for (index, part) in parts.iter().enumerate() {
        println!(
            "GamePKG: preparing native Windows build tools ({}/{})",
            index + 1,
            parts.len()
        );
        let archive = fetch(&part.download)?;
        unpack(
            &archive,
            part,
            staging.path(),
            &mut inventory,
            &mut total,
            &mut names,
        )
        .with_context(|| format!("unable to prepare {}", part.destination))?;
    }
    ensure!(!inventory.is_empty(), "empty SDK installation");
    let record = Inventory {
        format: "gamepkg-native-windows-sdk-v1".into(),
        recipe: identity.into(),
        files: inventory,
    };
    fs::write(staging.path().join(INVENTORY), serde_json::to_vec(&record)?)?;
    verify(staging.path(), identity, expected_payload)?;
    // Preserve an invalid prior cache for inspection; never recursively delete
    // unexpected files or follow a pre-existing directory link.
    if fs::symlink_metadata(&target).is_ok() {
        let quarantine = tempfile::Builder::new()
            .prefix(".replaced-")
            .tempdir_in(&cache)?;
        let path = quarantine.keep();
        fs::remove_dir(&path)?;
        fs::rename(&target, &path)?;
    }
    fs::rename(staging.path(), &target)?;
    Ok(target)
}
/// Installs official Windows executables without running any vendor installer.
/// The SDK is verified in full on every reuse. No ISO or game package is read.
#[cfg(test)]
pub(crate) fn prepare(root: &Path) -> Result<PathBuf> {
    let parts = plan()?;
    let identity = recipe();
    let pins: serde_json::Value = serde_json::from_str(PINS)?;
    let expected = pins["payload_inventory_sha256"]
        .as_str()
        .context("missing reviewed SDK inventory digest")?;
    prepare_parts(root, &parts, &identity, expected)
}

fn prepare_parts(root: &Path, parts: &[Part], identity: &str, expected: &str) -> Result<PathBuf> {
    let archives = root.join("native-sdk-archives");
    fs::create_dir_all(&archives)?;
    real_directory(&archives)?;
    install(root, parts, identity, expected, |record| {
        let path = archives.join(&record.sha256);
        if digest_file(&path).is_ok_and(|entry| entry.sha256 == record.sha256) {
            return Ok(path);
        }
        println!("GamePKG: downloading native Windows build tools");
        let downloaded = crate::registry::download_build_tool(&record.url, MAX_ARCHIVE)?;
        ensure!(
            digest_file(downloaded.path())?.sha256 == record.sha256,
            "SDK download integrity failed"
        );
        let mut file = tempfile::NamedTempFile::new_in(&archives)?;
        std::io::copy(&mut downloaded.reopen()?, file.as_file_mut())?;
        file.as_file().sync_all()?;
        file.persist(&path).map_err(|e| e.error)?;
        Ok(path)
    })
}

const SOURCE_PINS: &str = include_str!("../engines/native/windows-rust.json");
fn source_plan(target: &str) -> Result<(Vec<Part>, String, String)> {
    let pins: serde_json::Value = serde_json::from_str(SOURCE_PINS)?;
    ensure!(
        matches!(target, "x86_64-pc-windows-gnu" | "i686-pc-windows-gnu"),
        "unsupported standalone Windows Rust target"
    );
    let record = &pins["targets"][target];
    let version = pins["version"].as_str().context("missing Rust version")?;
    let mut parts = Vec::new();
    for component in ["rustc", "rust-std", "rust-mingw"] {
        let download: Download = serde_json::from_value(record["components"][component].clone())?;
        ensure!(
            download
                .url
                .starts_with("https://static.rust-lang.org/dist/2025-08-07/")
                && download
                    .url
                    .ends_with(&format!("{component}-{version}-{target}.tar.gz"))
                && download.sha256.len() == 64
                && download
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "invalid standalone Rust pin"
        );
        parts.push(Part {
            download,
            destination: format!("rust-{version}-{target}"),
            layout: Layout::Rust(if component == "rust-std" {
                format!("rust-std-{target}")
            } else {
                component.to_owned()
            }),
        });
    }
    let expected = record["payload_inventory_sha256"]
        .as_str()
        .context("missing standalone Rust inventory")?
        .to_owned();
    ensure!(
        expected.len() == 64
            && expected
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "invalid standalone Rust inventory"
    );
    let identity = crate::verify::digest(
        format!("GamePKG source Windows Rust extraction v1\0{target}\0{SOURCE_PINS}").as_bytes(),
    );
    Ok((parts, identity, expected))
}
/// Installs only the pinned compiler, standard library and self-contained linker.
/// This is separate from the reviewed-engine SDK and executes no installer.
#[cfg(test)]
pub(crate) fn prepare_source(root: &Path) -> Result<(PathBuf, &'static str)> {
    let target = match std::env::consts::ARCH {
        "x86_64" => "x86_64-pc-windows-gnu",
        "x86" => "i686-pc-windows-gnu",
        _ => anyhow::bail!("standalone Windows Rust is unavailable for this CPU"),
    };
    prepare_source_target(root, target)
}
/// Explicit reviewed i686/x64 tools, including 32-bit preparation on a 64-bit
/// Windows host. No WSL, Python, user installer or unverified target URL.
pub(crate) fn prepare_source_target(
    root: &Path,
    target: &'static str,
) -> Result<(PathBuf, &'static str)> {
    let (parts, identity, expected) = source_plan(target)?;
    Ok((
        prepare_parts(root, &parts, &identity, &expected)?.join(format!("rust-1.89.0-{target}")),
        target,
    ))
}

#[cfg(any(feature = "gui", test))]
const COMPAT_TOOL_PINS: &str = include_str!("../engines/native/windows-compat-tools.json");
#[cfg(any(feature = "gui", test))]
fn compatibility_digest(record: &serde_json::Value, key: &str) -> Result<String> {
    let value = record[key]
        .as_str()
        .context("missing compatibility tool digest")?;
    ensure!(
        value.len() == 64
            && value
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "invalid compatibility tool digest"
    );
    Ok(value.to_owned())
}

#[cfg(any(feature = "gui", test))]
fn compat_cargo_plan(target: &str) -> Result<(Part, String, String)> {
    ensure!(
        matches!(target, "x86_64-pc-windows-gnu" | "i686-pc-windows-gnu"),
        "unsupported Windows compatibility builder host"
    );
    let pins: serde_json::Value = serde_json::from_str(COMPAT_TOOL_PINS)?;
    ensure!(pins["version"] == "1.89.0", "unexpected Cargo version");
    let record = &pins["targets"][target];
    let destination = format!("cargo-1.89.0-{target}");
    let part = Part {
        download: Download {
            url: format!("https://static.rust-lang.org/dist/2025-08-07/{destination}.tar.gz"),
            sha256: compatibility_digest(record, "archive_sha256")?,
        },
        destination,
        layout: Layout::RustSelected("cargo".into(), vec!["bin/cargo.exe".into()]),
    };
    let identity = crate::verify::digest(
        format!("GamePKG Windows compatibility Cargo v1\0{target}\0{COMPAT_TOOL_PINS}").as_bytes(),
    );
    Ok((
        part,
        identity,
        compatibility_digest(record, "payload_inventory_sha256")?,
    ))
}

#[cfg(all(windows, feature = "gui"))]
pub(crate) fn prepare_compat_cargo(root: &Path, target: &str) -> Result<PathBuf> {
    let (part, identity, expected) = compat_cargo_plan(target)?;
    let cargo = PathBuf::from(&part.destination).join("bin/cargo.exe");
    let installed = prepare_parts(root, &[part], &identity, &expected)?;
    Ok(installed.join(cargo))
}

#[cfg(any(feature = "gui", test))]
fn compat_clang_plan(arch: &str) -> Result<(Part, String, String)> {
    ensure!(
        matches!(arch, "x86_64" | "i686"),
        "unsupported Windows C compiler host"
    );
    let pins: serde_json::Value = serde_json::from_str(COMPAT_TOOL_PINS)?;
    let llvm = &pins["llvm_mingw"];
    let version = llvm["version"]
        .as_str()
        .context("missing LLVM-MinGW version")?;
    ensure!(version == "20260922", "unexpected LLVM-MinGW version");
    let record = &llvm["targets"][arch];
    let part = Part {
        download: Download {
            url: format!(
                "https://github.com/mstorsjo/llvm-mingw/releases/download/{version}/llvm-mingw-{version}-msvcrt-{arch}.zip"
            ),
            sha256: compatibility_digest(record, "archive_sha256")?,
        },
        destination: format!("llvm-mingw-compat-{arch}"),
        layout: Layout::Zip(1),
    };
    let identity = crate::verify::digest(
        format!("GamePKG Windows compatibility LLVM-MinGW v1\0{arch}\0{COMPAT_TOOL_PINS}")
            .as_bytes(),
    );
    Ok((
        part,
        identity,
        compatibility_digest(record, "payload_inventory_sha256")?,
    ))
}

#[cfg(all(windows, feature = "gui"))]
pub(crate) fn prepare_compat_clang(root: &Path, arch: &str) -> Result<(PathBuf, String)> {
    let (part, identity, expected) = compat_clang_plan(arch)?;
    let directory = PathBuf::from(&part.destination).join("bin");
    let installed = prepare_parts(root, &[part], &identity, &expected)?;
    Ok((installed.join(directory), expected))
}

const SLANG_PINS: &str = include_str!("../engines/native/windows-slang.json");
const AUDITOR_PINS: &str = include_str!("../engines/native/windows-auditor.json");
fn auditor_plan(target: &str) -> Result<(Vec<Part>, String, String)> {
    ensure!(
        matches!(target, "x86_64-pc-windows-gnu" | "i686-pc-windows-gnu"),
        "unsupported Windows auditor host"
    );
    let pins: serde_json::Value = serde_json::from_str(AUDITOR_PINS)?;
    ensure!(pins["version"] == "1.89.0", "unexpected auditor version");
    let record = &pins["targets"][target];
    let compiler_pins: serde_json::Value = serde_json::from_str(SOURCE_PINS)?;
    let tools: Download = serde_json::from_value(record["tools"].clone())?;
    let runtime: Download = serde_json::from_value(record["runtime"].clone())?;
    ensure!(
        tools.url
            == format!(
                "https://static.rust-lang.org/dist/2025-08-07/llvm-tools-1.89.0-{target}.tar.gz"
            ),
        "invalid auditor URL"
    );
    ensure!(
        record["runtime"] == compiler_pins["targets"][target]["components"]["rustc"],
        "auditor runtime must match the reviewed standalone compiler"
    );
    let expected = record["payload_inventory_sha256"]
        .as_str()
        .context("missing auditor inventory")?
        .to_owned();
    for value in [&tools.sha256, &runtime.sha256, &expected] {
        ensure!(
            value.len() == 64
                && value
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "invalid auditor digest"
        );
    }
    let destination = format!("rust-auditor-1.89.0-{target}");
    let gcc = if target.starts_with("i686") {
        "libgcc_s_dw2-1.dll"
    } else {
        "libgcc_s_seh-1.dll"
    };
    Ok((
        vec![
            Part {
                download: tools,
                destination: destination.clone(),
                layout: Layout::RustSelected(
                    "llvm-tools-preview".into(),
                    vec![
                        format!("lib/rustlib/{target}/bin/llvm-nm.exe"),
                        format!("lib/rustlib/{target}/bin/llvm-strip.exe"),
                    ],
                ),
            },
            Part {
                download: runtime,
                destination,
                layout: Layout::RustSelected(
                    "rustc".into(),
                    vec![format!("bin/{gcc}"), "bin/libwinpthread-1.dll".into()],
                ),
            },
        ],
        crate::verify::digest(
            format!("GamePKG Windows auditor v3\0{target}\0{AUDITOR_PINS}").as_bytes(),
        ),
        expected,
    ))
}
pub(crate) fn prepare_auditor(root: &Path, target: &str) -> Result<(PathBuf, String)> {
    let (parts, identity, expected) = auditor_plan(target)?;
    let installed = prepare_parts(root, &parts, &identity, &expected)?;
    Ok((
        installed.join(format!("rust-auditor-1.89.0-{target}/bin/llvm-nm.exe")),
        expected,
    ))
}

fn slang_plan() -> Result<(Vec<Part>, String, String)> {
    let pins: serde_json::Value = serde_json::from_str(SLANG_PINS)?;
    ensure!(
        pins["version"].as_str() == Some(crate::shaders::SLANG_VERSION),
        "Slang toolchain version differs"
    );
    let download: Download = serde_json::from_value(pins["windows_x86_64"].clone())?;
    ensure!(
        download.url == format!(
            "https://github.com/shader-slang/slang/releases/download/v{0}/slang-{0}-windows-x86_64.zip",
            crate::shaders::SLANG_VERSION
        ) && download.sha256.len() == 64
            && download.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "invalid Windows Slang pin"
    );
    let expected = pins["payload_inventory_sha256"]
        .as_str()
        .context("missing Slang payload inventory")?
        .to_owned();
    ensure!(
        expected.len() == 64
            && expected
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "invalid Slang payload inventory"
    );
    let identity = crate::verify::digest(
        format!("GamePKG Windows Slang extraction v1\0{SLANG_PINS}").as_bytes(),
    );
    Ok((
        vec![Part {
            download,
            destination: "slang-windows".into(),
            layout: Layout::Zip(0),
        }],
        identity,
        expected,
    ))
}

/// Verify an explicitly selected Slang folder or install the pinned official ZIP.
/// Tool contents are checked before any executable or library is loaded.
pub(crate) fn prepare_slang(root: &Path, selected: Option<&Path>) -> Result<PathBuf> {
    #[cfg(windows)]
    ensure!(gamepkg_native_windows_runner::supports_amd64_tools(), "the pinned Slang compiler needs 64-bit Windows; shader-free games can build on 32-bit Windows");
    if let Some(selected) = selected {
        let selected = selected.canonicalize()?;
        real_directory(&selected)?;
        let pins: serde_json::Value = serde_json::from_str(SLANG_PINS)?;
        let expected = pins["directory_inventory_sha256"]
            .as_str()
            .context("missing Slang directory inventory")?;
        let mut files = BTreeMap::new();
        scan(&selected, &selected, &mut files, &mut 0)?;
        ensure!(
            payload_digest(&files)? == expected,
            "Slang directory differs from the pinned official Windows payload"
        );
        return Ok(selected);
    }
    let (parts, identity, expected) = slang_plan()?;
    Ok(prepare_parts(root, &parts, &identity, &expected)?.join("slang-windows"))
}

const DXC_PINS: &str = include_str!("../engines/native/windows-dxc.json");
fn dxc_plan() -> Result<(Vec<Part>, String, String)> {
    let pins: serde_json::Value = serde_json::from_str(DXC_PINS)?;
    ensure!(
        pins["version"] == "1.9.2609",
        "DXC toolchain version differs"
    );
    let download: Download = serde_json::from_value(pins["windows"].clone())?;
    ensure!(download.url == "https://github.com/microsoft/DirectXShaderCompiler/releases/download/v1.9.2609/dxc_2026_09_29.zip"
        && download.sha256.len() == 64
        && download.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()), "invalid Windows DXC pin");
    let expected = pins["payload_inventory_sha256"]
        .as_str()
        .context("missing DXC payload inventory")?
        .to_owned();
    ensure!(
        expected.len() == 64
            && expected
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "invalid DXC payload inventory"
    );
    let identity =
        crate::verify::digest(format!("GamePKG Windows DXC extraction v1\0{DXC_PINS}").as_bytes());
    Ok((
        vec![Part {
            download,
            destination: "dxc-windows".into(),
            layout: Layout::WindowsZip,
        }],
        identity,
        expected,
    ))
}

/// Verify the complete official SDK before Slang loads any downstream DLL.
pub(crate) fn prepare_dxc(root: &Path, selected: Option<&Path>) -> Result<PathBuf> {
    if let Some(selected) = selected {
        let selected = selected.canonicalize()?;
        real_directory(&selected)?;
        let pins: serde_json::Value = serde_json::from_str(DXC_PINS)?;
        let expected = pins["directory_inventory_sha256"]
            .as_str()
            .context("missing DXC directory inventory")?;
        let mut files = BTreeMap::new();
        scan(&selected, &selected, &mut files, &mut 0)?;
        ensure!(
            payload_digest(&files)? == expected,
            "DXC directory differs from the pinned official Windows payload"
        );
        return Ok(selected);
    }
    let (parts, identity, expected) = dxc_plan()?;
    Ok(prepare_parts(root, &parts, &identity, &expected)?.join("dxc-windows"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the independently downloaded official Slang Windows ZIP"]
    fn official_slang_payload_installs_and_reuses_without_fetching() {
        let archive = PathBuf::from(
            std::env::var_os("GAMEPKG_SLANG_TEST_ARCHIVE")
                .expect("set official Slang test archive"),
        );
        let root = tempfile::tempdir().unwrap();
        let (parts, identity, expected) = slang_plan().unwrap();
        let installed = install(root.path(), &parts, &identity, &expected, |_| {
            Ok(archive.clone())
        })
        .unwrap();
        assert_eq!(
            install(root.path(), &parts, &identity, &expected, |_| panic!(
                "verified cache must not fetch"
            ))
            .unwrap(),
            installed
        );
        prepare_slang(root.path(), Some(&installed.join("slang-windows"))).unwrap();
        std::fs::write(installed.join("slang-windows/bin/slangc.exe"), b"damaged").unwrap();
        assert!(prepare_slang(root.path(), Some(&installed.join("slang-windows"))).is_err());
    }
    #[test]
    #[ignore = "requires the independently downloaded official DXC Windows ZIP"]
    fn official_dxc_payload_installs_and_reuses_without_fetching() {
        let archive = PathBuf::from(
            std::env::var_os("GAMEPKG_DXC_TEST_ARCHIVE").expect("set official DXC test archive"),
        );
        let root = tempfile::tempdir().unwrap();
        let (parts, identity, expected) = dxc_plan().unwrap();
        let installed = install(root.path(), &parts, &identity, &expected, |_| {
            Ok(archive.clone())
        })
        .unwrap();
        assert_eq!(
            install(root.path(), &parts, &identity, &expected, |_| panic!(
                "verified cache must not fetch"
            ))
            .unwrap(),
            installed
        );
        let selected = installed.join("dxc-windows");
        prepare_dxc(root.path(), Some(&selected)).unwrap();
        assert!(selected.join("bin/x64/dxcompiler.dll").is_file());
        fs::write(selected.join("bin/x64/dxcompiler.dll"), b"damaged").unwrap();
        assert!(prepare_dxc(root.path(), Some(&selected)).is_err());
        install(root.path(), &parts, &identity, &expected, |_| {
            Ok(archive.clone())
        })
        .unwrap();
        prepare_dxc(root.path(), Some(&selected)).unwrap();
    }
    #[test]
    fn windows_vendor_separators_do_not_allow_unsafe_paths() {
        assert_eq!(
            windows_zip_name(r"bin\\x64\\dxc.exe").unwrap(),
            "bin/x64/dxc.exe"
        );
        for name in [
            r"\server\share",
            r"\?\C:\file",
            r"C:\file",
            r"C:file",
            "/absolute",
            r"root\..\escape",
            r"root\.\file",
            r"root\CON.txt",
            r"root\COM¹.txt",
            r"root\name.",
            r"root\name ",
            r"root\a:b",
            "",
            "root/../file",
        ] {
            assert!(windows_zip_name(name).is_err(), "{name}");
        }
        // Game and ordinary SDK archives continue to reject backslashes.
        assert!(relative(r"bin\x64\dxc.exe", 0).is_err());
        assert!(!crate::archive::valid_path(r"assets\file"));
    }
    #[test]
    fn windows_vendor_zip_aliases_links_and_traversal_cannot_publish() {
        use std::io::Write;
        for names in [
            vec![r"bin\..\outside"],
            vec![r"bin\CON.txt"],
            vec![r"bin\A.txt", "bin/a.txt"],
            vec![r"bin\\same.txt", "bin/same.txt"],
            vec![r"Include\a.h", r"include\b.h"],
            vec![r"bin\link"],
        ] {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join("sdk.zip");
            let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
            for name in names {
                if name.ends_with("link") {
                    zip.add_symlink(name, "../outside", zip::write::SimpleFileOptions::default())
                        .unwrap();
                } else {
                    zip.start_file(name, zip::write::SimpleFileOptions::default())
                        .unwrap();
                    zip.write_all(b"payload").unwrap();
                }
            }
            zip.finish().unwrap();
            let part = Part {
                download: Download {
                    url: "https://example.invalid/sdk.zip".into(),
                    sha256: digest_file(&path).unwrap().sha256,
                },
                destination: "tools".into(),
                layout: Layout::WindowsZip,
            };
            assert!(
                install(temp.path(), &[part], "fixture", &fixture_digest(), |_| Ok(
                    path.clone()
                ))
                .is_err()
            );
            assert!(!temp.path().join("native-sdk/fixture").exists());
            assert!(!temp.path().join("outside").exists());
        }
    }
    #[test]
    fn compiler_arguments_preserve_drive_unc_unicode_and_spaces() {
        for (input, expected) in [
            (
                r"\\?\C:\Native library with spaces\工具\.tmp.exe",
                r"C:\Native library with spaces\工具\.tmp.exe",
            ),
            (
                r"\\?\UNC\server\share\Native library\.tmp.exe",
                r"\\server\share\Native library\.tmp.exe",
            ),
            (r"D:\Native library\game.exe", r"D:\Native library\game.exe"),
            (r"\\server\share\game.exe", r"\\server\share\game.exe"),
        ] {
            assert_eq!(
                compiler_path(Path::new(input)).unwrap(),
                PathBuf::from(expected)
            );
        }
        assert!(
            compiler_path(Path::new(r"\\?\GLOBALROOT\Device\HarddiskVolume1\game.exe")).is_err()
        );
    }
    fn archive(path: &Path, files: &[(&str, &[u8])]) {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            fs::File::create(path).unwrap(),
            flate2::Compression::fast(),
        ));
        for (name, data) in files {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append_data(&mut h, *name, *data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }
    fn fixture(root: &Path) -> (PathBuf, Part) {
        let path = root.join("component.tar.gz");
        archive(
            &path,
            &[
                ("component/LICENSE-MIT", b"notice"),
                ("component/rustc/bin/rustc.exe", b"compiler"),
                ("component/rustc/manifest.in", b"metadata"),
            ],
        );
        let part = Part {
            download: Download {
                url: "https://example.invalid/component".into(),
                sha256: digest_file(&path).unwrap().sha256,
            },
            destination: "rust".into(),
            layout: Layout::Rust("rustc".into()),
        };
        (path, part)
    }
    fn fixture_digest() -> String {
        let files = [
            ("rust/bin/rustc.exe", b"compiler".as_slice()),
            (
                "rust/gamepkg-notices/rustc/LICENSE-MIT",
                b"notice".as_slice(),
            ),
        ]
        .into_iter()
        .map(|(name, data)| {
            (
                name.to_owned(),
                Entry {
                    bytes: data.len() as u64,
                    sha256: crate::verify::digest(data),
                },
            )
        })
        .collect();
        payload_digest(&files).unwrap()
    }
    #[test]
    #[ignore = "requires the two official pinned LLVM archives in /tmp; executes no tools"]
    fn official_auditor_archives_match_reviewed_inventories_and_pe_targets() {
        let root = tempfile::tempdir().unwrap();
        for (target, archive, arch) in [
            (
                "x86_64-pc-windows-gnu",
                "/tmp/gamepkg-llvm-tools-x64.tar.gz",
                "x86_64",
            ),
            (
                "i686-pc-windows-gnu",
                "/tmp/gamepkg-llvm-tools-i686.tar.gz",
                "x86",
            ),
        ] {
            let (parts, identity, expected) = auditor_plan(target).unwrap();
            let installed = install(root.path(), &parts, &identity, &expected, |record| {
                if record.url.contains("/llvm-tools-") {
                    Ok(PathBuf::from(archive))
                } else {
                    Ok(PathBuf::from(if target.starts_with("i686") {
                        "/tmp/gamepkg-rustc-i686.tar.gz"
                    } else {
                        "/tmp/gamepkg-rustc-x64.tar.gz"
                    }))
                }
            })
            .unwrap();
            let binary = installed.join(format!("rust-auditor-1.89.0-{target}/bin/llvm-nm.exe"));
            crate::native::validate_pe(&fs::read(&binary).unwrap(), arch).unwrap();
            // Revalidate the cached payload, then reject an altered tool even
            // when the inventory document itself remains unchanged.
            verify(&installed, &identity, &expected).unwrap();
            let mut permissions = fs::metadata(&binary).unwrap().permissions();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                permissions.set_mode(0o600);
            }
            #[cfg(not(unix))]
            {
                // On Windows this clears the DOS attribute, not Unix mode bits.
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
            }
            fs::set_permissions(&binary, permissions).unwrap();
            fs::write(&binary, b"tampered").unwrap();
            assert!(verify(&installed, &identity, &expected).is_err());
        }
    }
    #[test]
    fn native_auditor_is_pinned_for_both_host_widths_and_installs_no_extra_tools() {
        let mut identities = Vec::new();
        for target in ["x86_64-pc-windows-gnu", "i686-pc-windows-gnu"] {
            let (parts, identity, expected) = auditor_plan(target).unwrap();
            assert_eq!(parts.len(), 2);
            assert!(parts
                .iter()
                .all(|part| matches!(part.layout, Layout::RustSelected(_, _))));
            assert_eq!(expected.len(), 64);
            identities.push(identity);
        }
        assert_ne!(identities[0], identities[1]);
        assert!(auditor_plan("aarch64-pc-windows-msvc").is_err());
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("auditor.tar.gz");
        archive(
            &path,
            &[
                ("component/LICENSE.TXT", b"license"),
                (
                    "component/llvm-tools-preview/lib/rustlib/i686-pc-windows-gnu/bin/llvm-nm.exe",
                    b"nm",
                ),
                (
                    "component/llvm-tools-preview/lib/rustlib/i686-pc-windows-gnu/bin/runtime.dll",
                    b"runtime",
                ),
                (
                    "component/llvm-tools-preview/lib/rustlib/i686-pc-windows-gnu/bin/llvm-ar.exe",
                    b"not needed",
                ),
            ],
        );
        let part = Part {
            download: Download {
                url: "https://example.invalid/auditor".into(),
                sha256: digest_file(&path).unwrap().sha256,
            },
            destination: "auditor".into(),
            layout: Layout::RustSelected(
                "llvm-tools-preview".into(),
                vec![
                    "lib/rustlib/i686-pc-windows-gnu/bin/llvm-nm.exe".into(),
                    "lib/rustlib/i686-pc-windows-gnu/bin/runtime.dll".into(),
                ],
            ),
        };
        let stage = temp.path().join("stage");
        fs::create_dir(&stage).unwrap();
        let mut inventory = BTreeMap::new();
        unpack(
            &path,
            &part,
            &stage,
            &mut inventory,
            &mut 0,
            &mut BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(inventory.len(), 3);
        assert!(!inventory.keys().any(|s| s.ends_with("llvm-ar.exe")));
        let expected = payload_digest(&inventory).unwrap();
        let installed = install(temp.path(), &[part], "auditor-fixture", &expected, |_| {
            Ok(path.clone())
        })
        .unwrap();
        let mut actual = BTreeMap::new();
        scan(&installed, &installed, &mut actual, &mut 0).unwrap();
        actual.remove(INVENTORY);
        assert_eq!(actual, inventory);
    }
    #[test]
    fn compatibility_cargo_is_pinned_separately_for_each_host_width() {
        let x64 = compat_cargo_plan("x86_64-pc-windows-gnu").unwrap();
        let x86 = compat_cargo_plan("i686-pc-windows-gnu").unwrap();
        assert_ne!(x64.1, x86.1);
        assert_ne!(x64.2, x86.2);
        for part in [x64.0, x86.0] {
            let Layout::RustSelected(component, members) = part.layout else {
                panic!("unexpected Cargo extraction");
            };
            assert_eq!(component, "cargo");
            assert_eq!(members, ["bin/cargo.exe"]);
        }
        assert!(compat_cargo_plan("x86_64-pc-windows-msvc").is_err());
    }

    #[test]
    #[ignore = "requires verified GNU Windows Cargo archives in GAMEPKG_TEST_WINDOWS_CARGO_ARCHIVES"]
    fn official_compatibility_cargo_inventory_matches_pins() {
        let archives = std::env::var_os("GAMEPKG_TEST_WINDOWS_CARGO_ARCHIVES").unwrap();
        let root = tempfile::tempdir().unwrap();
        for target in ["x86_64-pc-windows-gnu", "i686-pc-windows-gnu"] {
            let archive = Path::new(&archives).join(format!("cargo-{target}.tar.gz"));
            let (part, identity, expected) = compat_cargo_plan(target).unwrap();
            let cargo = PathBuf::from(&part.destination).join("bin/cargo.exe");
            let installed = install(root.path(), &[part], &identity, &expected, |_| {
                Ok(archive.clone())
            })
            .unwrap();
            assert!(installed.join(cargo).is_file());
        }
    }

    #[test]
    #[ignore = "requires verified LLVM-MinGW archives in GAMEPKG_TEST_WINDOWS_CARGO_ARCHIVES"]
    fn official_compatibility_clang_inventory_matches_pins() {
        let archives = std::env::var_os("GAMEPKG_TEST_WINDOWS_CARGO_ARCHIVES").unwrap();
        let root = tempfile::tempdir().unwrap();
        for arch in ["x86_64", "i686"] {
            let archive = Path::new(&archives).join(format!("llvm-mingw-msvcrt-{arch}.zip"));
            let (part, identity, expected) = compat_clang_plan(arch).unwrap();
            let directory = PathBuf::from(&part.destination);
            let installed = install(root.path(), &[part], &identity, &expected, |_| {
                Ok(archive.clone())
            })
            .unwrap();
            let tools = installed.join(directory);
            assert!(tools.join("bin/clang.exe").is_file());
            assert!(tools.join("bin/ld.lld.exe").is_file());
            let imports = tools.join(format!("{arch}-w64-mingw32/lib"));
            assert!(imports.join("libshlwapi.a").is_file());
        }
    }

    #[test]
    fn fixed_plan_has_only_pinned_standalone_archives() {
        let parts = plan().unwrap();
        assert_eq!(parts.len(), 10);
        assert!(parts
            .iter()
            .filter(|p| matches!(p.layout, Layout::Rust(_)))
            .all(|p| p.download.url.ends_with(".tar.gz")));
    }
    #[test]
    fn source_plans_are_pinned_compiler_std_and_linker_for_both_widths() {
        let mut identities = Vec::new();
        for target in ["x86_64-pc-windows-gnu", "i686-pc-windows-gnu"] {
            let (parts, identity, payload) = source_plan(target).unwrap();
            assert_eq!(parts.len(), 3);
            assert_eq!(payload.len(), 64);
            assert!(parts.iter().all(|p| matches!(p.layout, Layout::Rust(_))));
            assert!(parts.iter().all(|p| p.destination.ends_with(target)));
            assert!(parts.iter().all(|p| !p.download.url.contains("cargo-")));
            identities.push(identity);
        }
        assert_ne!(identities[0], identities[1]);
        for target in ["", "../x86_64-pc-windows-gnu", "aarch64-pc-windows-msvc"] {
            assert!(source_plan(target).is_err());
        }
    }

    #[test]
    #[ignore = "official source compiler extraction gate; set GAMEPKG_WINDOWS_SOURCE_RUST_ARCHIVES"]
    fn official_source_toolchain_installation() {
        let archives: Vec<_> = std::env::split_paths(
            &std::env::var_os("GAMEPKG_WINDOWS_SOURCE_RUST_ARCHIVES").expect("archive directories"),
        )
        .collect();
        let root = tempfile::Builder::new()
            .prefix("gamepkg-source-rust-install.")
            .tempdir()
            .unwrap();
        for target in ["x86_64-pc-windows-gnu", "i686-pc-windows-gnu"] {
            let (parts, identity, payload) = source_plan(target).unwrap();
            let fetch = |pin: &Download| -> Result<PathBuf> {
                archives
                    .iter()
                    .flat_map(|base| {
                        [
                            base.join(&pin.sha256),
                            base.join(pin.url.rsplit('/').next().unwrap()),
                        ]
                    })
                    .find(|p| p.is_file())
                    .context("missing official source compiler archive")
            };
            let installed = install(root.path(), &parts, &identity, &payload, fetch).unwrap();
            verify(&installed, &identity, &payload).unwrap();
            let reused = install(root.path(), &parts, &identity, &payload, |_| {
                anyhow::bail!("verified cache should not fetch")
            })
            .unwrap();
            assert_eq!(installed, reused);
            let toolchain = installed.join(format!("rust-1.89.0-{target}"));
            assert!(toolchain.join("bin/rustc.exe").is_file());
            assert!(!toolchain.join("bin/cargo.exe").exists());
            println!("Verified source compiler {target}: {}", toolchain.display());
        }
        println!(
            "Retained source compiler evidence: {}",
            root.keep().display()
        );
    }
    #[test]
    fn installer_reuses_verified_cache_and_repairs_corruption_without_deleting_prior_data() {
        let temp = tempfile::tempdir().unwrap();
        let (path, part) = fixture(temp.path());
        let root = temp.path().join("library");
        let installed = install(
            &root,
            std::slice::from_ref(&part),
            "fixture",
            &fixture_digest(),
            |_| Ok(path.clone()),
        )
        .unwrap();
        assert_eq!(
            fs::read(installed.join("rust/bin/rustc.exe")).unwrap(),
            b"compiler"
        );
        assert_eq!(
            fs::read(installed.join("rust/gamepkg-notices/rustc/LICENSE-MIT")).unwrap(),
            b"notice"
        );
        assert!(!installed.join("rust/manifest.in").exists());
        install(
            &root,
            std::slice::from_ref(&part),
            "fixture",
            &fixture_digest(),
            |_| panic!("verified cache should not download"),
        )
        .unwrap();
        fs::write(installed.join("rust/bin/rustc.exe"), b"changed").unwrap();
        fs::write(installed.join("unexpected.txt"), b"preserve").unwrap();
        let mut saved: Inventory =
            serde_json::from_slice(&fs::read(installed.join(INVENTORY)).unwrap()).unwrap();
        saved.files.insert(
            "rust/bin/rustc.exe".into(),
            digest_file(&installed.join("rust/bin/rustc.exe")).unwrap(),
        );
        fs::write(
            installed.join(INVENTORY),
            serde_json::to_vec(&saved).unwrap(),
        )
        .unwrap();
        assert!(verify(&installed, "fixture", &fixture_digest()).is_err());
        install(
            &root,
            std::slice::from_ref(&part),
            "fixture",
            &fixture_digest(),
            |_| Ok(path.clone()),
        )
        .unwrap();
        assert_eq!(
            fs::read(installed.join("rust/bin/rustc.exe")).unwrap(),
            b"compiler"
        );
        let quarantine = fs::read_dir(root.join("native-sdk"))
            .unwrap()
            .map(|p| p.unwrap().path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(".replaced-")
            })
            .unwrap();
        assert_eq!(
            fs::read(quarantine.join("unexpected.txt")).unwrap(),
            b"preserve"
        );
    }
    #[test]
    fn wrong_archive_and_conflicting_component_cannot_publish() {
        let temp = tempfile::tempdir().unwrap();
        let (path, mut part) = fixture(temp.path());
        let root = temp.path().join("library");
        let digest = part.download.sha256.clone();
        part.download.sha256 = "0".repeat(64);
        assert!(install(
            &root,
            std::slice::from_ref(&part),
            "fixture",
            &fixture_digest(),
            |_| Ok(path.clone())
        )
        .is_err());
        assert!(!root.join("native-sdk/fixture").exists());
        part.download.sha256 = digest;
        let second = temp.path().join("second.tar.gz");
        archive(
            &second,
            &[("component/rustc/bin/rustc.exe", b"replacement")],
        );
        let mut other = part.clone();
        other.download.sha256 = digest_file(&second).unwrap().sha256;
        assert!(install(
            &root,
            &[part.clone(), other],
            "fixture",
            &fixture_digest(),
            |d| Ok(if d.sha256 == part.download.sha256 {
                path.clone()
            } else {
                second.clone()
            })
        )
        .is_err());
        assert!(!root.join("native-sdk/fixture").exists());
    }
    #[test]
    fn portable_paths_reject_traversal_devices_and_prefix_aliases() {
        for path in [
            "../escape",
            "root/../../escape",
            "/absolute",
            "C:/drive",
            "root\\name",
            "root/CON.txt",
            "root/name.",
            "root/name ",
            "root/a:b",
        ] {
            assert!(relative(path, 1).is_err(), "{path}");
        }
    }
    #[test]
    fn zip_links_and_case_aliases_cannot_publish() {
        use std::io::Write;
        for names in [
            vec!["outer/../outside"],
            vec!["outer/CON.txt"],
            vec!["outer/A.txt", "outer/a.txt"],
            vec!["outer/Include/a.h", "outer/include/b.h"],
        ] {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join("sdk.zip");
            let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
            for name in names {
                zip.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(b"payload").unwrap();
            }
            zip.finish().unwrap();
            let part = Part {
                download: Download {
                    url: "https://example.invalid/sdk.zip".into(),
                    sha256: digest_file(&path).unwrap().sha256,
                },
                destination: "tools".into(),
                layout: Layout::Zip(1),
            };
            assert!(
                install(temp.path(), &[part], "fixture", &fixture_digest(), |_| Ok(
                    path.clone()
                ))
                .is_err()
            );
            assert!(!temp.path().join("native-sdk/fixture").exists());
            assert!(!temp.path().join("outside").exists());
        }
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("link.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.add_symlink(
            "outer/link",
            "../outside",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.finish().unwrap();
        let part = Part {
            download: Download {
                url: "https://example.invalid/sdk.zip".into(),
                sha256: digest_file(&path).unwrap().sha256,
            },
            destination: "tools".into(),
            layout: Layout::Zip(1),
        };
        assert!(
            install(temp.path(), &[part], "fixture", &fixture_digest(), |_| Ok(
                path.clone()
            ))
            .is_err()
        );
    }
    #[cfg(unix)]
    #[test]
    fn cached_links_do_not_change_files_outside_the_sdk() {
        let temp = tempfile::tempdir().unwrap();
        let (path, part) = fixture(temp.path());
        let root = temp.path().join("library");
        let installed = install(
            &root,
            std::slice::from_ref(&part),
            "fixture",
            &fixture_digest(),
            |_| Ok(path.clone()),
        )
        .unwrap();
        let outside = temp.path().join("outside");
        fs::write(&outside, b"compiler").unwrap();
        fs::remove_file(installed.join("rust/bin/rustc.exe")).unwrap();
        std::os::unix::fs::symlink(&outside, installed.join("rust/bin/rustc.exe")).unwrap();
        assert!(verify(&installed, "fixture", &fixture_digest()).is_err());
        install(
            &root,
            std::slice::from_ref(&part),
            "fixture",
            &fixture_digest(),
            |_| Ok(path.clone()),
        )
        .unwrap();
        assert_eq!(fs::read(&outside).unwrap(), b"compiler");
        assert!(!fs::symlink_metadata(installed.join("rust/bin/rustc.exe"))
            .unwrap()
            .file_type()
            .is_symlink());
    }
    #[test]
    #[ignore = "official SDK extraction gate; set GAMEPKG_WINDOWS_SDK_ARCHIVES to an archive cache"]
    fn official_sdk_installation() {
        let archives = PathBuf::from(
            std::env::var_os("GAMEPKG_WINDOWS_SDK_ARCHIVES").expect("archive directory"),
        );
        let root = tempfile::Builder::new()
            .prefix("gamepkg-windows-sdk-install.")
            .tempdir()
            .unwrap();
        let installed = install(
            root.path(),
            &plan().unwrap(),
            &recipe(),
            serde_json::from_str::<serde_json::Value>(PINS).unwrap()["payload_inventory_sha256"]
                .as_str()
                .unwrap(),
            |pin| {
                let named = archives.join(pin.url.rsplit('/').next().unwrap());
                let hashed = archives.join(&pin.sha256);
                let p = if named.is_file() { named } else { hashed };
                ensure!(p.is_file(), "missing pinned SDK archive: {}", pin.url);
                Ok(p)
            },
        )
        .unwrap();
        for name in [
            "rust-1.89.0-windows-gnu/bin/rustc.exe",
            "rust-1.89.0-windows-gnu/bin/cargo.exe",
            "llvm-mingw-windows/bin/x86_64-w64-mingw32-clang.exe",
            "cmake-windows/bin/cmake.exe",
            "ninja-windows/ninja.exe",
            "SDL2/x86_64-w64-mingw32/bin/SDL2.dll",
            "vulkan-src/include/vulkan/vulkan_core.h",
            "glslang-src/CMakeLists.txt",
        ] {
            assert!(installed.join(name).is_file(), "{name}");
        }
        verify(
            &installed,
            &recipe(),
            serde_json::from_str::<serde_json::Value>(PINS).unwrap()["payload_inventory_sha256"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        println!("Verified official Windows SDK: {}", installed.display());
        // Preserve only this explicitly requested real-SDK evidence tree.
        let path = root.keep();
        println!("Retained SDK evidence: {}", path.display());
    }
}
