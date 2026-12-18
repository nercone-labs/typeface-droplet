use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use android::{ControlGroup, ProcessInfo};
use serde::Serialize;

use crate::{DropletError, FontStore};

/// The process the service script of the boot hook starts at every boot
/// (`typeface-droplet service --package <application>`): once the system has started, it applies
/// the configuration if the early script could not (`Engine::after_boot`), then waits for the
/// package manager to rewrite `/data/system/packages.list` and, when the application is gone,
/// restores the device (`Engine::uninstall`). It costs nothing while it waits: it sleeps on an
/// inotify watch.
///
/// One runs at a time: it holds an exclusive lock on `service.lock` in the store, whose content
/// is its process ID. It ends when the application is uninstalled and when the service script is
/// removed (the boot hook was turned off).
pub struct Service {
    pub lock_path: PathBuf,
    pub executable: PathBuf,
    /// How long to wait after a change of the package list: an update rewrites it more than once.
    pub settle: Duration,
    /// How often to check whether the system has finished starting.
    pub boot_poll: Duration,
}

/// Why `service` ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum ServiceReport {
    /// Another service holds the lock.
    AlreadyRunning { pid: Option<u32> },
    /// The application was uninstalled, and the device restored.
    Uninstalled,
    /// The service script was removed, which turns the service off.
    Stopped,
}

impl Service {
    pub const COMMAND: &'static str = "service";
    pub const LOCK: &'static str = "service.lock";
    pub const DEFAULT_SETTLE: Duration = Duration::from_secs(3);
    pub const DEFAULT_BOOT_POLL: Duration = Duration::from_secs(5);
    pub const STOP_TIMEOUT: Duration = Duration::from_secs(3);
    pub const START_TIMEOUT: Duration = Duration::from_secs(3);
    pub const STOP_POLL: Duration = Duration::from_millis(50);
    pub const FILE_MODE: u32 = 0o600;

    pub fn new(store: &FontStore) -> Service {
        Service {
            lock_path: store.root.join(Service::LOCK),
            executable: store.executable_path(),
            settle: Service::DEFAULT_SETTLE,
            boot_poll: Service::DEFAULT_BOOT_POLL,
        }
    }

    /// Whether `arguments` (of `/proc/<pid>/cmdline`) are those of the service of this store: the
    /// store's copy of the engine running `service`. A process ID read from the lock file may
    /// have been reused by another process, which this tells apart.
    pub fn is_service(&self, arguments: &[String]) -> bool {
        arguments.first().is_some_and(|first| Path::new(first) == self.executable) && arguments.get(1).is_some_and(|second| second == Service::COMMAND)
    }

    /// The process ID of the running service, if one runs. The lock is not touched.
    pub fn running(&self) -> Option<u32> {
        let mut text = String::new();
        File::open(&self.lock_path).ok()?.read_to_string(&mut text).ok()?;
        let pid: u32 = text.trim().parse().ok()?;
        ProcessInfo::arguments(pid).is_some_and(|arguments| self.is_service(&arguments)).then_some(pid)
    }

    /// Takes the lock for this process and writes its process ID into it; `None` when another
    /// process holds it. The kernel releases the lock when the process ends, however it ends.
    pub fn lock(&self) -> Result<Option<File>, DropletError> {
        let path = &self.lock_path;
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(Service::FILE_MODE)
            .open(path)
            .map_err(|error| DropletError::io_at("open", path, error))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(error)) => return Err(DropletError::io_at("lock", path, error)),
        }
        let pid = std::process::id().to_string();
        let written = (|| -> io::Result<()> {
            file.set_len(0)?;
            file.rewind()?;
            file.write_all(pid.as_bytes())?;
            file.sync_all()
        })();
        written.map_err(|error| DropletError::io_at("write", path, error))?;
        Ok(Some(file))
    }

    /// Ends the running service, unless it is this process, and waits up to `STOP_TIMEOUT` for
    /// it to end. Returns whether one was ended.
    pub fn stop(&self) -> Result<bool, DropletError> {
        let Some(pid) = self.running() else { return Ok(false) };
        if pid == std::process::id() {
            return Ok(false);
        }
        let process = ProcessInfo { pid, name: self.executable.to_string_lossy().into_owned() };
        if let Err(error) = process.kill() {
            if self.running() != Some(pid) {
                return Ok(false);
            }
            return Err(DropletError::io(format!("end the service {pid}"), error));
        }
        let started = std::time::Instant::now();
        while self.running() == Some(pid) {
            if started.elapsed() > Service::STOP_TIMEOUT {
                return Err(DropletError::Refused(format!("the service {pid} did not end within {} seconds", Service::STOP_TIMEOUT.as_secs())));
            }
            std::thread::sleep(Service::STOP_POLL);
        }
        Ok(true)
    }

    /// Waits up to `START_TIMEOUT` for a service just started to hold the lock, and returns its
    /// process ID; `None` when none holds it by then (it may still be starting, or have ended
    /// because another one runs). The counterpart of the wait in `stop`, so that what a command
    /// reports right after starting the service shows it.
    pub fn wait_started(&self) -> Option<u32> {
        let started = std::time::Instant::now();
        loop {
            let running = self.running();
            if running.is_some() || started.elapsed() > Service::START_TIMEOUT {
                return running;
            }
            std::thread::sleep(Service::STOP_POLL);
        }
    }

    /// Moves this process into a session of its own and out of the cgroups of the process that
    /// started it, so that it outlives them. Best effort.
    pub fn detach(&self) {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let _ = rustix::process::setsid();
        ControlGroup::move_to_roots(Path::new("/"));
    }
}
