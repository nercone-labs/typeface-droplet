//! The engine of TypeFace Droplet: replaces the system fonts of Android 13 and later at
//! runtime, without a reboot.
//!
//! - `Config` describes fonts, roles (sets of faces), ordered rules that map system font
//!   families to roles, components to disable and processes to restart.
//! - `FontStore` installs fonts (optionally writing a new family name into them), and keeps
//!   the state, the saved configuration and the log, written durably (`DurableFile`).
//! - `FontPlan` finds the copies of fonts the documents need, and `Generator` rewrites the
//!   system font configuration documents.
//! - `FontDirectory` adds the installed fonts to the read-only system font directories with
//!   a tmpfs skeleton, and `Engine` mounts everything in the mount namespace of init
//!   (`InitNamespace`) and reloads the font service.
//! - `Guard` removes the generated documents if system_server dies right after a reload or
//!   during a boot.
//! - `BootHook` installs a boot script of the root manager (Magisk, KernelSU, APatch) that
//!   applies the saved configuration at every boot, before zygote starts.

mod components;
mod config;
mod daemon;
mod document;
mod durable;
mod engine;
mod error;
mod font_info;
mod generator;
mod guard;
mod hook;
mod init_namespace;
mod journal;
mod library;
mod log;
mod packages;
mod pattern;
mod plan;
mod preset;
mod report;
mod restart;
mod root;
mod selection;
mod service;
mod settings;
mod skeleton;
mod state;
mod store;
mod workspace;

pub use components::Components;
pub use config::{Action, Assignment, Config, Face, FaceStyle, FallbackEntry, FontEntry, FontSource, Matcher, Role, Rule};
pub use daemon::Daemon;
pub use document::{DocumentKind, SystemDocument};
pub use durable::DurableFile;
pub use engine::Engine;
pub use error::DropletError;
pub use font_info::{AxisInfo, FaceInfo, FontInfo, SourceReader};
pub use generator::{GenerationReport, Generator};
pub use guard::{Ending, Guard, GuardTarget, Watch};
pub use hook::{BootHook, RootManager};
pub use init_namespace::InitNamespace;
pub use journal::Journal;
pub use library::{APKStamp, FontLibrary, FontOrigin, LibraryFont, LibraryIndex};
pub use log::{Log, LogLevel, LogLine};
pub use packages::PackageDirectories;
pub use pattern::Pattern;
pub use plan::{FontPlan, GeneratedDocument, OriginalDocument, OriginalFamilies};
pub use preset::Preset;
pub use report::{AfterBootReport, ApplyMode, ApplyReport, BootReport, FamilyInfo, ReloadOutcome, StatusReport};
pub use restart::ProcessRestart;
pub use root::RootAccess;
pub use selection::{Category, Selection, Slot};
pub use service::{Service, ServiceReport};
pub use settings::Settings;
pub use skeleton::FontDirectory;
pub use state::{ComponentRecord, GuardState, MountedDocument, State};
pub use store::{FontKey, FontStore, InstalledFont};
pub use workspace::Workspace;
