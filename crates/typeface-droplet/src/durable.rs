use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::DropletError;

/// Replaces files so that a crash or a power loss leaves either the old content or the new one,
/// never a part of the new one or an empty file.
///
/// The new content is written to `<file>.tmp` beside the file, given its mode (and anything
/// else the caller sets on it), synced, renamed over the file, and the directory is synced so
/// that the rename itself survives. A rename alone may leave an empty file on f2fs after a power
/// loss, as the application found for its own files.
pub struct DurableFile;

impl DurableFile {
    /// The permissions of a file while it is written.
    pub const WRITING_MODE: u32 = 0o600;

    /// The temporary file `path` is written through.
    pub fn temporary(path: &Path) -> PathBuf {
        let mut name = path.file_name().map(OsString::from).unwrap_or_default();
        name.push(".tmp");
        path.with_file_name(name)
    }

    /// Replaces `path` with `data`, with the permissions `mode`. `prepare` is called on the
    /// temporary file before it replaces `path`, to label it for example; if it fails, `path`
    /// is left as it was.
    pub fn write(path: &Path, data: &[u8], mode: u32, prepare: impl FnOnce(&Path) -> Result<(), DropletError>) -> Result<(), DropletError> {
        let temporary = DurableFile::temporary(path);
        let result = DurableFile::fill(&temporary, data, mode).and_then(|()| prepare(&temporary)).and_then(|()| DurableFile::rename(&temporary, path));
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    /// Writes `data` to a new file at `path` with the permissions `mode`, and syncs it.
    ///
    /// The file is readable and writable by its owner only until `data` is written whole, and
    /// gets `mode` after that: a part of a boot script left by a crash is never executable, as
    /// root managers run every executable file of their script directories.
    pub fn fill(path: &Path, data: &[u8], mode: u32) -> Result<(), DropletError> {
        let set_mode = |file: &File, mode: u32| {
            file.set_permissions(fs::Permissions::from_mode(mode)).map_err(|error| DropletError::io_at("set the mode of", path, error))
        };
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(DurableFile::WRITING_MODE)
            .open(path)
            .map_err(|error| DropletError::io_at("create", path, error))?;
        // An earlier file keeps its own mode, which may be executable.
        set_mode(&file, DurableFile::WRITING_MODE)?;
        file.write_all(data).map_err(|error| DropletError::io_at("write", path, error))?;
        // The mode given at creation would be reduced by the umask; it is set afterwards whole.
        set_mode(&file, mode)?;
        file.sync_all().map_err(|error| DropletError::io_at("write", path, error))
    }

    /// Renames the synced file `from` over `to`, and syncs the directory of `to`. Once the
    /// rename succeeded, `to` holds the new content: a failure to sync the directory afterwards
    /// is not reported, as it would tell a replacement that took place as one that failed.
    pub fn rename(from: &Path, to: &Path) -> Result<(), DropletError> {
        fs::rename(from, to).map_err(|error| DropletError::io_at("rename", from, error))?;
        let _ = DurableFile::sync_directory(to.parent().unwrap_or(Path::new("/")));
        Ok(())
    }

    /// Syncs a directory, so that the entries created, renamed or removed in it are durable.
    pub fn sync_directory(directory: &Path) -> io::Result<()> {
        let directory = if directory.as_os_str().is_empty() { Path::new(".") } else { directory };
        File::open(directory)?.sync_all()
    }
}
