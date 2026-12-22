use crate::{
    archive::Package,
    manifest::Manifest,
    verify::{
        verify_embedded, verify_embedded_checked, verify_replacement_identity,
        verify_signed_identity,
    },
};
use anyhow::{bail, Context, Result};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn curl_command() -> Result<Command> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let windows =
            PathBuf::from(std::env::var_os("SystemRoot").context("missing Windows system folder")?);
        if !windows.is_absolute() {
            bail!("Windows system folder must be absolute");
        }
        // Do not resolve a downloaded curl.exe in the current game/library
        // directory. Windows includes this tool in its system installation.
        #[cfg(target_arch = "x86")]
        if windows.join("Sysnative/curl.exe").is_file() {
            let mut command = Command::new(windows.join("Sysnative/curl.exe"));
            command.creation_flags(0x08000000);
            return Ok(command);
        }
        let mut command = Command::new(windows.join("System32/curl.exe"));
        command.creation_flags(0x08000000);
        Ok(command)
    }
    #[cfg(not(windows))]
    {
        Ok(Command::new("curl"))
    }
}

pub fn default_root() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("GAMEPKG_HOME") {
        return Ok(PathBuf::from(path));
    }
    let settings = crate::settings::load()?;
    if !settings.library_directory.is_empty() {
        return Ok(PathBuf::from(settings.library_directory));
    }
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|p| PathBuf::from(p).join(".local/share"))
        })
        .context("set GAMEPKG_HOME to an installation directory")?;
    Ok(base.join("gamepkg"))
}
fn parsed_url(value: &str) -> Result<url::Url> {
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("invalid download URL");
    }
    let mut url = url::Url::parse(value).context("invalid download URL")?;
    if !url.username().is_empty() || url.password().is_some() {
        bail!("URL credentials are not allowed");
    }
    let normalized_host = url
        .host_str()
        .context("download URL requires a host")?
        .trim_end_matches('.')
        .to_owned();
    url.set_host(Some(&normalized_host))?;
    let host = url.host_str().context("download URL requires a host")?;
    let onion = host.ends_with(".onion");
    if onion {
        let service = host
            .trim_end_matches(".onion")
            .rsplit('.')
            .next()
            .unwrap_or("");
        if service.len() != 56
            || !service
                .bytes()
                .all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b))
        {
            bail!("a v3 onion address is required");
        }
        if !matches!(url.scheme(), "http" | "https") {
            bail!("onion downloads require HTTP or HTTPS");
        }
    } else if url.scheme() != "https" {
        bail!("ordinary download URLs must use HTTPS");
    }
    Ok(url)
}
pub fn validate_url(url: &str) -> Result<()> {
    parsed_url(url).map(|_| ())
}
fn tor_proxy() -> Result<String> {
    let value = match std::env::var("GAMEPKG_TOR_PROXY") {
        Ok(value) => value,
        Err(_) => crate::settings::load()?.tor_proxy,
    };
    let address = crate::settings::validate_proxy(&value)?;
    Ok(format!("socks5h://{address}"))
}
pub fn download(value: &str) -> Result<tempfile::NamedTempFile> {
    download_kind(value, ".gamepkg", u64::MAX)
}
pub fn download_catalog(value: &str) -> Result<tempfile::NamedTempFile> {
    download_kind(value, ".gamepkglist", 4 * 1024 * 1024)
}
pub fn download_store(value: &str) -> Result<tempfile::NamedTempFile> {
    download_kind(value, ".gamepkgstore", crate::archive::MAX_TOTAL)
}
fn download_kind(value: &str, extension: &str, limit: u64) -> Result<tempfile::NamedTempFile> {
    let fetch = |url: &str| {
        if limit == u64::MAX {
            download_with_timeout(url, limit, 900)
        } else {
            download_direct(url, limit)
        }
    };
    let url = parsed_url(value)?;
    if let Some(api) = github_release_api(&url)? {
        let metadata = download_direct(api.as_str(), 4 * 1024 * 1024)?;
        let release: serde_json::Value = serde_json::from_reader(metadata.as_file())
            .context("invalid GitHub release metadata")?;
        let asset = github_release_asset(&release, extension, limit)?;
        return fetch(&asset);
    }
    fetch(value)
}

// Repository links select the latest published release; explicit tags stay pinned.
fn github_release_api(url: &url::Url) -> Result<Option<url::Url>> {
    if url.host_str() != Some("github.com") || url.port().is_some() {
        return Ok(None);
    }
    let parts: Vec<_> = url
        .path()
        .trim_end_matches('/')
        .trim_start_matches('/')
        .split('/')
        .collect();
    let repository = matches!(parts.len(), 2)
        || (parts.len() == 4 && parts[2] == "releases" && parts[3] == "latest")
        || (parts.len() == 5 && parts[2] == "releases" && parts[3] == "tag");
    if !repository {
        return Ok(None);
    }
    if url.query().is_some() || url.fragment().is_some() {
        bail!("GitHub project URLs cannot contain a query or fragment");
    }
    for part in &parts[..2] {
        if part.is_empty()
            || !part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            || matches!(*part, "." | "..")
        {
            bail!("invalid GitHub owner or repository");
        }
    }
    let endpoint = if parts.len() == 5 {
        format!("tags/{}", parts[4])
    } else {
        "latest".to_owned()
    };
    Ok(Some(url::Url::parse(&format!(
        "https://api.github.com/repos/{}/{}/releases/{endpoint}",
        parts[0], parts[1]
    ))?))
}

fn github_release_asset(
    release: &serde_json::Value,
    extension: &str,
    limit: u64,
) -> Result<String> {
    if release.get("draft").and_then(|v| v.as_bool()) != Some(false) {
        bail!("GitHub release must be published");
    }
    let assets = release
        .get("assets")
        .and_then(|v| v.as_array())
        .context("GitHub release has no assets")?;
    let packages: Vec<_> = assets
        .iter()
        .filter(|a| {
            a.get("name")
                .and_then(|v| v.as_str())
                .is_some_and(|n| n.ends_with(extension))
        })
        .collect();
    if packages.len() != 1 {
        bail!("GitHub release must contain exactly one {extension} asset; use a direct asset URL when there are multiple matching assets");
    }
    let asset = packages[0];
    let size = asset
        .get("size")
        .and_then(|v| v.as_u64())
        .context("GitHub asset has no size")?;
    if size == 0 || size > limit {
        bail!("GitHub release asset exceeds size limit or is empty");
    }
    let value = asset
        .get("browser_download_url")
        .and_then(|v| v.as_str())
        .context("GitHub asset has no download URL")?;
    let url = parsed_url(value)?;
    if url.host_str() != Some("github.com")
        || url.port().is_some()
        || !url.path().contains("/releases/download/")
    {
        bail!("invalid GitHub release asset URL");
    }
    Ok(url.to_string())
}

pub(crate) fn download_direct(value: &str, limit: u64) -> Result<tempfile::NamedTempFile> {
    download_with_timeout(value, limit, 120)
}

#[cfg(any(windows, test))]
pub(crate) fn download_build_tool(value: &str, limit: u64) -> Result<tempfile::NamedTempFile> {
    // Official compiler archives can exceed 100 MiB. A healthy connection can
    // need longer than the ordinary package/metadata transfer deadline.
    // Keep the same protocol, redirect, size and integrity boundaries.
    download_build_tool_with(value, limit, download_with_timeout, std::thread::sleep)
}

#[derive(Debug)]
struct TransientDownload(String);
impl std::fmt::Display for TransientDownload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for TransientDownload {}

fn transient_download_status(exit: Option<i32>, status: Option<u16>) -> bool {
    exit == Some(22) && matches!(status, Some(408 | 429 | 500 | 502 | 503 | 504))
}

#[cfg(any(windows, test))]
fn download_build_tool_with(
    value: &str,
    limit: u64,
    mut fetch: impl FnMut(&str, u64, u16) -> Result<tempfile::NamedTempFile>,
    mut pause: impl FnMut(std::time::Duration),
) -> Result<tempfile::NamedTempFile> {
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    let original = parsed_url(value)?;
    let started = Instant::now();
    for attempt in 0..4 {
        let mut url = original.clone();
        // Only these host-pinned public SDK assets need a fresh release
        // redirect. Never alter arbitrary package, signed, or Tor URLs.
        if attempt > 0
            && url.host_str() == Some("github.com")
            && url.path().contains("/releases/download/")
            && url.query().is_none()
            && url.fragment().is_none()
        {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            url.query_pairs_mut()
                .append_pair("gamepkg_sdk_retry", &format!("{nonce:x}-{attempt}"));
        }
        let remaining = Duration::from_secs(900).saturating_sub(started.elapsed());
        let seconds = remaining.as_secs().clamp(1, 900) as u16;
        match fetch(url.as_str(), limit, seconds) {
            Ok(file) => return Ok(file),
            Err(error) => {
                if attempt == 3
                    || !error.is::<TransientDownload>()
                    || started.elapsed() >= Duration::from_secs(900)
                {
                    return Err(error);
                }
                pause(Duration::from_secs(1 << attempt));
            }
        }
    }
    unreachable!("bounded SDK attempts return a file or an error")
}

fn download_with_timeout(
    value: &str,
    limit: u64,
    transfer_seconds: u16,
) -> Result<tempfile::NamedTempFile> {
    let mut current = parsed_url(value)?;
    let mut tor_only = current.host_str().is_some_and(|h| h.ends_with(".onion"));
    let file = tempfile::NamedTempFile::new()?;
    for _ in 0..=5 {
        let onion = current.host_str().is_some_and(|h| h.ends_with(".onion"));
        if tor_only && !onion {
            bail!("onion downloads cannot redirect to an ordinary host");
        }
        tor_only |= onion;
        let headers = tempfile::NamedTempFile::new()?;
        // Ignore curlrc, never auto-follow redirects, and override NO_PROXY for Tor.
        let mut command = curl_command()?;
        command
            .args([
                "--disable",
                "--fail",
                "--silent",
                "--show-error",
                "--proto",
                if onion { "=http,https" } else { "=https" },
                "--connect-timeout",
                "15",
                "--max-time",
                &transfer_seconds.to_string(),
                "--user-agent",
                "GamePKG/0.1",
                "--write-out",
                "%{http_code}",
                "--dump-header",
            ])
            .arg(headers.path())
            .arg("--output")
            .arg(file.path());
        if limit != u64::MAX {
            command.args(["--max-filesize", &limit.to_string()]);
        }
        if onion {
            command.args(["--proxy", &tor_proxy()?, "--noproxy", ""]);
        }
        let output = command
            .arg("--url")
            .arg(current.as_str())
            .output()
            .context("URL downloads require curl installed")?;
        if !output.status.success() {
            let message = format!(
                "download failed{}: {}",
                if onion {
                    " through Tor (start your local Tor SOCKS proxy)"
                } else {
                    ""
                },
                String::from_utf8_lossy(&output.stderr)
            );
            let status = std::str::from_utf8(&output.stdout)
                .ok()
                .and_then(|s| s.trim().parse().ok());
            if transient_download_status(output.status.code(), status) {
                return Err(TransientDownload(message).into());
            }
            bail!(message);
        }
        if file.as_file().metadata()?.len() > limit {
            bail!("download exceeds size limit");
        }
        let status: u16 = std::str::from_utf8(&output.stdout)?
            .trim()
            .parse()
            .context("invalid HTTP status")?;
        if (200..300).contains(&status) {
            return Ok(file);
        }
        if !matches!(status, 301 | 302 | 303 | 307 | 308) {
            bail!("unexpected HTTP status {status}");
        }
        let mut data = String::new();
        fs::File::open(headers.path())?
            .take(65537)
            .read_to_string(&mut data)?;
        if data.len() > 65536 {
            bail!("redirect headers too large");
        }
        let location = data
            .lines()
            .filter_map(|l| l.split_once(':'))
            .filter(|(k, _)| k.eq_ignore_ascii_case("location"))
            .map(|(_, v)| v.trim())
            .next_back()
            .context("redirect has no Location")?;
        let next = current.join(location)?;
        current = parsed_url(next.as_str())?;
    }
    bail!("too many download redirects")
}
/// Proven identities from one strict verification. They are valid only for
/// this in-process snapshot; they are never persisted as a trust decision.
#[derive(Debug, Clone)]
pub struct VerifiedIdentity {
    pub tree_identity: String,
    pub archive_digest: String,
}
pub(crate) struct InstalledVerified {
    pub(crate) manifest: Manifest,
    pub(crate) identity: VerifiedIdentity,
    pub(crate) package: Package,
    pub(crate) snapshot: Option<tempfile::NamedTempFile>,
}
pub struct LibraryInspection {
    pub games: Vec<Manifest>,
    pub verified: BTreeMap<String, VerifiedIdentity>,
    pub rejected: Vec<(String, String)>,
}
/// Inspect each file independently for display; rejected files never supply game metadata.
pub fn inspect_library(root: &Path) -> Result<LibraryInspection> {
    inspect_library_with_policy(root, true)
}

/// List installed packages from their authenticated manifest only.
///
/// The CLI list command deliberately skips build-time source admission and
/// recipe validation. The package signature and structural checks still run,
/// but no source is scanned or compiled and no verified identity is published
/// to callers. Launch and build paths keep their strict verification.
pub fn inspect_library_for_list(root: &Path) -> Result<LibraryInspection> {
    inspect_library_with_policy(root, false)
}

fn inspect_library_with_policy(root: &Path, scan_source: bool) -> Result<LibraryInspection> {
    let mut report = LibraryInspection {
        games: Vec::new(),
        verified: BTreeMap::new(),
        rejected: Vec::new(),
    };
    for_each_installed(root, scan_source, |name, result| {
        match result {
            Ok((m, identity)) => {
                if let Some(identity) = identity {
                    report.verified.insert(m.id.clone(), identity);
                }
                report.games.push(m);
            }
            Err(error) => report.rejected.push((name, format!("{error:#}"))),
        }
        true
    })?;
    report.games.sort_by(|a, b| a.id.cmp(&b.id));
    report.rejected.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(report)
}
/// A streaming inspection lets desktop callers display each independently
/// verified package without waiting for unrelated archives.
pub(crate) fn for_each_installed(
    root: &Path,
    scan_source: bool,
    mut visit: impl FnMut(String, Result<(Manifest, Option<VerifiedIdentity>)>) -> bool,
) -> Result<()> {
    if !root.exists() {
        return Ok(());
    }
    let mut entries = fs::read_dir(root)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_unstable_by_key(|entry| entry.file_name());
    for entry in entries {
        if entry.path().extension().is_none_or(|x| x != "gamepkg") {
            continue;
        }
        let result = (|| -> Result<(Manifest, Option<VerifiedIdentity>)> {
            if entry.file_type()?.is_symlink() {
                bail!("installed package is a symlink");
            }
            let mut package = Package::open(&entry.path())?;
            let (manifest, identity) = if scan_source {
                let checked = verify_embedded_checked(&mut package)?;
                let identity = VerifiedIdentity {
                    tree_identity: hex::encode(checked.tree_identity),
                    archive_digest: package.archive_digest()?,
                };
                (checked.manifest, Some(identity))
            } else {
                (verify_signed_identity(&mut package)?, None)
            };
            if entry.file_name().to_str() != Some(&format!("{}.gamepkg", manifest.id)) {
                bail!("installed package ID mismatch");
            }
            Ok((manifest, identity))
        })();
        if !visit(entry.file_name().to_string_lossy().into_owned(), result) {
            break;
        }
    }
    Ok(())
}

/// Verify one installed game without letting unrelated damaged files block it.
pub fn installed_manifest(root: &Path, id: &str) -> Result<Manifest> {
    installed_manifest_with_policy(root, id, true)
}

/// Authenticate the installed archive for non-admission UI state only. Native
/// play authenticates once through `installed_authenticated` and reuses the
/// signed build receipt's source attestation instead of scanning source again.
pub fn installed_signed_identity(root: &Path, id: &str) -> Result<Manifest> {
    installed_manifest_with_policy(root, id, false)
}

fn installed_manifest_with_policy(root: &Path, id: &str, scan_source: bool) -> Result<Manifest> {
    if !crate::archive::valid_path(id)
        || id.len() > 200
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        bail!("invalid package ID");
    }
    let path = root.join(format!("{id}.gamepkg"));
    let metadata = fs::symlink_metadata(&path).context("package is not installed")?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        bail!("installed package must be a regular file");
    }
    let mut package = Package::open(&path)?;
    let manifest = if scan_source {
        verify_embedded(&mut package)?
    } else {
        crate::verify::verify_signed_identity(&mut package)?
    };
    if manifest.id != id {
        bail!("installed package ID mismatch");
    }
    Ok(manifest)
}

/// Authenticate one installed package on a private snapshot and retain its
/// proven identities for launch preparation in this process only. Source AST
/// admission is intentionally not repeated here; the signed native receipt
/// carries the audited source attestation.
pub(crate) fn installed_authenticated(root: &Path, id: &str) -> Result<InstalledVerified> {
    installed_snapshot_with_policy(root, id, false)
}

/// Strictly verify one installed package on a private snapshot and retain its
/// proven identities for downstream inspection and build preparation in this
/// process only.
pub(crate) fn installed_verified(root: &Path, id: &str) -> Result<InstalledVerified> {
    installed_snapshot_with_policy(root, id, true)
}

fn installed_snapshot_with_policy(
    root: &Path,
    id: &str,
    scan_source: bool,
) -> Result<InstalledVerified> {
    if !crate::archive::valid_path(id)
        || id.len() > 200
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        bail!("invalid package ID");
    }
    let path = root.join(format!("{id}.gamepkg"));
    let metadata = fs::symlink_metadata(&path).context("package is not installed")?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        bail!("installed package must be a regular file");
    }
    let (bytes, digest) = crate::files::archive_snapshot(&path)?;
    let mut package = Package::open_snapshot(bytes, digest)?;
    let checked = if scan_source {
        verify_embedded_checked(&mut package)?
    } else {
        crate::verify::verify_embedded_authenticated_checked(&mut package)?
    };
    if checked.manifest.id != id {
        bail!("installed package ID mismatch");
    }
    let identity = VerifiedIdentity {
        tree_identity: hex::encode(checked.tree_identity),
        archive_digest: package.archive_digest()?,
    };
    Ok(InstalledVerified {
        manifest: checked.manifest,
        identity,
        package,
        snapshot: None,
    })
}

pub fn list(root: &Path) -> Result<Vec<Manifest>> {
    let report = inspect_library(root)?;
    if let Some((name, error)) = report.rejected.first() {
        bail!("installed package {name} rejected: {error}");
    }
    Ok(report.games)
}
pub(crate) struct LibraryChange {
    path: PathBuf,
    handle: Option<fs::File>,
}
impl LibraryChange {
    pub(crate) fn acquire(root: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        let path = root.join(".install-lock");
        let handle = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .context("another library change is active; if interrupted, remove .install-lock")?;
        Ok(Self {
            path,
            handle: Some(handle),
        })
    }
}
impl Drop for LibraryChange {
    fn drop(&mut self) {
        self.handle.take();
        let _ = fs::remove_file(&self.path);
    }
}
pub fn install(root: &Path, path: &Path, approve_creator: bool) -> Result<Manifest> {
    let _lock = LibraryChange::acquire(root)?;
    // Snapshot bytes so verification and publication operate on the same file.
    let mut snapshot = tempfile::NamedTempFile::new_in(root)?;
    std::io::copy(
        &mut crate::files::open_regular(path, u64::MAX, true)?,
        snapshot.as_file_mut(),
    )?;
    snapshot.flush()?;
    let mut package = Package::open(snapshot.path())?;
    let m = verify_embedded(&mut package)?;
    package.resolve_shared_assets(root)?;
    let target = root.join(format!("{}.gamepkg", m.id));
    if target.exists() {
        if fs::symlink_metadata(&target)?.file_type().is_symlink() {
            bail!("installed package is a symlink");
        }
        let old = verify_replacement_identity(&mut Package::open(&target)?)?;
        if old.creator_key != m.creator_key {
            bail!("update creator key differs from installed creator");
        }
        if old.id != m.id
            || semver::Version::parse(&m.version)? <= semver::Version::parse(&old.version)?
        {
            bail!("update must have same ID and a higher version");
        }
    } else if !approve_creator {
        bail!(
            "first install requires creator approval: {} ({})",
            m.id,
            crate::verify::digest(&hex::decode(&m.creator_key)?)
        );
    }
    snapshot.as_file().sync_all()?;
    crate::integrity::retain_package(root, &m, snapshot.path())?;
    snapshot.persist(&target).map_err(|e| e.error)?;
    Ok(m)
}

fn installed_replacement_identity(
    root: &Path,
    id: &str,
) -> Result<crate::verify::ReplacementIdentity> {
    if !crate::archive::valid_path(id)
        || id.len() > 200
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        bail!("invalid package ID");
    }
    let path = root.join(format!("{id}.gamepkg"));
    if !fs::symlink_metadata(&path)
        .context("package is not installed")?
        .is_file()
    {
        bail!("installed package must be a regular file");
    }
    let identity = verify_replacement_identity(&mut Package::open(&path)?)?;
    anyhow::ensure!(identity.id == id, "installed package ID mismatch");
    Ok(identity)
}
pub fn update(root: &Path, id: &str) -> Result<Manifest> {
    let old = installed_replacement_identity(root, id)?;
    let url = old.update_url.context("package has no update URL")?;
    let downloaded = download(&url)?;
    let candidate = verify_embedded(&mut Package::open(downloaded.path())?)?;
    if candidate.id != id {
        bail!("update URL returned a different package ID");
    }
    install(root, downloaded.path(), false)
}

/// Stage an available update without installing or modifying the current game.
pub fn check_update(root: &Path, id: &str) -> Result<Option<(Manifest, tempfile::NamedTempFile)>> {
    let old = installed_replacement_identity(root, id)?;
    let url = old.update_url.context("package has no update URL")?;
    let file = download(&url)?;
    let candidate = verify_embedded(&mut Package::open(file.path())?)?;
    if candidate.id != old.id {
        bail!("update URL returned a different package ID");
    }
    if candidate.creator_key != old.creator_key {
        bail!("update creator key differs from installed creator");
    }
    if semver::Version::parse(&candidate.version)? < semver::Version::parse(&old.version)? {
        bail!("update URL returned an older version");
    }
    if candidate.version == old.version {
        return Ok(None);
    }
    Ok(Some((candidate, file)))
}

#[cfg(test)]
mod github_tests {
    use super::*;
    #[test]
    fn sdk_retries_transient_http_errors_with_fresh_release_redirects() {
        let original = "https://github.com/vendor/sdk/releases/download/v1/compiler.zip";
        let mut requests = Vec::new();
        let mut waits = Vec::new();
        let file = download_build_tool_with(
            original,
            123,
            |url, limit, seconds| {
                requests.push(url.to_owned());
                assert_eq!(limit, 123);
                assert!((1..=900).contains(&seconds));
                if requests.len() < 3 {
                    Err(TransientDownload("temporary gateway failure".into()).into())
                } else {
                    Ok(tempfile::NamedTempFile::new()?)
                }
            },
            |delay| waits.push(delay.as_secs()),
        )
        .unwrap();
        assert_eq!(requests[0], original);
        assert_eq!(waits, [1, 2]);
        for request in &requests[1..] {
            let url = parsed_url(request).unwrap();
            assert_eq!(url.host_str(), Some("github.com"));
            assert_eq!(url.path(), "/vendor/sdk/releases/download/v1/compiler.zip");
            assert_eq!(url.query_pairs().count(), 1);
            assert_eq!(url.query_pairs().next().unwrap().0, "gamepkg_sdk_retry");
        }
        assert_ne!(requests[1], requests[2]);
        assert_eq!(file.as_file().metadata().unwrap().len(), 0);
    }

    #[test]
    fn sdk_retry_budget_is_bounded_and_permanent_errors_stop_immediately() {
        for transient in [false, true] {
            let mut attempts = 0;
            let result = download_build_tool_with(
                "https://github.com/vendor/sdk/releases/download/v1/compiler.zip",
                123,
                |_, _, _| {
                    attempts += 1;
                    if transient {
                        Err(TransientDownload("gateway failure".into()).into())
                    } else {
                        bail!("certificate, protocol, size or authorization failure")
                    }
                },
                |_| {},
            );
            assert!(result.is_err());
            assert_eq!(attempts, if transient { 4 } else { 1 });
        }
    }

    #[test]
    fn sdk_retries_do_not_change_signed_queries_other_hosts_or_tor_urls() {
        for original in [
            "https://static.rust-lang.org/dist/component.tar.xz",
            "https://github.com/vendor/sdk/releases/download/v1/compiler.zip?signature=keep",
            "http://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.onion/compiler.zip?signature=keep",
        ] {
            let mut attempts = 0;
            download_build_tool_with(
                original,
                123,
                |url, _, _| {
                    assert_eq!(url, original);
                    attempts += 1;
                    if attempts == 1 {
                        Err(TransientDownload("gateway failure".into()).into())
                    } else {
                        Ok(tempfile::NamedTempFile::new()?)
                    }
                },
                |_| {},
            )
            .unwrap();
            assert_eq!(attempts, 2);
        }
    }

    #[test]
    fn sdk_retry_classification_preserves_integrity_and_transport_failures() {
        for status in [408, 429, 500, 502, 503, 504] {
            assert!(transient_download_status(Some(22), Some(status)));
        }
        for status in [0, 200, 301, 400, 401, 403, 404, 413] {
            assert!(!transient_download_status(Some(22), Some(status)));
        }
        for code in [0, 1, 28, 35, 60, 63] {
            assert!(!transient_download_status(Some(code), Some(504)));
        }
        assert!(!transient_download_status(None, None));
        let mut called = false;
        assert!(download_build_tool_with(
            "http://ordinary.example/compiler.zip",
            123,
            |_, _, _| {
                called = true;
                unreachable!()
            },
            |_| {},
        )
        .is_err());
        assert!(!called);
    }

    #[test]
    fn repository_latest_tag_and_direct_asset_urls() {
        for (source, endpoint) in [
            ("https://github.com/creator/game/", "latest"),
            ("https://github.com/creator/game/releases/latest", "latest"),
            (
                "https://github.com/creator/game/releases/tag/v1.2.3",
                "tags/v1.2.3",
            ),
        ] {
            assert_eq!(
                github_release_api(&parsed_url(source).unwrap())
                    .unwrap()
                    .unwrap()
                    .as_str(),
                format!("https://api.github.com/repos/creator/game/releases/{endpoint}")
            );
        }
        assert!(github_release_api(
            &parsed_url("https://github.com/creator/game/releases/download/v1/game.gamepkg")
                .unwrap()
        )
        .unwrap()
        .is_none());
        assert!(github_release_api(
            &parsed_url("https://github.com/creator/game?token=secret").unwrap()
        )
        .is_err());
        assert!(github_release_api(
            &parsed_url("https://github.com.evil.test/creator/game").unwrap()
        )
        .unwrap()
        .is_none());
    }
    #[test]
    fn published_single_bounded_package_required() {
        let mut release = serde_json::json!({"draft": false, "assets": [{"name": "game.gamepkg", "size": 123, "browser_download_url": "https://github.com/creator/game/releases/download/v1/game.gamepkg"}, {"name": "README.txt"}]});
        assert!(github_release_asset(&release, ".gamepkg", crate::archive::MAX_TOTAL).is_ok());
        release["assets"][0]["size"] = serde_json::json!(crate::archive::MAX_TOTAL + 1);
        assert!(github_release_asset(&release, ".gamepkg", crate::archive::MAX_TOTAL).is_err());
        assert!(github_release_asset(&release, ".gamepkg", u64::MAX).is_ok());
        release["assets"][0]["size"] = serde_json::json!(123);
        release["assets"][0]["browser_download_url"] =
            serde_json::json!("https://evil.test/game.gamepkg");
        assert!(github_release_asset(&release, ".gamepkg", crate::archive::MAX_TOTAL).is_err());
        release["assets"] = serde_json::json!([]);
        assert!(github_release_asset(&release, ".gamepkg", crate::archive::MAX_TOTAL).is_err());
        release["assets"] = serde_json::json!([{"name":"a.gamepkg"}, {"name":"b.gamepkg"}]);
        assert!(github_release_asset(&release, ".gamepkg", crate::archive::MAX_TOTAL).is_err());
        release["draft"] = serde_json::json!(true);
        assert!(github_release_asset(&release, ".gamepkg", crate::archive::MAX_TOTAL).is_err());
    }
}
