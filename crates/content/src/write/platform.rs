//! The file facts safe writing relies on, per platform.
//!
//! Unix: device and inode, permission bits, owner and group, link count, `rename` over the target and a
//! directory `fsync`. Windows: volume serial number and file index, the read-only attribute standing in
//! for the permission bits, `ReplaceFileW` (which carries the replaced file's ACL, attributes and streams
//! over to the new bytes, as keeping owner and group does on Unix), and no directory `fsync` (NTFS journals
//! the rename itself). The 64-bit file index is unique on NTFS; ReFS's 128-bit IDs may collide in it.
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::Path,
};

#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

/// Device and file number of an opened file, for [`super::TargetIdentity`].
#[cfg(unix)]
pub(super) fn key(_file: &File, meta: &fs::Metadata) -> io::Result<(u64, u64)> {
    Ok((meta.dev(), meta.ino()))
}

#[cfg(windows)]
pub(super) fn key(file: &File, _meta: &fs::Metadata) -> io::Result<(u64, u64)> {
    windows::by_handle(file).map(|info| windows::key(&info))
}

/// Device and file number of what `path` names, symlinks followed.
pub fn file_key(path: &Path) -> io::Result<(u64, u64)> {
    #[cfg(unix)]
    {
        let meta = fs::metadata(path)?;
        Ok((meta.dev(), meta.ino()))
    }
    #[cfg(windows)]
    {
        windows::by_handle(&windows::open_attributes(path)?).map(|info| windows::key(&info))
    }
}

/// How many names the opened file has.
#[cfg(unix)]
pub(super) fn links(_file: &File, meta: &fs::Metadata) -> io::Result<u64> {
    Ok(meta.nlink())
}

#[cfg(windows)]
pub(super) fn links(file: &File, _meta: &fs::Metadata) -> io::Result<u64> {
    windows::by_handle(file).map(|info| u64::from(info.nNumberOfLinks))
}

/// How many names the file at `path` has, symlinks followed; `meta` is its metadata.
pub(super) fn path_links(path: &Path, meta: &fs::Metadata) -> io::Result<u64> {
    #[cfg(unix)]
    {
        let _ = path;
        Ok(meta.nlink())
    }
    #[cfg(windows)]
    {
        links(&windows::open_attributes(path)?, meta)
    }
}

/// The permission bits (Unix) or, on Windows, `0o444` for a read-only file and `0o666` otherwise.
pub fn mode(meta: &fs::Metadata) -> u32 {
    #[cfg(unix)]
    {
        meta.mode() & 0o7777
    }
    #[cfg(windows)]
    {
        if meta.permissions().readonly() { 0o444 } else { 0o666 }
    }
}

/// Gives the open file `mode`. Windows has only the read-only attribute: set when `mode` grants no write.
pub(super) fn set_mode(file: &File, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        file.set_permissions(fs::Permissions::from_mode(mode))
    }
    #[cfg(windows)]
    {
        let mut permissions = file.metadata()?.permissions();
        let readonly = mode & 0o222 == 0;
        if permissions.readonly() == readonly { return Ok(()); }
        permissions.set_readonly(readonly);
        file.set_permissions(permissions)
    }
}

/// What a replacement must keep besides the mode: owner and group on Unix. Windows carries the ACL over
/// in [`replace`], so there is nothing further to compare.
pub(super) fn owner(meta: &fs::Metadata) -> (u32, u32) {
    #[cfg(unix)]
    {
        (meta.uid(), meta.gid())
    }
    #[cfg(windows)]
    {
        let _ = meta;
        (0, 0)
    }
}

/// Gives the temp `file` the original's owner and group, or `false` when a rename would change them.
pub(super) fn adopt_owner(file: &File, original: &fs::Metadata) -> io::Result<bool> {
    #[cfg(unix)]
    {
        let ours = file.metadata()?;
        if ours.uid() != original.uid() {
            return Ok(false);
        }
        Ok(ours.gid() == original.gid() || std::os::unix::fs::fchown(file, None, Some(original.gid())).is_ok())
    }
    #[cfg(windows)]
    {
        let _ = (file, original);
        Ok(true)
    }
}

/// Options for a file only its owner may read or write: mode 0600 on Unix. On Windows a new file takes its
/// folder's inherited ACL, as it does for any program; per-user folders are private by that inheritance.
pub fn private_file_options() -> OpenOptions {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    options.mode(0o600);
    options
}

/// A folder builder giving new folders mode 0700 on Unix (existing ones keep theirs); see [`private_file_options`].
pub fn private_dir_builder() -> fs::DirBuilder {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
}

/// The path a Git symlink blob names. Windows: its UTF-8, with Git's `/` separators made `\\`, as Git for
/// Windows writes them; a target that is not UTF-8 is refused there.
pub fn git_link_target(bytes: Vec<u8>) -> Result<std::path::PathBuf, String> {
    #[cfg(unix)]
    {
        Ok(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(bytes).into())
    }
    #[cfg(windows)]
    {
        String::from_utf8(bytes).map(|target| target.replace('/', "\\").into()).map_err(|_| "This symbolic link's target is not valid UTF-8, which Windows cannot store".to_string())
    }
}

/// Creates `path`, which must not exist, writable only by its owner until [`set_mode`] (Unix).
pub(super) fn create_new(path: &Path, private: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(if private { 0o600 } else { 0o666 });
    #[cfg(windows)]
    let _ = private; // a new file takes its directory's inherited ACL, the Windows counterpart of the umask
    options.open(path)
}

/// Opens an existing regular file for `write` without following a final symlink and, on Unix, without
/// blocking on a FIFO. On Windows a reparse point opens as itself, so its type check rejects it.
pub(super) fn open_nofollow(path: &Path, write: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(write);
    #[cfg(unix)]
    options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path)
}

/// Puts the prepared temp at `target`, an existing file, in one step, and returns the installed file open.
/// Windows replaces no file that this process holds open (a sharing violation): the temp's handle closes
/// first, and the installed file is reopened and must be the temp's own (its file index survives
/// `ReplaceFileW`), so a file swapped in meanwhile is reported, never taken for the save. Callers also close
/// their handle on the original before this on Windows.
pub(super) fn install(tmp: tempfile::NamedTempFile, target: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        fs::rename(tmp.path(), target)?;
        Ok(tmp.into_file())
    }
    #[cfg(windows)]
    {
        let meta = tmp.as_file().metadata()?;
        let ours = key(tmp.as_file(), &meta)?;
        let tmp = tmp.into_temp_path();
        windows::replace(&tmp, target)?;
        // Gone from its temp name: nothing for the drop to remove.
        drop(tmp);
        let installed = windows::open_attributes(target)?;
        if key(&installed, &installed.metadata()?)? != ours {
            return Err(io::Error::other("another file took the saved file's place as it was installed"));
        }
        Ok(installed)
    }
}

/// `fsync` of `path`'s directory, so a rename survives a crash. Windows has no directory flush to ask for.
pub(super) fn sync_parent(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(super::parent(path))?.sync_all()
    }
    #[cfg(windows)]
    {
        let _ = path;
        Ok(())
    }
}

/// A symlink at `at` to `target`. Windows distinguishes file and folder links (and may refuse both
/// without Developer Mode); a target that resolves to a folder gets a folder link.
pub(super) fn symlink(target: &Path, at: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, at)
    }
    #[cfg(windows)]
    {
        if super::parent(at).join(target).is_dir() {
            std::os::windows::fs::symlink_dir(target, at)
        } else {
            std::os::windows::fs::symlink_file(target, at)
        }
    }
}

/// Renames `from` to `to`, refusing when anything is at `to` in the same step.
pub(super) fn rename_noclobber(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a path holds a NUL byte"));
        let (from, to) = (c(from)?, c(to)?);
        #[allow(unsafe_code)]
        #[cfg(target_os = "linux")]
        // SAFETY: both paths are NUL-terminated strings that outlive the call; the kernel copies them.
        let done = unsafe { libc::renameat2(libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), libc::RENAME_NOREPLACE) };
        #[allow(unsafe_code)]
        #[cfg(target_os = "macos")]
        // SAFETY: both paths are NUL-terminated strings that outlive the call; the kernel copies them.
        let done = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
        if done == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }
    #[cfg(windows)]
    {
        windows::move_noreplace(from, to)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (from, to);
        Err(io::Error::new(io::ErrorKind::Unsupported, "this platform has no rename that refuses to replace"))
    }
}

#[cfg(windows)]
#[allow(unsafe_code)] // the Win32 calls behind the functions above
mod windows {
    use std::{
        fs::{File, OpenOptions},
        io,
        os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
        path::Path,
    };
    use windows_sys::Win32::{
        Foundation::ERROR_UNABLE_TO_MOVE_REPLACEMENT_2,
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle, MoveFileExW,
            ReplaceFileW,
        },
    };

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Opens `path` for its attributes only, as `fs::metadata` does: no sharing conflict with other
    /// openers, and folders open too.
    pub(super) fn open_attributes(path: &Path) -> io::Result<File> {
        OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)
    }

    pub(super) fn by_handle(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
        // SAFETY: an all-zero BY_HANDLE_FILE_INFORMATION is valid (plain integers and FILETIMEs).
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the handle is open for the duration of the call and `info` is a writable struct of the right type.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info)
    }

    pub(super) fn key(info: &BY_HANDLE_FILE_INFORMATION) -> (u64, u64) {
        (u64::from(info.dwVolumeSerialNumber), u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow))
    }

    /// `ReplaceFileW` with a backup name: without one, a failed final rename leaves the target deleted.
    /// The backup is a fresh name beside the target, removed once the replacement is in place, and moved
    /// back when the replacement could not take the target's name.
    pub(super) fn replace(tmp: &Path, target: &Path) -> io::Result<()> {
        let backup = tempfile::Builder::new().prefix(".lenz-").suffix(".lenz~").tempfile_in(super::super::parent(target))?.into_temp_path();
        // Only the name is wanted: ReplaceFileW gives it to the original.
        std::fs::remove_file(&backup)?;
        let (target_w, tmp_w, backup_w) = (wide(target), wide(tmp), wide(&backup));
        // SAFETY: the three paths are NUL-terminated UTF-16 strings that outlive the call; the optional pointers are null.
        let done = unsafe { ReplaceFileW(target_w.as_ptr(), tmp_w.as_ptr(), backup_w.as_ptr(), 0, std::ptr::null(), std::ptr::null()) };
        if done != 0 {
            drop(backup); // the original's bytes, now under the backup name
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_UNABLE_TO_MOVE_REPLACEMENT_2 as i32) {
            // The original sits under the backup name; put it back, or keep it there rather than delete it.
            if move_noreplace(&backup, target).is_err() {
                let kept = backup.keep().map(|p| p.display().to_string()).unwrap_or_default();
                return Err(io::Error::new(error.kind(), format!("{error}; the original file was kept as {kept}")));
            }
            return Err(error);
        }
        Err(error)
    }

    pub(super) fn move_noreplace(from: &Path, to: &Path) -> io::Result<()> {
        let (from, to) = (wide(from), wide(to));
        // SAFETY: both paths are NUL-terminated UTF-16 strings that outlive the call. No MOVEFILE_REPLACE_EXISTING:
        // an existing `to` fails the call.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }
}
