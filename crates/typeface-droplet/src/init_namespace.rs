use mount::{Mount, MountNamespace, MountTable};

use crate::{DocumentKind, DropletError, Log, RootAccess};

/// The mount namespace of init, which zygote, and through it every application and
/// system_server, descends from. Every mount of the engine is made there.
///
/// Entering a mount namespace changes the namespace of the calling thread, which the kernel
/// allows only to a process that shares its file system attributes with no other thread: the
/// engine is single-threaded.
pub struct InitNamespace;

impl InitNamespace {
    /// The most generated documents that may be stacked at one path. Each detach removes one;
    /// a path that still shows a generated document after this many is not one the engine can
    /// clean up, and is reported instead of being detached for ever.
    pub const MAX_STACKED: usize = 64;

    /// Moves the engine into the mount namespace of init. Requires root.
    pub fn enter() -> Result<MountNamespace, DropletError> {
        RootAccess::require()?;
        let namespace = MountNamespace::init().map_err(|error| DropletError::io("open the mount namespace of init", error))?;
        namespace.enter().map_err(|error| DropletError::io("enter the mount namespace of init", error))?;
        Ok(namespace)
    }

    /// The mounts of the namespace the engine is in.
    pub fn mount_table() -> Result<MountTable, DropletError> {
        MountTable::current().map_err(|error| DropletError::io("read mountinfo", error))
    }

    /// Detaches every generated document from the system documents, in the mount namespace of
    /// init. Returns how many mounts were detached; a failure is logged, as the callers are on
    /// their way to undo something and must go on.
    pub fn detach_documents(log: &mut Log) -> usize {
        match InitNamespace::enter().and_then(|_| InitNamespace::detach_generated()) {
            Ok(detached) => detached,
            Err(error) => {
                log.error(error.to_string());
                0
            }
        }
    }

    /// Detaches, in the current mount namespace, every mount that shows a generated document.
    /// Generated documents may be stacked; they are removed topmost first.
    pub fn detach_generated() -> Result<usize, DropletError> {
        let mut detached = 0;
        for kind in DocumentKind::ALL {
            let mut stacked = 0;
            while kind.shows_generated(&InitNamespace::mount_table()?) {
                if stacked == InitNamespace::MAX_STACKED {
                    return Err(DropletError::Refused(format!("{} still shows a generated document after {stacked} were detached", kind.path().display())));
                }
                Mount::detach(&kind.mount_point())?;
                stacked += 1;
                detached += 1;
            }
        }
        Ok(detached)
    }
}
