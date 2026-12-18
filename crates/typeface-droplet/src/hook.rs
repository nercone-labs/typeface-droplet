use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::{Config, DropletError, DurableFile, Engine, FontStore, Journal};

/// A root manager that runs boot scripts from `/data/adb` before the Android framework starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RootManager {
    Magisk,
    KernelSU,
    APatch,
}

impl RootManager {
    pub const ALL: [RootManager; 3] = [RootManager::Magisk, RootManager::KernelSU, RootManager::APatch];

    /// A path that exists while the root manager is installed.
    pub fn marker(&self) -> &'static Path {
        Path::new(match self {
            RootManager::Magisk => "/data/adb/magisk",
            RootManager::KernelSU => "/data/adb/ksud",
            RootManager::APatch => "/data/adb/apd",
        })
    }

    /// The directory of general scripts that run before zygote starts.
    ///
    /// Magisk runs `post-fs-data.d` before it mounts its modules. KernelSU and APatch also run
    /// `post-mount.d`, after they mount their modules; that stage is used there, because the
    /// overlay file systems of their modules would otherwise cover the generated documents.
    pub fn hook_directory(&self) -> &'static Path {
        Path::new(match self {
            RootManager::Magisk => "/data/adb/post-fs-data.d",
            RootManager::KernelSU | RootManager::APatch => "/data/adb/post-mount.d",
        })
    }

    /// The root managers installed on the device. Leftovers of an earlier root manager may
    /// make several appear; a hook is installed for each, and the engine applies at most once
    /// per boot unless the earlier application was covered.
    pub fn installed() -> Vec<RootManager> {
        RootManager::ALL.into_iter().filter(|manager| fs::symlink_metadata(manager.marker()).is_ok()).collect()
    }
}

/// The boot scripts of a root manager that run the engine at every boot.
///
/// The early script applies the saved configuration before zygote starts (`Engine::boot`), so
/// that every process reads the generated documents from its start. The service script runs at
/// the `service` stage, which every root manager runs from `service.d`: it starts the service of
/// the engine (`Engine::service`) in the background, which applies the configuration if the early
/// script could not, then waits for the application to be uninstalled and restores the device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootHook {
    pub managers: Vec<RootManager>,
    /// The installed scripts.
    pub scripts: Vec<PathBuf>,
    /// The process ID of the running service, if one runs.
    pub service: Option<u32>,
    /// Whether the cleanup script is installed (not one of `scripts`): it restores the device
    /// after the application is uninstalled while the engine keeps a store without the hook
    /// (`Engine::ensure_cleanup`).
    pub cleanup: bool,
}

impl RootManager {
    /// The directory of the scripts the root manager runs at the `service` stage; Magisk,
    /// KernelSU and APatch use the same one.
    pub fn service_directory(&self) -> &'static Path {
        Path::new("/data/adb/service.d")
    }
}

impl BootHook {
    pub const FILE_NAME: &'static str = "typeface-droplet.sh";
    /// The file name of the cleanup script, in the directory of the service scripts.
    pub const CLEANUP_FILE_NAME: &'static str = "typeface-droplet-cleanup.sh";
    pub const SCRIPT_MODE: u32 = 0o755;
    pub const DIRECTORY_MODE: u32 = 0o755;

    /// The hook as it is installed now.
    pub fn current(store: &FontStore) -> BootHook {
        let managers = RootManager::installed();
        let mut scripts = BootHook::early_candidates();
        scripts.extend(BootHook::service_candidates());
        scripts.retain(|path| path.is_file());
        let cleanup = BootHook::cleanup_candidates().iter().any(|path| path.is_file());
        BootHook { managers, scripts, service: crate::Service::new(store).running(), cleanup }
    }

    /// Whether the early script is installed for some root manager.
    pub fn is_installed(&self) -> bool {
        let early = BootHook::early_candidates();
        self.scripts.iter().any(|script| early.contains(script))
    }

    /// Whether the service script is installed.
    pub fn has_service(&self) -> bool {
        let services = BootHook::service_candidates();
        self.scripts.iter().any(|script| services.contains(script))
    }

    /// Every path an early script of this engine may have been installed at.
    pub fn early_candidates() -> Vec<PathBuf> {
        BootHook::paths(RootManager::ALL.iter().map(|manager| manager.hook_directory()))
    }

    /// Every path a service script of this engine may have been installed at.
    pub fn service_candidates() -> Vec<PathBuf> {
        BootHook::paths(RootManager::ALL.iter().map(|manager| manager.service_directory()))
    }

    /// Every path the cleanup script may have been installed at.
    pub fn cleanup_candidates() -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = RootManager::ALL.iter().map(|manager| manager.service_directory().join(BootHook::CLEANUP_FILE_NAME)).collect();
        paths.sort();
        paths.dedup();
        paths
    }

    /// Every path a script of this engine may have been installed at, the cleanup script included.
    pub fn candidates() -> Vec<PathBuf> {
        let mut paths = BootHook::early_candidates();
        paths.extend(BootHook::service_candidates());
        paths.extend(BootHook::cleanup_candidates());
        paths
    }

    fn paths<'a>(directories: impl Iterator<Item = &'a Path>) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = directories.map(|directory| directory.join(BootHook::FILE_NAME)).collect();
        paths.sort();
        paths.dedup();
        paths
    }

    /// The command that runs the store's copy of the engine with `command`, `--package` and
    /// `--store`, each quoted for the shell. `package` must be a package name, so that a script
    /// cannot carry anything else.
    pub fn command(store: &FontStore, command: &str, package: &str) -> Result<String, DropletError> {
        if !Config::is_package_name(package) {
            return Err(DropletError::Refused(format!("\"{package}\" is not a package name")));
        }
        let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
        Ok(format!(
            "{} {command} --package {} --store {}",
            quote(&store.executable_path().to_string_lossy()),
            quote(package),
            quote(&store.root.to_string_lossy())
        ))
    }

    /// The early script: it runs the `boot` command.
    pub fn script(store: &FontStore, package: &str) -> Result<String, DropletError> {
        Ok(format!(
            "#!/system/bin/sh\n\
             # TypeFace Droplet applies the saved font configuration here, before the Android framework starts.\n\
             # It is removed when TypeFace Droplet is uninstalled; deleting this file disables it.\n\
             {} >/dev/null 2>&1\n",
            BootHook::command(store, Engine::BOOT_COMMAND, package)?,
        ))
    }

    /// The service script: it starts the `service` command in the background, so that the root
    /// manager never waits for it.
    pub fn service_script(store: &FontStore, package: &str) -> Result<String, DropletError> {
        Ok(format!(
            "#!/system/bin/sh\n\
             # TypeFace Droplet applies the font configuration here if it was not applied earlier, and restores\n\
             # the system when TypeFace Droplet is uninstalled; deleting this file disables both.\n\
             {} </dev/null >/dev/null 2>&1 &\n",
            BootHook::command(store, crate::Service::COMMAND, package)?,
        ))
    }

    /// The cleanup script: it starts the `cleanup` command in the background, so that the root
    /// manager never waits for it while `cleanup` waits for the system to start.
    pub fn cleanup_script(store: &FontStore, package: &str) -> Result<String, DropletError> {
        Ok(format!(
            "#!/system/bin/sh\n\
             # TypeFace Droplet keeps files on this device. When TypeFace Droplet is uninstalled, this script\n\
             # restores what it changed and removes them and itself at the next boot. It is put back while\n\
             # they are kept; to remove everything now, use Uninstall in the application.\n\
             # Engine version {}.\n\
             {} </dev/null >/dev/null 2>&1 &\n",
            env!("CARGO_PKG_VERSION"),
            BootHook::command(store, Engine::CLEANUP_COMMAND, package)?,
        ))
    }

    /// Whether the cleanup script of this version is installed for every installed root manager.
    /// The script names the version of the engine, so that after an update it is installed again
    /// with the copy of the new engine, which reads what the new version wrote.
    pub fn has_current_cleanup(store: &FontStore, package: &str) -> Result<bool, DropletError> {
        let script = BootHook::cleanup_script(store, package)?;
        Ok(RootManager::installed()
            .iter()
            .all(|manager| fs::read(manager.service_directory().join(BootHook::CLEANUP_FILE_NAME)).is_ok_and(|text| text == script.as_bytes())))
    }

    /// Installs the engine copy and the cleanup script for every installed root manager. Without
    /// a root manager that runs boot scripts, nothing is installed.
    pub fn install_cleanup(store: &FontStore, package: &str) -> Result<BootHook, DropletError> {
        let managers = RootManager::installed();
        let script = BootHook::cleanup_script(store, package)?;
        if managers.is_empty() {
            return Ok(BootHook::current(store));
        }
        store.install_executable()?;
        for manager in &managers {
            let directory = manager.service_directory();
            Journal::create_directory(store, directory, BootHook::DIRECTORY_MODE)?;
            DurableFile::write(&directory.join(BootHook::CLEANUP_FILE_NAME), script.as_bytes(), BootHook::SCRIPT_MODE, |_| Ok(()))?;
        }
        Ok(BootHook::current(store))
    }

    /// Installs the engine copy and, for every installed root manager, the early script and the
    /// service script. A directory of scripts the root manager does not have yet is created and
    /// recorded in the journal, so that removing the engine removes it again. Without a root
    /// manager that runs boot scripts, nothing is installed: the returned hook has no scripts.
    pub fn install(store: &FontStore, package: &str) -> Result<BootHook, DropletError> {
        let managers = RootManager::installed();
        let script = BootHook::script(store, package)?;
        let service = BootHook::service_script(store, package)?;
        if managers.is_empty() {
            return Ok(BootHook::current(store));
        }
        store.install_executable()?;
        for manager in &managers {
            for (directory, text) in [(manager.hook_directory(), &script), (manager.service_directory(), &service)] {
                Journal::create_directory(store, directory, BootHook::DIRECTORY_MODE)?;
                // Written durably: after a power loss, an empty script would silently stop the
                // configuration from being applied at boot.
                DurableFile::write(&directory.join(BootHook::FILE_NAME), text.as_bytes(), BootHook::SCRIPT_MODE, |_| Ok(()))?;
            }
        }
        // The early script restores the device after the application is uninstalled; the cleanup
        // script would only do it again.
        for script in BootHook::cleanup_candidates() {
            match fs::remove_file(&script) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(DropletError::io_at("remove", &script, error)),
                _ => {}
            }
        }
        // Every script now runs the copy of this version; the copies of earlier versions are no longer run.
        store.remove_legacy_executables()?;
        Ok(BootHook::current(store))
    }

    /// Removes every script of this engine, with a temporary copy that an interrupted install
    /// left beside it, and the copies of the engine that earlier versions installed under other
    /// names, which no script runs any more. The service, if it runs, ends by itself once it sees
    /// its script gone.
    pub fn remove(store: &FontStore) -> Result<BootHook, DropletError> {
        for script in BootHook::candidates() {
            for path in [DurableFile::temporary(&script), script] {
                match fs::remove_file(&path) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(DropletError::io_at("remove", &path, error)),
                    _ => {}
                }
            }
        }
        store.remove_legacy_executables()?;
        Ok(BootHook::current(store))
    }
}
