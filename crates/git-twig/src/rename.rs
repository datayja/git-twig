//! Renames that refuse an occupied destination atomically, for files, symbolic
//! links and directories alike. A path that appears after a check must make the
//! rename fail, never be replaced. specs/staging_lifecycle.spock, RFD0025.
use anyhow::{Context, Result};
use std::{fs, io, path::Path};

/// As `exclusive` where the filesystem refuses an occupied destination
/// atomically. Where it cannot (NFS, FUSE such as ntfs-3g, FAT), a check just
/// before a plain rename, which a writer racing it can still beat. Adoption,
/// which moves whole checkouts, uses `exclusive` and refuses there instead.
pub(crate) fn exclusive_where_supported(from: &Path, to: &Path) -> Result<()> {
    checked_where_unsupported(exclusive(from, to), from, to)
}

fn checked_where_unsupported(attempt: Result<()>, from: &Path, to: &Path) -> Result<()> {
    let Err(error) = attempt else {
        return Ok(());
    };
    if !unsupported(&error) {
        return Err(error);
    }
    crate::trace("no-replace rename unsupported here: checking the destination, then renaming");
    if fs::symlink_metadata(to).is_ok() {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists)).context("destination exists");
    }
    // semguard: -no-replacing-rename -- the filesystem has no no-replace rename; checked just above
    fs::rename(from, to).context("rename failed")
}

/// The filesystem, or the kernel, has no no-replace rename.
fn unsupported(error: &anyhow::Error) -> bool {
    let Some(code) = error
        .downcast_ref::<io::Error>()
        .and_then(io::Error::raw_os_error)
    else {
        return false;
    };
    #[cfg(target_os = "linux")]
    return [libc::EINVAL, libc::ENOSYS, libc::EOPNOTSUPP].contains(&code);
    #[cfg(target_os = "macos")]
    return [libc::ENOTSUP, libc::EINVAL].contains(&code);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = code;
        false
    }
}

#[cfg(windows)]
pub(crate) fn exclusive(from: &Path, to: &Path) -> Result<()> {
    crate::windows::rename_exclusive(from, to).context("atomic no-replace rename failed")
}

#[cfg(unix)]
pub(crate) fn exclusive(from: &Path, to: &Path) -> Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both paths are NUL-terminated and outlive the call; the system
    // call only reads them, and atomically refuses an occupied destination.
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    // The raw system call, because musl 1.2.5 (Rust's static Linux targets)
    // and glibc before 2.28 have no renameat2 wrapper to link.
    // SAFETY: as above; AT_FDCWD resolves both paths like rename(2).
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let result = {
        let _ = (from, to);
        anyhow::bail!("atomic no-replace rename unavailable")
    };
    if result != 0 {
        return Err(std::io::Error::last_os_error()).context("atomic no-replace rename failed");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io, path::PathBuf};

    fn scratch(name: &str) -> Result<PathBuf> {
        let root = std::env::temp_dir().join(format!("twig-rename-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root)?;
        Ok(root)
    }

    fn refused(result: Result<()>) -> bool {
        result.is_err_and(|error| {
            error
                .downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::AlreadyExists)
        })
    }

    #[test]
    fn moves_files_and_directories_to_vacant_paths() -> Result<()> {
        let root = scratch("vacant")?;
        fs::write(root.join("file"), "staged\n")?;
        fs::create_dir(root.join("dir"))?;
        exclusive(&root.join("file"), &root.join("moved-file"))?;
        exclusive(&root.join("dir"), &root.join("moved-dir"))?;
        assert_eq!(fs::read(root.join("moved-file"))?, b"staged\n");
        assert!(root.join("moved-dir").is_dir());
        assert!(!root.join("file").exists() && !root.join("dir").exists());
        fs::remove_dir_all(&root)?;
        Ok(())
    }

    /// NFS, FUSE and FAT reject the no-replace flag: installation still
    /// moves into a vacant path, and refuses one already occupied.
    #[cfg(unix)]
    #[test]
    fn filesystems_without_no_replace_renames_check_first() -> Result<()> {
        let root = scratch("unsupported")?;
        let unsupported = || -> Result<()> {
            Err(io::Error::from_raw_os_error(libc::EINVAL)).context("no-replace rename failed")
        };
        fs::write(root.join("staged"), "staged\n")?;
        fs::write(root.join("theirs"), "theirs\n")?;
        assert!(refused(checked_where_unsupported(
            unsupported(),
            &root.join("staged"),
            &root.join("theirs")
        )));
        assert_eq!(fs::read(root.join("theirs"))?, b"theirs\n");
        checked_where_unsupported(unsupported(), &root.join("staged"), &root.join("moved"))?;
        assert_eq!(fs::read(root.join("moved"))?, b"staged\n");
        // Any other failure stays a failure.
        let denied = Err(io::Error::from_raw_os_error(libc::EACCES)).context("denied");
        assert!(checked_where_unsupported(denied, &root.join("moved"), &root.join("x")).is_err());
        assert!(!root.join("x").exists());
        fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn never_replaces_what_is_already_there() -> Result<()> {
        let root = scratch("occupied")?;
        fs::write(root.join("staged"), "staged\n")?;
        fs::create_dir(root.join("staged-dir"))?;
        fs::write(root.join("theirs"), "theirs\n")?;
        fs::create_dir(root.join("their-dir"))?;
        fs::write(root.join("their-dir/keep"), "keep\n")?;
        fs::create_dir(root.join("their-empty-dir"))?;
        assert!(refused(exclusive(
            &root.join("staged"),
            &root.join("theirs")
        )));
        assert!(refused(exclusive(
            &root.join("staged"),
            &root.join("their-dir")
        )));
        // An empty directory is what plain rename(2) would replace silently.
        assert!(refused(exclusive(
            &root.join("staged-dir"),
            &root.join("their-empty-dir")
        )));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("theirs", root.join("their-link"))?;
            assert!(refused(exclusive(
                &root.join("staged"),
                &root.join("their-link")
            )));
            assert_eq!(
                fs::read_link(root.join("their-link"))?,
                PathBuf::from("theirs")
            );
        }
        assert_eq!(fs::read(root.join("theirs"))?, b"theirs\n");
        assert_eq!(fs::read(root.join("their-dir/keep"))?, b"keep\n");
        assert_eq!(fs::read(root.join("staged"))?, b"staged\n");
        assert!(root.join("staged-dir").is_dir());
        fs::remove_dir_all(&root)?;
        Ok(())
    }
}
