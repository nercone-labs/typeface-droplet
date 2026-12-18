use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use android::ControlGroup;
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::Serialize;
use serde_json::{Value, json};
use typeface_droplet::{
    Assignment, Config, DropletError, Engine, FontInfo, FontLibrary, FontSource, FontStore, Guard, GuardTarget, LibraryFont, Log, LogLine, Preset, Role,
    RootAccess, Rule, Selection, Service, Settings, Slot, SourceReader, State, Workspace,
};

/// TypeFace Droplet: replaces the system fonts of Android 13 and later at runtime, without a
/// reboot. Every operation of the application can be run from here.
///
/// Every command prints one JSON object to standard output, `{"ok": true, "result": ...,
/// "log": [...]}` or `{"ok": false, "error": {"kind": ..., "message": ...}, "log": [...]}`, and
/// exits with status 0 or 1 accordingly. A command line that cannot be parsed prints the usage to
/// standard error and the error object (of kind `usage`) to standard output, and exits with 2.
/// Values that are structures (roles, rules) are given as JSON, in the format of the
/// configuration (`config show` prints it).
#[derive(Parser)]
#[command(name = "typeface-droplet", version, disable_version_flag = true)]
struct CommandLine {
    #[command(subcommand)]
    command: Command,
    /// The store directory, an absolute path.
    #[arg(long, global = true, default_value = FontStore::DEFAULT_ROOT)]
    store: PathBuf,
    /// The application the engine belongs to: its APK holds the bundled fonts, and the boot hook
    /// restores the device once it is uninstalled.
    #[arg(long, global = true, default_value = CommandLine::PACKAGE)]
    package: String,
}

#[derive(Subcommand)]
enum Command {
    /// The state of the system: what is applied, mounted and served.
    Status,
    /// Everything the application shows: the engine, the system, the configuration being edited,
    /// the library, the chosen fonts and the settings.
    State,
    /// Applies the configuration being edited, and installs or removes the boot hook as the
    /// settings say.
    Apply,
    /// Restores the original fonts.
    Revert,
    /// Restarts zygote (every application and system_server) so that the fonts are read as at
    /// boot; for systems whose font service does not reload.
    SoftRestart {
        /// How long to watch the new system_server; the configuration's guard by default.
        #[arg(long, value_parser = clap::value_parser!(u32).range(..=i64::from(Config::MAX_GUARD_SECONDS)))]
        seconds: Option<u32>,
    },
    /// The font families of the system documents, each with the rule that matches it.
    Families,
    /// Applies the configuration applied last if it is not shown, as after a boot.
    AfterBoot,
    /// Restores the device as it was before TypeFace Droplet was used and removes everything the
    /// engine keeps: the store, the boot hook and the service.
    Uninstall,
    /// The fonts the user can choose.
    #[command(subcommand)]
    Library(LibraryCommand),
    /// Puts a font of the library into a slot (sans, sans-italic, serif, serif-italic, mono,
    /// mono-italic), or empties the slot without one.
    Select {
        slot: Slot,
        /// The id of a font of the library.
        font: Option<String>,
    },
    /// The configuration being edited: roles, rules and options.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// The choices that are not part of the configuration.
    #[command(subcommand)]
    Settings(SettingsCommand),
    /// The boot hook (normally installed and removed by `apply` and `settings set boot-hook`).
    #[command(subcommand)]
    Hook(HookCommand),
    /// Takes over the configuration, the settings and the fonts of the application of an earlier
    /// version, from its files directory.
    Migrate {
        /// The files directory of the earlier version.
        directory: PathBuf,
    },
    /// Describes a font file.
    Inspect(SourceArguments),
    /// The SHA-256 of a font file.
    Hash(SourceArguments),
    /// The recommended configuration for the fonts of a preset file.
    Preset { file: PathBuf },
    /// The problems of a configuration file.
    Validate { file: PathBuf },
    /// The version of the engine and of the configuration format.
    Version,
    /// Applies the saved configuration before the framework starts (run by the boot hook).
    #[command(hide = true)]
    Boot,
    /// Restores the device once the application is uninstalled (started by `boot`).
    #[command(hide = true)]
    Cleanup,
    /// The service of the boot hook (started by its service script).
    #[command(hide = true)]
    Service,
    /// Watches system_server after the fonts were reloaded (started by the engine).
    #[command(hide = true)]
    Guard {
        #[arg(long)]
        seconds: u32,
        #[arg(long, conflicts_with_all = ["after", "boot"])]
        pid: Option<u32>,
        #[arg(long, conflicts_with = "boot")]
        after: Option<u32>,
        #[arg(long)]
        boot: bool,
    },
}

#[derive(Args)]
struct SourceArguments {
    file: PathBuf,
    /// Where the font starts in the file.
    #[arg(long, default_value_t = 0)]
    offset: u64,
    /// The length of the font; the rest of the file by default.
    #[arg(long)]
    length: Option<u64>,
}

#[derive(Subcommand)]
enum LibraryCommand {
    /// Lists the fonts.
    List,
    /// Imports a font file.
    Import {
        file: PathBuf,
        /// The name shown for it; the file name by default.
        #[arg(long)]
        name: Option<String>,
    },
    /// Removes an imported font that no role uses.
    Remove { font: String },
    /// Sets the family name written into a font, or without a name the one the configuration gives it.
    Rename { font: String, name: Option<String> },
    /// Copies a font into a directory, owned and labeled as the directory is (for previews).
    Export {
        font: String,
        /// The directory to copy it into; the copy is named `<id>.<format>`.
        #[arg(long)]
        to: PathBuf,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Prints the configuration being edited.
    Show,
    /// Replaces the configuration being edited with the one of a file.
    Import { file: PathBuf },
    /// Returns to the recommended configuration with the bundled fonts.
    Reset,
    /// The roles.
    #[command(subcommand)]
    Role(RoleCommand),
    /// The rules, which are tried in order; a rule is named by its JSON.
    #[command(subcommand)]
    Rule(RuleCommand),
    /// Gives a named family a role, or a font with a role of its own, by a rule that goes first.
    Assign {
        family: String,
        /// The role to give the family.
        #[arg(long, conflicts_with = "font", required_unless_present = "font")]
        role: Option<String>,
        /// The font (its id) to give the family, in a role of its own.
        #[arg(long)]
        font: Option<String>,
    },
    /// Components (package/class) disabled while the fonts are applied.
    Component { action: ListAction, component: String },
    /// Processes restarted after applying: package names, @home or @background.
    Restart { action: ListAction, target: String },
    /// How long the guard watches system_server after a reload, 0 to turn it off.
    Guard {
        #[arg(value_parser = clap::value_parser!(u32).range(..=i64::from(Config::MAX_GUARD_SECONDS)))]
        seconds: u32,
    },
    /// Whether font configuration documents of versions the engine does not know are accepted.
    UnknownVersions { value: Switch },
}

#[derive(Subcommand)]
enum RoleCommand {
    /// Replaces the role NAME with ROLE (renaming it in every rule), or adds ROLE when there is no
    /// role NAME.
    Set {
        /// The role to replace; give the name of ROLE to add it.
        name: String,
        /// The role, as JSON: {"name": ..., "faces": [{"font": ID, ...}], "axes": {...}}.
        role: String,
    },
    /// Removes a role and every use of it.
    Remove { name: String },
}

#[derive(Subcommand)]
enum RuleCommand {
    /// Adds a rule, at the end or at a position.
    Add {
        /// The rule, as JSON: {"match": {"family": PATTERN}, "replace": ROLE}.
        rule: String,
        /// The position of the new rule, from 0; the end by default.
        #[arg(long)]
        at: Option<usize>,
    },
    /// Replaces the rule OLD with NEW, in its place.
    Replace { old: String, new: String },
    /// Removes a rule.
    Remove { rule: String },
    /// Moves a rule by some places (negative for earlier).
    Move {
        rule: String,
        /// How many places to move it, negative for earlier.
        #[arg(long, allow_hyphen_values = true)]
        by: i64,
    },
}

#[derive(Subcommand)]
enum SettingsCommand {
    /// Prints the settings.
    Show,
    /// Changes a setting.
    Set { name: SettingName, value: Switch },
}

#[derive(Subcommand)]
enum HookCommand {
    /// Installs the boot hook (with a copy of the engine) and starts its service.
    Install,
    /// Removes the boot hook.
    Remove,
}

#[derive(Clone, Copy, ValueEnum)]
enum ListAction {
    Add,
    Remove,
}

#[derive(Clone, Copy, ValueEnum)]
enum Switch {
    On,
    Off,
}

impl Switch {
    fn value(self) -> bool {
        matches!(self, Switch::On)
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum SettingName {
    /// The root manager applies the configuration at every boot, before the framework starts.
    BootHook,
    /// The configuration applied last is applied again after a boot when it is not shown.
    ApplyAfterBoot,
}

/// What the screens show of the configuration being edited.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceReport {
    config: Config,
    fonts: Vec<LibraryFont>,
    selection: Selection,
    settings: Settings,
    /// Whether the configuration changed since it was last applied, while it is applied.
    pending: bool,
    /// Where a configuration that could not be read was moved, by this command.
    set_aside: Option<PathBuf>,
}

/// The files of an application of an earlier version, which kept the configuration, the
/// settings and the fonts itself.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LegacySettings {
    boot_hook: bool,
    apply_after_boot: bool,
    applied: bool,
    customized: bool,
    names: std::collections::BTreeMap<String, String>,
}

impl Default for LegacySettings {
    fn default() -> LegacySettings {
        LegacySettings { boot_hook: true, apply_after_boot: true, applied: false, customized: false, names: Default::default() }
    }
}

/// One font of the library of an earlier version, of which only the name is taken over.
#[derive(serde::Deserialize)]
struct LegacyFont {
    id: String,
    name: String,
}

impl CommandLine {
    pub const PACKAGE: &'static str = "dev.nercone.typefacedroplet";
    /// The settings an application of an earlier version wrote for `migrate`, in its files directory.
    pub const LEGACY_SETTINGS: &'static str = "legacy-settings.json";

    fn json<T: Serialize>(value: &T) -> Result<Value, DropletError> {
        serde_json::to_value(value).map_err(|error| DropletError::io("serialize the result", std::io::Error::other(error)))
    }

    fn read(path: &Path) -> Result<String, DropletError> {
        fs::read_to_string(path).map_err(|error| DropletError::io_at("read", path, error))
    }

    fn parse_json<T: serde::de::DeserializeOwned>(text: &str, what: &str) -> Result<T, DropletError> {
        serde_json::from_str(text).map_err(|error| DropletError::Config(vec![format!("invalid {what}: {error}")]))
    }

    fn package(&self) -> Result<&str, DropletError> {
        if Config::is_package_name(&self.package) {
            Ok(&self.package)
        } else {
            Err(DropletError::Refused(format!("\"{}\" is not a package name", self.package)))
        }
    }

    /// The workspace, brought up to date with the APK of the application when it can be found.
    fn workspace(&self, engine: &mut Engine) -> Result<Workspace, DropletError> {
        let apk = match FontLibrary::locate_apk(self.package()?) {
            Ok(apk) => Some(apk),
            Err(error) => {
                engine.log.warning(format!("the bundled fonts are kept as they were read last: {error}"));
                None
            }
        };
        Workspace::open(&engine.store, apk.as_deref(), &mut engine.log)
    }

    fn report(engine: &mut Engine, workspace: Workspace) -> WorkspaceReport {
        let state = State::load(&engine.store.state_path(), &mut engine.log).unwrap_or_default();
        let shown = state.is_current_boot() && state.applied;
        WorkspaceReport {
            pending: workspace.pending(engine.store.config_path().is_file(), shown),
            selection: workspace.selection(),
            config: workspace.config,
            fonts: workspace.library.fonts,
            settings: workspace.settings,
            set_aside: workspace.set_aside,
        }
    }

    /// Runs `edit` on the workspace under the lock of the store, stores it, and returns what the
    /// screens show of it.
    fn edit(&self, engine: &mut Engine, edit: impl FnOnce(&mut Workspace, &mut Log) -> Result<(), DropletError>) -> Result<Value, DropletError> {
        let _lock = engine.begin()?;
        let mut workspace = self.workspace(engine)?;
        edit(&mut workspace, &mut engine.log)?;
        workspace.save(&engine.store)?;
        CommandLine::json(&CommandLine::report(engine, workspace))
    }

    fn run(self) -> (Result<Value, DropletError>, Vec<LogLine>) {
        if !self.store.is_absolute() {
            // The engine changes its mount namespace, which also changes its working directory.
            return (Err(DropletError::Refused("--store must be an absolute path".to_string())), Vec::new());
        }
        let store = FontStore::new(self.store.clone(), Some(mount::SELinuxContext::SYSTEM_FILE.to_string()));
        let mut engine = Engine::new(store);
        let result = self.execute(&mut engine);
        // Whatever the command did, a store it made must not stay after the application is
        // uninstalled; a failure here does not fail the command, whose work is done.
        // Under a restricted root nothing can be installed, and every command would say so.
        if RootAccess::require().is_ok()
            && let Ok(package) = self.package()
            && let Err(error) = engine.ensure_cleanup(package)
        {
            engine.log.warning(format!("the cleanup script was not installed; the next command tries again: {error}"));
        }
        (result, engine.log.lines)
    }

    fn execute(&self, engine: &mut Engine) -> Result<Value, DropletError> {
        match &self.command {
            Command::Status => engine.status().and_then(|status| CommandLine::json(&status)),
            Command::State => {
                let status = engine.status()?;
                let workspace = {
                    let _lock = engine.begin()?;
                    self.workspace(engine)?
                };
                let report = CommandLine::report(engine, workspace);
                Ok(json!({
                    "engine": { "version": env!("CARGO_PKG_VERSION"), "configVersion": Config::VERSION },
                    "status": CommandLine::json(&status)?,
                    "workspace": CommandLine::json(&report)?,
                }))
            }
            Command::Apply => {
                RootAccess::require()?;
                let package = self.package()?.to_string();
                let _lock = engine.begin()?;
                let mut workspace = self.workspace(engine)?;
                let report = engine.apply_locked(&workspace.applying(), typeface_droplet::ApplyMode::Manual)?;
                workspace.settings.applied_digest = Some(workspace.config.digest());
                workspace.settings.save(&Workspace::settings_path(&engine.store))?;
                // A failure of the boot hook does not undo the application; it is told with it.
                let settings = workspace.settings.clone();
                let (hook, hook_failure) = match engine.synchronize_hook_locked(&settings, &package) {
                    Ok(hook) => (Some(hook), None),
                    Err(error) => {
                        engine.log.error(format!("the boot hook could not be changed: {error}"));
                        (None, Some(error.to_string()))
                    }
                };
                Ok(json!({ "report": CommandLine::json(&report)?, "hook": CommandLine::json(&hook)?, "hookFailure": hook_failure }))
            }
            Command::Revert => engine.revert().map(|restarted| json!({ "restarted": restarted })),
            Command::SoftRestart { seconds } => {
                let seconds = match seconds {
                    Some(seconds) => *seconds,
                    None => {
                        let _lock = engine.begin()?;
                        Workspace::load_draft(&engine.store, &mut engine.log)?.0.map_or_else(Config::default_guard_seconds, |config| config.guard_seconds)
                    }
                };
                engine.soft_restart(seconds).map(|guard| json!({ "guard": guard }))
            }
            Command::Families => {
                let rules = if Workspace::exists(&engine.store) {
                    let _lock = engine.begin()?;
                    Workspace::load_draft(&engine.store, &mut engine.log)?.0.map(|config| config.rules).unwrap_or_default()
                } else {
                    Vec::new()
                };
                engine.families(&rules).and_then(|families| CommandLine::json(&families))
            }
            Command::AfterBoot => engine.after_boot().and_then(|report| CommandLine::json(&report)),
            Command::Uninstall => engine.uninstall().map(|restarted| json!({ "restarted": restarted })),
            Command::Library(command) => self.library(engine, command),
            Command::Select { slot, font } => self.edit(engine, |workspace, _| workspace.select(*slot, font.clone())),
            Command::Config(command) => self.config(engine, command),
            Command::Settings(command) => self.settings(engine, command),
            Command::Hook(HookCommand::Install) => {
                let package = self.package()?.to_string();
                engine.install_hook(&package).and_then(|hook| CommandLine::json(&hook))
            }
            Command::Hook(HookCommand::Remove) => engine.remove_hook().and_then(|hook| CommandLine::json(&hook)),
            Command::Migrate { directory } => self.migrate(engine, directory),
            Command::Inspect(source) => {
                let source = source.font_source();
                FontInfo::inspect(&source)
                    .map_err(|error| DropletError::Font { path: source.path.clone(), source: error })
                    .and_then(|info| CommandLine::json(&info))
            }
            Command::Hash(source) => {
                let source = source.font_source();
                SourceReader::open(&source)
                    .and_then(|mut reader| reader.sha256())
                    .map(|sha256| json!({ "sha256": sha256 }))
                    .map_err(|error| DropletError::io_at("read", &source.path, error))
            }
            Command::Preset { file } => {
                let preset: Preset = CommandLine::parse_json(&CommandLine::read(file)?, "preset")?;
                CommandLine::json(&preset.config())
            }
            Command::Validate { file } => CommandLine::read(file).map(|text| match Config::parse(&text) {
                Ok(config) => json!({ "problems": config.validate() }),
                Err(problem) => json!({ "problems": [problem] }),
            }),
            Command::Version => Ok(json!({ "version": env!("CARGO_PKG_VERSION"), "configVersion": Config::VERSION })),
            Command::Boot => engine.boot(self.package()?).and_then(|report| CommandLine::json(&report)),
            Command::Cleanup => engine.cleanup(self.package()?).map(|cleaned| json!({ "cleaned": cleaned })),
            Command::Service => {
                let package = self.package()?.to_string();
                let service = Service::new(&engine.store);
                engine.service(&package, &service).and_then(|report| CommandLine::json(&report))
            }
            Command::Guard { seconds, pid, after, boot } => {
                if *seconds > Config::MAX_GUARD_SECONDS {
                    return Err(DropletError::Refused(format!("--seconds must be at most {}", Config::MAX_GUARD_SECONDS)));
                }
                let target = match (pid, after, boot) {
                    (Some(pid), None, false) => GuardTarget::Running(*pid),
                    (None, Some(previous), false) => GuardTarget::After(*previous),
                    (None, None, true) => GuardTarget::Boot,
                    _ => return Err(DropletError::Refused("guard needs exactly one of --pid, --after and --boot".to_string())),
                };
                Guard::run(&engine.store, *seconds, target, &mut engine.log).and_then(|outcome| CommandLine::json(&outcome))
            }
        }
    }

    fn library(&self, engine: &mut Engine, command: &LibraryCommand) -> Result<Value, DropletError> {
        match command {
            LibraryCommand::List => {
                let _lock = engine.begin()?;
                let workspace = self.workspace(engine)?;
                CommandLine::json(&workspace.library.fonts)
            }
            LibraryCommand::Import { file, name } => {
                let name = name.clone().unwrap_or_else(|| file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default());
                let mut imported = None;
                let report = self.edit(engine, |workspace, log| {
                    imported = Some(workspace.import(file, &name, log)?);
                    Ok(())
                })?;
                let (font, known) = imported.ok_or_else(|| DropletError::Refused("nothing was imported".to_string()))?;
                Ok(json!({ "font": CommandLine::json(&font)?, "known": known, "workspace": report }))
            }
            LibraryCommand::Remove { font } => self.edit(engine, |workspace, _| workspace.remove_font(font)),
            LibraryCommand::Rename { font, name } => self.edit(engine, |workspace, _| workspace.rename(font, name.as_deref())),
            LibraryCommand::Export { font, to } => {
                let _lock = engine.begin()?;
                let library = FontLibrary::load(&engine.store, &mut engine.log)?;
                library.export(font, to).map(|path| json!({ "path": path }))
            }
        }
    }

    fn config(&self, engine: &mut Engine, command: &ConfigCommand) -> Result<Value, DropletError> {
        match command {
            ConfigCommand::Show => {
                let _lock = engine.begin()?;
                let workspace = self.workspace(engine)?;
                CommandLine::json(&workspace.config)
            }
            ConfigCommand::Import { file } => {
                let config = Config::parse(&CommandLine::read(file)?).map_err(|problem| DropletError::Config(vec![problem]))?;
                self.edit(engine, |workspace, _| workspace.replace(config))
            }
            ConfigCommand::Reset => self.edit(engine, |workspace, _| {
                workspace.reset();
                Ok(())
            }),
            ConfigCommand::Role(RoleCommand::Set { name, role }) => {
                let role: Role = CommandLine::parse_json(role, "role")?;
                self.edit(engine, |workspace, _| {
                    workspace.customize(|config| {
                        if role.name != *name && config.role(&role.name).is_some() {
                            return Err(DropletError::Refused(format!("there is a role {} already", role.name)));
                        }
                        config.replace_role(name, role);
                        Ok(())
                    })
                })
            }
            ConfigCommand::Role(RoleCommand::Remove { name }) => self.edit(engine, |workspace, _| {
                workspace.customize(|config| {
                    if config.role(name).is_none() {
                        return Err(DropletError::Refused(format!("there is no role {name}")));
                    }
                    config.delete_role(name);
                    Ok(())
                })
            }),
            ConfigCommand::Rule(command) => {
                let rule = |text: &str| -> Result<Rule, DropletError> { CommandLine::parse_json(text, "rule") };
                let missing = || DropletError::Refused("the configuration has no such rule".to_string());
                match command {
                    RuleCommand::Add { rule: text, at } => {
                        let rule = rule(text)?;
                        self.edit(engine, |workspace, _| {
                            workspace.customize(|config| {
                                config.insert_rule(*at, rule);
                                Ok(())
                            })
                        })
                    }
                    RuleCommand::Replace { old, new } => {
                        let (old, new) = (rule(old)?, rule(new)?);
                        self.edit(engine, |workspace, _| workspace.customize(|config| config.replace_rule(&old, new).then_some(()).ok_or_else(missing)))
                    }
                    RuleCommand::Remove { rule: text } => {
                        let rule = rule(text)?;
                        self.edit(engine, |workspace, _| workspace.customize(|config| config.delete_rule(&rule).then_some(()).ok_or_else(missing)))
                    }
                    RuleCommand::Move { rule: text, by } => {
                        let rule = rule(text)?;
                        self.edit(engine, |workspace, _| {
                            workspace.customize(|config| {
                                if !config.rules.contains(&rule) {
                                    return Err(missing());
                                }
                                // A move past either end changes nothing; told, not passed over.
                                if config.move_rule(&rule, *by) { Ok(()) } else { Err(DropletError::Refused(format!("the rule cannot move by {by}"))) }
                            })
                        })
                    }
                }
            }
            ConfigCommand::Assign { family, role, font } => {
                let assignment = match (role, font) {
                    (Some(role), _) => Assignment::Role(role.clone()),
                    (None, Some(font)) => Assignment::Font(font.clone()),
                    (None, None) => return Err(DropletError::Refused("assign needs --role or --font".to_string())),
                };
                self.edit(engine, |workspace, _| {
                    workspace.customize(|config| {
                        config.assign(family, assignment);
                        Ok(())
                    })
                })
            }
            ConfigCommand::Component { action, component } => self.edit(engine, |workspace, _| {
                workspace.configure(|config| {
                    CommandLine::change_list(&mut config.components, *action, component);
                    Ok(())
                })
            }),
            ConfigCommand::Restart { action, target } => self.edit(engine, |workspace, _| {
                workspace.configure(|config| {
                    CommandLine::change_list(&mut config.restart, *action, target);
                    Ok(())
                })
            }),
            ConfigCommand::Guard { seconds } => self.edit(engine, |workspace, _| {
                workspace.configure(|config| {
                    config.guard_seconds = *seconds;
                    Ok(())
                })
            }),
            ConfigCommand::UnknownVersions { value } => self.edit(engine, |workspace, _| {
                workspace.configure(|config| {
                    config.allow_unknown_versions = value.value();
                    Ok(())
                })
            }),
        }
    }

    /// Adds `item` to `list` (once) or removes it.
    fn change_list(list: &mut Vec<String>, action: ListAction, item: &str) {
        match action {
            ListAction::Add if !list.iter().any(|existing| existing == item) => list.push(item.to_string()),
            ListAction::Add => {}
            ListAction::Remove => list.retain(|existing| existing != item),
        }
    }

    fn settings(&self, engine: &mut Engine, command: &SettingsCommand) -> Result<Value, DropletError> {
        match command {
            SettingsCommand::Show => {
                let _lock = engine.begin()?;
                let settings = Settings::load(&Workspace::settings_path(&engine.store))?.unwrap_or_default();
                CommandLine::json(&settings)
            }
            SettingsCommand::Set { name, value } => {
                let package = self.package()?.to_string();
                let _lock = engine.begin()?;
                let path = Workspace::settings_path(&engine.store);
                let mut settings = Settings::load(&path)?.unwrap_or_default();
                match name {
                    SettingName::ApplyAfterBoot => settings.apply_after_boot = value.value(),
                    SettingName::BootHook => settings.boot_hook = value.value(),
                }
                // Stored before the hook changes, so that a failure leaves the choice of the user
                // for the next application to carry out.
                settings.save(&path)?;
                let hook = match name {
                    SettingName::BootHook => {
                        RootAccess::require()?;
                        Some(engine.synchronize_hook_locked(&settings, &package)?)
                    }
                    SettingName::ApplyAfterBoot => None,
                };
                Ok(json!({ "settings": CommandLine::json(&settings)?, "hook": CommandLine::json(&hook)? }))
            }
        }
    }

    /// Takes over the files of the application of an earlier version: its imported fonts (with
    /// their names), its configuration and its settings. Nothing is taken over once the store
    /// has a configuration being edited: then it was done before, and the files the application
    /// still has are leftovers it can delete. The digest of what was applied is that of the
    /// configuration the engine saved last, so that a change made before the update and not
    /// applied stays pending.
    fn migrate(&self, engine: &mut Engine, directory: &Path) -> Result<Value, DropletError> {
        let _lock = engine.begin()?;
        if Workspace::exists(&engine.store) {
            return Ok(json!({ "migrated": false }));
        }
        let legacy: LegacySettings = match fs::read_to_string(directory.join(CommandLine::LEGACY_SETTINGS)) {
            Ok(text) => CommandLine::parse_json(&text, "settings of the earlier version")?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => LegacySettings::default(),
            Err(error) => return Err(DropletError::io_at("read", &directory.join(CommandLine::LEGACY_SETTINGS), error)),
        };
        let names: std::collections::HashMap<String, String> = fs::read_to_string(directory.join("library.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<LegacyFont>>(&text).ok())
            .map(|fonts| fonts.into_iter().map(|font| (font.id, font.name)).collect())
            .unwrap_or_default();
        // The draft is what marks the store as migrated, and opening the workspace writes it: if
        // anything after fails, it is removed again so that the next run starts over instead of
        // reporting a migration that did not happen.
        let result = self.take_over(engine, directory, legacy, &names);
        if result.is_err() {
            let _ = fs::remove_file(Workspace::draft_path(&engine.store));
        }
        result
    }

    fn take_over(
        &self,
        engine: &mut Engine,
        directory: &Path,
        legacy: LegacySettings,
        names: &std::collections::HashMap<String, String>,
    ) -> Result<Value, DropletError> {
        let mut workspace = self.workspace(engine)?;
        let mut imported = 0;
        if let Ok(entries) = fs::read_dir(directory.join("fonts")) {
            for entry in entries.flatten() {
                let file = entry.file_name().to_string_lossy().into_owned();
                if !FontLibrary::is_font_file_name(&file) {
                    continue;
                }
                let name = names.get(&file[..64]).cloned().unwrap_or_else(|| file.clone());
                match workspace.library.import(&entry.path(), &name, &mut engine.log) {
                    Ok((_, false)) => imported += 1,
                    Ok((_, true)) => {}
                    Err(error) => engine.log.warning(format!("the font {file} of the earlier version was not taken over: {error}")),
                }
            }
        }
        workspace.library.save()?;
        workspace.settings.boot_hook = legacy.boot_hook;
        workspace.settings.apply_after_boot = legacy.apply_after_boot;
        workspace.settings.names = legacy.names;
        let config = match fs::read_to_string(directory.join("config.json")) {
            Ok(text) => match Config::parse(&text) {
                Ok(config) => Some(config),
                Err(problem) => {
                    engine.log.warning(format!("the configuration of the earlier version is not taken over: {problem}"));
                    None
                }
            },
            Err(_) => None,
        };
        match config {
            Some(mut config) => {
                config.synchronize(&workspace.library.fonts);
                config.name_fonts(&workspace.settings.names);
                workspace.config = config;
                workspace.settings.customized = legacy.customized;
            }
            None => workspace.reset(),
        }
        workspace.settings.applied_digest = match engine.store.load_config() {
            Ok(Some(applied)) if legacy.applied => Some(applied.digest()),
            _ => None,
        };
        workspace.save(&engine.store)?;
        engine.log.info(format!("took over the configuration of the earlier version, with {imported} imported fonts"));
        Ok(json!({ "migrated": true, "imported": imported }))
    }
}

impl SourceArguments {
    fn font_source(&self) -> FontSource {
        FontSource { path: self.file.clone(), offset: self.offset, length: self.length }
    }
}

fn main() -> ExitCode {
    let command_line = match CommandLine::try_parse() {
        Ok(command_line) => command_line,
        Err(error) => {
            use clap::error::ErrorKind;
            if matches!(error.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
                let _ = error.print();
                return ExitCode::SUCCESS;
            }
            eprintln!("{}", error.render());
            let message = error.kind().as_str().map_or_else(|| error.to_string(), str::to_string);
            let output = json!({ "ok": false, "error": { "kind": "usage", "message": message }, "log": [] });
            println!("{output}");
            return ExitCode::from(2);
        }
    };
    // An engine the application started through an `su` that raises the calling process itself
    // stays in the cgroup of the application, which the system ends with it; the root groups
    // keep it alive until it finishes.
    if RootAccess::is_root() {
        ControlGroup::leave_application(Path::new("/"));
    }
    let (result, log) = command_line.run();
    let output = match result {
        Ok(result) => json!({ "ok": true, "result": result, "log": log }),
        Err(error) => json!({ "ok": false, "error": { "kind": error.kind(), "message": error.to_string() }, "log": log }),
    };
    println!("{output}");
    if output["ok"] == Value::Bool(true) { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
