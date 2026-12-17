use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use android::{FontService, PackageManager, SystemProperty};
use mount::Mount;

use crate::{
    ApplyMode, ApplyReport, BootHook, BootReport, Components, Config, Daemon, DocumentKind, DropletError, FamilyInfo, FontDirectory, FontKey, FontPlan,
    FontStore, GeneratedDocument, Guard, GuardState, GuardTarget, InitNamespace, InstalledFont, Log, MountedDocument, PackageDirectories, ProcessRestart,
    ReloadOutcome, RootAccess, State, StatusReport, SystemDocument,
};

/// The engine: applies and reverts configurations on the running system.
///
/// Every command that changes the system or the store holds the lock of the store
/// (`Engine::begin`) from its first reading of the state to its last writing of it. Every
/// mount is made in the mount namespace of init (`InitNamespace`), which the engine moves
/// itself into first; it must run as root in a single-threaded process.
pub struct Engine {
    pub store: FontStore,
    pub log: Log,
}

impl Engine {
    /// The name of the temporary directory a font directory skeleton is built in.
    pub const STAGING_PREFIX: &'static str = "/dev/typeface-droplet-";
    /// How long `cleanup` waits for the system to finish starting.
    pub const CLEANUP_TIMEOUT: Duration = Duration::from_secs(3600);
    /// How often `cleanup` looks whether the system has finished starting.
    pub const CLEANUP_POLL_INTERVAL: Duration = Duration::from_secs(2);
    pub const CLEANUP_COMMAND: &'static str = "cleanup";

    pub fn new(store: FontStore) -> Engine {
        let log = Log::new(Some(store.log_path()).filter(|path| path.parent().is_some_and(|parent| parent.is_dir())));
        Engine { store, log }
    }

    /// The API level of the running system, or 0 if it cannot be read.
    pub fn api() -> u32 {
        SystemProperty::sdk().unwrap_or(0)
    }

    /// Starts a command that changes the store: creates the store, takes its lock, and writes
    /// the log to its file. The lock is held until the returned file is dropped.
    pub fn begin(&mut self) -> Result<File, DropletError> {
        self.store.prepare()?;
        let lock = self.store.lock()?;
        self.log = Log::new(Some(self.store.log_path()));
        Ok(lock)
    }

    /// Lists the families of the original system documents.
    pub fn families(&mut self) -> Result<Vec<FamilyInfo>, DropletError> {
        let documents = if RootAccess::is_root() {
            InitNamespace::enter()?;
            SystemDocument::originals()?
        } else {
            DocumentKind::ALL.into_iter().filter_map(|kind| SystemDocument::read(kind).ok().flatten()).collect()
        };
        FamilyInfo::list(documents)
    }

    /// Applies a configuration: installs its fonts, generates the documents, mounts them,
    /// starts the guard and, while the framework runs, reloads the font service, disables the
    /// components and restarts the configured processes. The configuration is saved for the
    /// boot hook, except when the boot hook applies it.
    pub fn apply(&mut self, config: &Config, mode: ApplyMode) -> Result<ApplyReport, DropletError> {
        RootAccess::require()?;
        let _lock = self.begin()?;
        self.apply_locked(config, mode)
    }

    /// `apply`, for a caller that holds the lock of the store. A configuration with problems
    /// is refused before anything changes.
    pub fn apply_locked(&mut self, config: &Config, mode: ApplyMode) -> Result<ApplyReport, DropletError> {
        config.check()?;
        let mut state = State::load(&self.store.state_path(), &mut self.log)?;
        let fresh_boot = !state.is_current_boot();
        state.adopt_boot();
        if mode.respects_tripped_guard()
            && let GuardState::Tripped { reason, .. } = &state.guard
        {
            let message = format!("not applied after the boot, because the guard tripped earlier: {reason}. Apply manually to try again.");
            self.log.warning(message.clone());
            state.save(&self.store.state_path())?;
            return Err(DropletError::Refused(message));
        }
        // A configuration still watched may yet break the system; without its guard, it must
        // not stay mounted if this application fails before it replaces it.
        let watched = matches!(state.guard, GuardState::Watching { .. });
        Guard::stop(&state, &self.store);
        state.guard = GuardState::Idle;
        // Saved at once: if a later step fails, the stopped guard must not stay recorded as
        // watching, which the next boot would take for a crash.
        state.save(&self.store.state_path())?;
        self.log.info(format!("applying a configuration with {} roles and {} rules ({mode:?})", config.roles.len(), config.rules.len()));

        let generation = state.generation + 1;
        let (generated, installed) = match self.prepare(config, generation, fresh_boot, &mut state) {
            Ok(prepared) => prepared,
            Err(error) => {
                if watched && state.applied {
                    self.log.error(format!("applying failed: {error}; the configuration applied before lost its guard, restoring the original documents"));
                    self.roll_back(&mut state);
                }
                return Err(error);
            }
        };
        let server = Guard::system_server().map(|server| server.pid);
        if let Err(error) = self.mount(&generated, generation, config, &mut state) {
            // Some documents may be mounted already, with no guard to undo them.
            self.log.error(format!("mounting failed: {error}; restoring the original documents"));
            self.roll_back(&mut state);
            return Err(error);
        }
        let guard = match self.start_guard(config.guard_seconds, mode, server, &mut state) {
            Ok(guard) => guard,
            Err(error) => {
                // Without its guard, a configuration that breaks the system could not be undone.
                self.log.error(format!("the guard did not start: {error}; restoring the original documents"));
                self.roll_back(&mut state);
                return Err(error);
            }
        };
        let reload = if mode.framework_is_running() { self.reload(&generated, server, &mut state)? } else { ReloadOutcome::AtStart };
        let mut restarted = Vec::new();
        if mode.framework_is_running() {
            state.components = Components::apply(&config.components, &state.components, &mut self.log);
            state.save(&self.store.state_path())?;
            self.store.save_config(config)?;
            restarted = ProcessRestart::run(&config.restart, &mut self.log);
        }
        self.store.collect_documents(generation, &mut self.log);
        let mut fonts: Vec<InstalledFont> = installed.into_values().collect();
        fonts.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        Ok(ApplyReport {
            generation,
            documents: generated.into_iter().map(|document| (document.kind, document.report)).collect(),
            fonts,
            reload,
            restarted,
            guard,
        })
    }

    /// Prepares the application of `config` as generation `generation`: installs its fonts,
    /// generates its documents and adds its fonts to the system font directories, without
    /// replacing any document of the system yet. After a boot, before anything of the store is
    /// mounted again, installed fonts the configuration no longer uses are removed.
    pub fn prepare(
        &mut self,
        config: &Config,
        generation: u64,
        fresh_boot: bool,
        state: &mut State,
    ) -> Result<(Vec<GeneratedDocument>, HashMap<FontKey, InstalledFont>), DropletError> {
        InitNamespace::enter()?;
        let plan = FontPlan::new(config, Engine::api(), SystemDocument::originals()?)?;
        let installed = self.store.install_all(config, &plan.requested, &mut self.log)?;
        if fresh_boot {
            let keep: HashSet<String> = installed.values().map(|font| font.file_name.clone()).collect();
            self.store.collect_fonts(&keep, &mut self.log);
        }
        let generated = plan.generate(&self.store, &installed, generation, &mut self.log)?;
        self.add_fonts(&generated, &installed, state)?;
        Ok((generated, installed))
    }

    /// Adds the installed fonts to the font directories the documents refer to.
    pub fn add_fonts(&mut self, generated: &[GeneratedDocument], installed: &HashMap<FontKey, InstalledFont>, state: &mut State) -> Result<(), DropletError> {
        for document in generated {
            if document.report.files.is_empty() {
                continue;
            }
            let directory = FontDirectory::new(document.kind.font_directory());
            if !directory.path.is_dir() {
                return Err(DropletError::Refused(format!("{} refers to {}, which does not exist", document.kind.path().display(), directory.path.display())));
            }
            if !directory.is_prepared(&InitNamespace::mount_table()?) {
                let staging = PathBuf::from(format!("{}{}", Engine::STAGING_PREFIX, std::process::id()));
                directory.prepare(&staging, &mut self.log)?;
                state.directories.push(directory.path.clone());
                state.save(&self.store.state_path())?;
            }
            let table = InitNamespace::mount_table()?;
            for name in &document.report.files {
                let Some(font) = installed.values().find(|font| &font.file_name == name) else { continue };
                if directory.add(&font.path, name, &table)? {
                    self.log.info(format!("added {name} to {}", directory.path.display()));
                    if !state.fonts.contains(name) {
                        state.fonts.push(name.clone());
                    }
                }
            }
        }
        Ok(())
    }

    /// Undoes an application that failed before it could be guarded: the original documents are
    /// mounted again, a guard that was started is stopped, and the state says nothing is applied.
    /// A failure to save that state is logged; the failure that led here is what is reported.
    pub fn roll_back(&mut self, state: &mut State) {
        InitNamespace::detach_documents(&mut self.log);
        Guard::stop(state, &self.store);
        state.guard = GuardState::Idle;
        state.applied = false;
        state.documents.clear();
        if let Err(error) = state.save(&self.store.state_path()) {
            self.log.error(format!("the state could not be saved after restoring the original documents: {error}"));
        }
    }

    /// Replaces the documents of an earlier generation with the generated ones.
    pub fn mount(&mut self, generated: &[GeneratedDocument], generation: u64, config: &Config, state: &mut State) -> Result<(), DropletError> {
        InitNamespace::detach_documents(&mut self.log);
        state.documents.clear();
        state.applied = false;
        state.generation = generation;
        state.restart = config.restart.clone();
        for document in generated {
            // Recorded before mounting, so that a failure in between leaves a state that
            // still names every document that may be mounted.
            state.documents.push(MountedDocument { kind: document.kind, file: document.path.clone() });
            state.save(&self.store.state_path())?;
            Mount::bind(&document.path, &document.kind.mount_point())?;
            Mount::remount_bind_readonly(&document.kind.mount_point())?;
        }
        state.applied = true;
        state.save(&self.store.state_path())?;
        self.log.info(format!("mounted generation {generation}"));
        Ok(())
    }

    /// Starts the guard. While the framework runs, it watches `server`, the system_server that
    /// parses the documents when the font service reloads. Before the framework starts, it
    /// watches the first system_server of the boot, and it always runs then.
    pub fn start_guard(&mut self, seconds: u32, mode: ApplyMode, server: Option<u32>, state: &mut State) -> Result<Option<u32>, DropletError> {
        let (seconds, target) = match (mode, server) {
            (ApplyMode::EarlyBoot, _) => (seconds.max(Guard::MINIMUM_BOOT_SECONDS), GuardTarget::Boot),
            (_, _) if seconds == 0 => return Ok(None),
            (_, Some(pid)) => (seconds, GuardTarget::Running(pid)),
            (_, None) => {
                self.log.warning("cannot find system_server; the guard does not run");
                return Ok(None);
            }
        };
        let guard = Guard::spawn(&self.store, seconds, target)?;
        state.guard = GuardState::Watching { guard, until: Log::now() + Guard::longest(seconds, target) };
        state.save(&self.store.state_path())?;
        self.log.info(format!("guard {guard} watches system_server ({target:?}) for {seconds} seconds"));
        Ok(Some(guard))
    }

    /// Reloads the font service and checks that it serves the new fonts. If the reload fails,
    /// the original documents are mounted again before anything else reads the generated ones.
    /// `server` is the system_server that ran before the reload: if another one runs after it,
    /// system_server died while it parsed the documents, which trips the guard.
    pub fn reload(&mut self, generated: &[GeneratedDocument], server: Option<u32>, state: &mut State) -> Result<ReloadOutcome, DropletError> {
        let expected: BTreeSet<&String> = generated.iter().flat_map(|document| document.report.files.iter()).collect();
        let reload = FontService::restart().and_then(|()| {
            if expected.is_empty() {
                return Ok(ReloadOutcome::Unchanged);
            }
            let dump = FontService::dump()?;
            let served = FontService::paths(&dump).iter().any(|path| expected.iter().any(|name| path.ends_with(name.as_str())));
            Ok(if served { ReloadOutcome::Served } else { ReloadOutcome::Ignored })
        });
        match reload {
            Ok(outcome) => {
                match outcome {
                    ReloadOutcome::Served => self.log.info("the font service serves the new configuration"),
                    ReloadOutcome::Ignored => self.log.warning("the font service did not reload the configuration; a soft restart is needed"),
                    ReloadOutcome::Unchanged | ReloadOutcome::AtStart => self.log.info("no rule matched; the documents are unchanged"),
                }
                Ok(outcome)
            }
            Err(error) => {
                self.log.error(format!("the font service failed to reload: {error}; restoring the original documents"));
                Guard::stop(state, &self.store);
                InitNamespace::detach_documents(&mut self.log);
                // Without a system_server known before, a new one tells nothing about a crash.
                let crashed = server.is_some() && Guard::system_server().map(|server| server.pid) != server;
                if let Err(error) = FontService::restart() {
                    self.log.error(format!("the font service failed to reload the original documents: {error}"));
                }
                state.applied = false;
                state.documents.clear();
                state.guard = if crashed {
                    GuardState::Tripped { reason: "system_server died while reloading the fonts".to_string(), time: Log::now() }
                } else {
                    GuardState::Idle
                };
                state.save(&self.store.state_path())?;
                Err(error.into())
            }
        }
    }

    /// Applies the saved configuration before the framework starts; run by the boot hook.
    /// `package` is the application that saved it: if it is no longer installed, nothing is
    /// applied, and a cleanup process removes the engine's traces once the system has started.
    /// Whether the configuration is applied already is decided under the lock of the store, so
    /// that two boot scripts (of two root managers) never both apply it.
    pub fn boot(&mut self, package: &str) -> Result<BootReport, DropletError> {
        RootAccess::require()?;
        if !PackageDirectories::system().contains(package) {
            self.log.warning(format!("{package} seems to be uninstalled; nothing is applied"));
            let arguments = [Engine::CLEANUP_COMMAND, "--package", package, "--store", &self.store.root.to_string_lossy()].map(str::to_string);
            return Ok(BootReport::Uninstalled { cleanup: Daemon::spawn(&arguments)? });
        }
        let Some(config) = self.store.load_config()? else { return Ok(BootReport::NothingSaved) };
        let _lock = self.begin()?;
        let state = State::load(&self.store.state_path(), &mut self.log)?;
        InitNamespace::enter()?;
        let table = InitNamespace::mount_table()?;
        if state.is_current_boot() && state.applied && state.documents.iter().all(|document| document.kind.shows_generated(&table)) {
            return Ok(BootReport::AlreadyApplied);
        }
        Ok(BootReport::Applied { report: self.apply_locked(&config, ApplyMode::EarlyBoot)? })
    }

    /// Removes every trace of the engine once `package` is uninstalled: waits until the system
    /// has started, asks the package manager whether `package` is installed, and if it is not,
    /// restores the components, removes the documents, the boot hook and the store.
    /// Returns whether it cleaned up.
    pub fn cleanup(&mut self, package: &str) -> Result<bool, DropletError> {
        RootAccess::require()?;
        let started = Instant::now();
        while !SystemProperty::is_boot_completed() {
            if started.elapsed() > Engine::CLEANUP_TIMEOUT {
                return Err(DropletError::Refused("the system did not finish starting".to_string()));
            }
            thread::sleep(Engine::CLEANUP_POLL_INTERVAL);
        }
        if PackageManager::is_installed(package)? {
            self.log.info(format!("{package} is installed; nothing to clean up"));
            return Ok(false);
        }
        // The store may be gone already (removed by hand, or by an earlier cleanup); its lock
        // is then neither needed nor possible.
        let _lock = if self.store.root.is_dir() { Some(self.store.lock()?) } else { None };
        let mut state = State::load(&self.store.state_path(), &mut self.log)?;
        state.components = Components::apply(&[], &state.components, &mut self.log);
        if !state.components.is_empty() {
            state.save(&self.store.state_path())?;
            return Err(DropletError::Refused("some components could not be restored; the store is kept".to_string()));
        }
        InitNamespace::detach_documents(&mut self.log);
        BootHook::remove(&self.store)?;
        match fs::remove_dir_all(&self.store.root) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(DropletError::io_at("remove", &self.store.root, error)),
            _ => Ok(true),
        }
    }

    /// Removes the generated documents and the saved configuration, reloads the font service,
    /// restores the components and restarts the configured processes. The font directory
    /// skeletons stay until the next boot, so that running processes never lose a font file
    /// they may still load. Every step runs even when an earlier one fails; the first failure
    /// is returned. A tripped guard stays tripped: only a manual application clears it.
    pub fn revert(&mut self) -> Result<Vec<String>, DropletError> {
        RootAccess::require()?;
        let _lock = self.begin()?;
        let mut state = State::load(&self.store.state_path(), &mut self.log)?;
        state.adopt_boot();
        Guard::stop(&state, &self.store);
        if let GuardState::Watching { .. } = state.guard {
            state.guard = GuardState::Idle;
        }
        let saved = self.store.remove_config();
        let detached = InitNamespace::detach_documents(&mut self.log);
        self.log.info(format!("removed {detached} generated documents"));
        state.applied = false;
        state.documents.clear();
        let recorded = state.save(&self.store.state_path());
        let reload = FontService::restart();
        if let Err(error) = &reload {
            self.log.error(format!("the font service failed to reload: {error}"));
        }
        state.components = Components::apply(&[], &state.components, &mut self.log);
        let components = state.save(&self.store.state_path());
        let restarted = ProcessRestart::run(&state.restart, &mut self.log);
        saved?;
        recorded?;
        reload?;
        components?;
        Ok(restarted)
    }

    /// Restarts zygote, and with it every application and system_server, so that the font
    /// configuration is read as at boot. Used when the font service cannot reload by itself.
    /// The mounts are kept, as they belong to init, and a guard watches the new system_server.
    pub fn soft_restart(&mut self, guard_seconds: u32) -> Result<Option<u32>, DropletError> {
        RootAccess::require()?;
        let _lock = self.begin()?;
        let mut state = State::load(&self.store.state_path(), &mut self.log)?;
        state.adopt_boot();
        Guard::stop(&state, &self.store);
        if let GuardState::Watching { .. } = state.guard {
            state.guard = GuardState::Idle;
        }
        // Saved before zygote restarts: the restart ends the caller's framework, and this
        // process may not get to save later. A stopped guard that stayed recorded as watching
        // would be taken for a crash at the next boot, which then refuses to apply.
        state.save(&self.store.state_path())?;
        let previous = Guard::system_server().map(|server| server.pid);
        self.log.info("restarting zygote");
        let restart = SystemProperty::set("ctl.restart", "zygote").map_err(|error| DropletError::io("restart zygote", error));
        // Only a restart that was accepted gets a guard; the guard waits for the new system_server.
        let guard = match (&restart, previous) {
            (Ok(()), Some(previous)) if guard_seconds > 0 && state.applied => {
                let target = GuardTarget::After(previous);
                match Guard::spawn(&self.store, guard_seconds, target) {
                    Ok(guard) => {
                        state.guard = GuardState::Watching { guard, until: Log::now() + Guard::longest(guard_seconds, target) };
                        state.save(&self.store.state_path())?;
                        Some(guard)
                    }
                    Err(error) => {
                        // Zygote restarts in any case; the restart goes on without a guard.
                        self.log.warning(format!("the guard did not start: {error}; the restart is not watched"));
                        None
                    }
                }
            }
            _ => None,
        };
        restart?;
        Ok(guard)
    }

    /// Installs the boot hook for `package`, with a fresh copy of the engine.
    pub fn install_hook(&mut self, package: &str) -> Result<BootHook, DropletError> {
        RootAccess::require()?;
        let _lock = self.begin()?;
        let hook = BootHook::install(&self.store, package)?;
        if hook.scripts.is_empty() {
            self.log.info("no root manager runs boot scripts; the boot hook is not installed");
        } else {
            self.log.info(format!("installed the boot hook: {}", hook.scripts.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(", ")));
        }
        Ok(hook)
    }

    pub fn remove_hook(&mut self) -> Result<BootHook, DropletError> {
        RootAccess::require()?;
        let hook = BootHook::remove(&self.store)?;
        self.log.info("removed the boot hook");
        Ok(hook)
    }

    /// The current state, checked against the live mounts and the font service.
    pub fn status(&mut self) -> Result<StatusReport, DropletError> {
        let mut state = State::load(&self.store.state_path(), &mut self.log)?;
        state.adopt_boot();
        let uid = RootAccess::uid();
        let mut mounted = Vec::new();
        let mut served = Vec::new();
        if uid == 0 {
            InitNamespace::enter()?;
            let table = InitNamespace::mount_table()?;
            mounted = DocumentKind::ALL.into_iter().filter(|kind| kind.shows_generated(&table)).collect();
            served = FontService::dump().map(|dump| Engine::served(&dump)).unwrap_or_default();
        }
        Ok(StatusReport {
            api: SystemProperty::sdk(),
            uid,
            applied: !mounted.is_empty(),
            saved: self.store.config_path().is_file(),
            generation: state.generation,
            mounted,
            directories: state.directories,
            served,
            guard: state.guard,
            components: state.components,
            documents: DocumentKind::ALL.into_iter().filter(|kind| kind.path().exists()).collect(),
            hook: BootHook::current(),
        })
    }

    /// The file names of installed fonts that a dump of the font service lists, sorted and once each.
    pub fn served(dump: &str) -> Vec<String> {
        let names: BTreeSet<String> = FontService::paths(dump)
            .iter()
            .filter_map(|path| Path::new(path).file_name()?.to_str())
            .filter(|name| name.starts_with(FontStore::FILE_PREFIX))
            .map(str::to_string)
            .collect();
        names.into_iter().collect()
    }
}
