use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{DropletError, DurableFile, FontStore, Log};

/// What the engine changed outside its store that does not undo itself, so that removing the
/// engine (`Engine::uninstall`) leaves the device as it was before it was installed
/// (`journal.json` of the store).
///
/// Most changes are recorded where they are made, with what to restore: disabled components in
/// the state, mounts and documents by the boot that clears them. The journal records the rest:
/// the directories of boot scripts the engine created because the root manager had none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Journal {
    /// Directories outside the store that did not exist until the engine created them.
    pub created_directories: Vec<PathBuf>,
}

impl Journal {
    pub const FILE_MODE: u32 = 0o600;

    pub fn path(store: &FontStore) -> PathBuf {
        store.root.join("journal.json")
    }

    /// The journal of `store`; an empty one when there is none. A journal that cannot be decoded
    /// is an error: an empty one in its place would forget what must be undone.
    pub fn load(store: &FontStore) -> Result<Journal, DropletError> {
        let path = Journal::path(store);
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).map_err(|error| DropletError::Refused(format!("{} cannot be read: {error}", path.display()))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Journal::default()),
            Err(error) => Err(DropletError::io_at("read", &path, error)),
        }
    }

    pub fn save(&self, store: &FontStore) -> Result<(), DropletError> {
        let text = serde_json::to_string_pretty(self).map_err(|error| DropletError::io("serialize the journal", io::Error::other(error)))?;
        DurableFile::write(&Journal::path(store), text.as_bytes(), Journal::FILE_MODE, |_| Ok(()))
    }

    /// Creates `directory` with `mode` when it does not exist, recording it in the journal of
    /// `store` before it is created, so that a crash in between never leaves a directory the
    /// journal does not know. A directory that exists is left as it is and not recorded.
    pub fn create_directory(store: &FontStore, directory: &Path, mode: u32) -> Result<(), DropletError> {
        if directory.is_dir() {
            return Ok(());
        }
        store.prepare()?;
        let mut journal = Journal::load(store)?;
        if !journal.created_directories.iter().any(|recorded| recorded == directory) {
            journal.created_directories.push(directory.to_path_buf());
            journal.save(store)?;
        }
        fs::create_dir_all(directory).map_err(|error| DropletError::io_at("create", directory, error))?;
        fs::set_permissions(directory, <fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(mode))
            .map_err(|error| DropletError::io_at("set the mode of", directory, error))
    }

    /// Removes the directories the engine created, each only while it is empty: a root manager or
    /// another module may have put files there since, which stay with their directory.
    pub fn restore(&self, log: &mut Log) {
        for directory in self.created_directories.iter().rev() {
            match fs::remove_dir(directory) {
                Ok(()) => log.info(format!("removed {}, which the engine had created", directory.display())),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => log.info(format!("kept {}, which the engine had created: something else uses it now", directory.display())),
            }
        }
    }
}
