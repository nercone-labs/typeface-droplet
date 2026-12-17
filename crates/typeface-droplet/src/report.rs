use std::collections::BTreeMap;
use std::path::PathBuf;

use fontxml::{Document, Element, Family};
use serde::Serialize;

use crate::{BootHook, ComponentRecord, DocumentKind, DropletError, GenerationReport, GuardState, InstalledFont, SystemDocument};

/// When a configuration is applied, which decides what the engine does around the mounts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyMode {
    /// The user applies it. A tripped guard is cleared.
    Manual,
    /// The application applies it again after a boot. A tripped guard is respected.
    Boot,
    /// The boot hook applies it before zygote starts. A tripped guard is respected, and the
    /// framework is not running yet: it reads the documents when it starts, so there is no
    /// font service to reload, no component to change and no process to restart.
    EarlyBoot,
}

impl ApplyMode {
    pub fn respects_tripped_guard(&self) -> bool {
        *self != ApplyMode::Manual
    }

    pub fn framework_is_running(&self) -> bool {
        *self != ApplyMode::EarlyBoot
    }
}

/// How the font service took the generated documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReloadOutcome {
    /// The font service serves the generated configuration to every process started from now on.
    Served,
    /// The font service did not reload (it reloads only with fs-verity); a soft restart is needed.
    Ignored,
    /// No rule matched, so the documents name no installed font and nothing changes.
    Unchanged,
    /// The framework has not started yet and reads the documents when it starts.
    AtStart,
}

/// The outcome of `Engine::apply`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    pub generation: u64,
    pub documents: BTreeMap<DocumentKind, GenerationReport>,
    pub fonts: Vec<InstalledFont>,
    pub reload: ReloadOutcome,
    pub restarted: Vec<String>,
    pub guard: Option<u32>,
}

/// The outcome of `Engine::boot`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "outcome")]
pub enum BootReport {
    /// The saved configuration was applied.
    Applied { report: ApplyReport },
    /// The saved configuration is already applied in this boot.
    AlreadyApplied,
    /// No configuration is saved.
    NothingSaved,
    /// The application is not installed; a cleanup process removes the engine's traces once
    /// the system has started and the package manager confirms it.
    Uninstalled { cleanup: u32 },
}

/// One family of a system document, as listed for user interfaces.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FamilyInfo {
    pub kind: DocumentKind,
    /// `family`, `family-list` or `alias`.
    pub element: String,
    pub name: Option<String>,
    pub languages: Vec<String>,
    pub variant: Option<String>,
    pub files: Vec<String>,
    /// For an alias: the family it refers to.
    pub to: Option<String>,
}

impl FamilyInfo {
    /// The families, family lists and aliases of `documents`, in document order.
    pub fn list(documents: Vec<SystemDocument>) -> Result<Vec<FamilyInfo>, DropletError> {
        let mut families = Vec::new();
        for original in documents {
            let kind = original.kind;
            let document = Document::parse(original.text).map_err(|source| DropletError::Document { path: kind.path().to_path_buf(), source })?;
            families.extend(document.items.iter().filter_map(|item| FamilyInfo::of(kind, &item.element)));
        }
        Ok(families)
    }

    /// The description of `element`, or `None` for an element that is not a family, a family
    /// list or an alias.
    pub fn of(kind: DocumentKind, element: &Element) -> Option<FamilyInfo> {
        let (name, languages, variant, to) = match element {
            Element::Family(family) => {
                ("family", family.languages().into_iter().map(str::to_string).collect(), family.attributes.get(Family::VARIANT).map(str::to_string), None)
            }
            Element::FamilyList(_) => ("family-list", Vec::new(), None, None),
            Element::Alias(alias) => ("alias", Vec::new(), None, alias.to().map(str::to_string)),
            Element::Other(_) => return None,
        };
        Some(FamilyInfo {
            kind,
            element: name.to_string(),
            name: element.name().map(str::to_string),
            languages,
            variant,
            files: element.fonts().iter().map(|font| font.file.clone()).collect(),
            to,
        })
    }
}

/// The state of the system as the engine sees it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusReport {
    pub api: Option<u32>,
    pub uid: u32,
    /// Whether the system shows a generated document (of any store) now.
    pub applied: bool,
    /// Whether a configuration is saved for the boot hook.
    pub saved: bool,
    pub generation: u64,
    /// Documents currently covered by a generated document.
    pub mounted: Vec<DocumentKind>,
    pub directories: Vec<PathBuf>,
    /// Installed fonts the font service is currently serving.
    pub served: Vec<String>,
    pub guard: GuardState,
    pub components: Vec<ComponentRecord>,
    pub documents: Vec<DocumentKind>,
    pub hook: BootHook,
}
