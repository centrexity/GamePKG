//! Publish a staging path without ever replacing an existing target.
use std::{fs, path::Path};

/// Publish `source` at `target` without ever replacing an existing target.
///
/// `renameat2(RENAME_NOREPLACE)` is atomic where the filesystem supports the
/// flag. Stacked filesystems such as ecryptfs return EINVAL for it; there the
/// target name is claimed atomically with `create_dir`, the tree is moved into
/// the claim, and the claim is removed again on failure. Neither path replaces
/// existing destination content.
pub(crate) fn move_exclusive(source: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        let from = std::ffi::CString::new(source.as_os_str().as_bytes())?;
        let to = std::ffi::CString::new(target.as_os_str().as_bytes())?;
        // Both C strings live through this synchronous call.
        let result = unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                from.as_ptr(),
                libc::AT_FDCWD,
                to.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        if result == 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        if !matches!(
            error.raw_os_error(),
            Some(libc::EINVAL | libc::ENOTSUP | libc::ENOSYS)
        ) {
            return Err(error);
        }
    }
    fs::create_dir(target)?;
    let result = move_tree(source, target).and_then(|()| fs::remove_dir_all(source));
    if result.is_err() {
        let _ = fs::remove_dir_all(target);
    }
    result
}

fn move_tree(source: &Path, target: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            fs::create_dir(&to)?;
            move_tree(&from, &to)?;
        } else if file_type.is_file() {
            if fs::hard_link(&from, &to).is_err() {
                fs::copy(&from, &to)?;
            }
        } else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "staged update contains an unsupported entry",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exclusive_move_publishes_once_and_never_replaces() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("staged");
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir(source.join("nested")).unwrap();
        std::fs::write(source.join("nested/file"), b"new").unwrap();
        let target = root.path().join("published");
        super::move_exclusive(&source, &target).unwrap();
        assert!(!source.exists());
        assert_eq!(std::fs::read(target.join("nested/file")).unwrap(), b"new");
        let second = root.path().join("staged2");
        std::fs::create_dir(&second).unwrap();
        std::fs::write(second.join("file"), b"other").unwrap();
        assert!(super::move_exclusive(&second, &target).is_err());
        assert_eq!(std::fs::read(target.join("nested/file")).unwrap(), b"new");
    }
}
