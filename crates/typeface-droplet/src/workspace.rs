use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::{Config, DropletError, DurableFile, FontLibrary, FontStore, LibraryFont, Log, Selection, Settings, Slot};

/// What the user edits: the configuration (`draft.json`), the settings (`settings.json`) and the
/// font library, as one value loaded and saved together under the lock of the store.
///
/// The configuration being edited is kept apart from the one applied last (`config.json`, which
/// the boot hook applies), so that an edit never changes what a boot applies until the user
/// applies it. Its `fonts` list every font of the library, so that roles may use any of them;
/// applying installs only the fonts the rules use.
pub struct Workspace {
    pub config: Config,
    pub settings: Settings,
    pub library: FontLibrary,
    /// Where a configuration that could not be read was moved by this load, if it was.
    pub set_aside: Option<PathBuf>,
}

impl Workspace {
    /// The suffix of a configuration that could not be read, moved aside.
    pub const UNREADABLE_SUFFIX: &'static str = ".unreadable";
    pub const FILE_MODE: u32 = 0o600;

    pub fn draft_path(store: &FontStore) -> PathBuf {
        store.root.join("draft.json")
    }

    pub fn settings_path(store: &FontStore) -> PathBuf {
        store.root.join("settings.json")
    }

    /// Whether the store holds a workspace (the user has used this version, or one was migrated).
    pub fn exists(store: &FontStore) -> bool {
        Workspace::draft_path(store).is_file()
    }

    /// Loads the workspace and brings it up to date, storing what changed: the bundled fonts of
    /// `apk` are read again when it changed, and the configuration and the names follow a bundled
    /// font that a new release replaced; a missing configuration becomes the recommended one; the
    /// configuration lists the fonts of the library. Without `apk`, the bundled fonts are kept as
    /// they were read last. Every step gives the same result when it is repeated, so a process
    /// that ends in between loses nothing: the library is stored last, and until then the next
    /// load finds the same renewals.
    pub fn open(store: &FontStore, apk: Option<&Path>, log: &mut Log) -> Result<Workspace, DropletError> {
        store.prepare()?;
        let mut library = FontLibrary::load(store, log)?;
        let renewals = match apk {
            Some(apk) => library.synchronize_bundled(apk, log)?,
            None => BTreeMap::new(),
        };
        let stored_settings = Settings::load(&Workspace::settings_path(store))?;
        let mut settings = stored_settings.clone().unwrap_or_default();
        settings.renew(&renewals);
        let (stored, set_aside) = Workspace::load_draft(store, log)?;
        let mut workspace = Workspace { config: stored.clone().unwrap_or_else(Config::empty), settings, library, set_aside };
        match &stored {
            None => {
                workspace.config = workspace.recommended();
                workspace.settings.customized = false;
            }
            Some(_) => {
                workspace.config.replace_fonts(&renewals);
                workspace.config.synchronize(&workspace.library.fonts);
                workspace.config.name_fonts(&workspace.settings.names);
            }
        }
        if stored_settings.as_ref() != Some(&workspace.settings) {
            workspace.settings.save(&Workspace::settings_path(store))?;
        }
        if stored.as_ref() != Some(&workspace.config) {
            workspace.save_draft(store)?;
        }
        if apk.is_some() || !FontLibrary::new(store).index_path.is_file() {
            workspace.library.save()?;
        }
        if !renewals.is_empty() {
            log.info(format!("{} bundled fonts were replaced by a new release", renewals.len()));
        }
        Ok(workspace)
    }

    /// The stored configuration, or `None` when there is none. A file that cannot be decoded, or
    /// that is of another version, is moved aside (`<file>.<time>.unreadable`) rather than
    /// replaced, so that rules the user wrote, or fields of a newer version, are never lost; a
    /// failure to read the file at all is an error, as the file may be fine.
    pub fn load_draft(store: &FontStore, log: &mut Log) -> Result<(Option<Config>, Option<PathBuf>), DropletError> {
        let path = Workspace::draft_path(store);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((None, None)),
            Err(error) => return Err(DropletError::io_at("read", &path, error)),
        };
        match Config::parse(&text) {
            Ok(config) => Ok((Some(config), None)),
            Err(problem) => {
                let aside = PathBuf::from(format!("{}.{}{}", path.display(), Log::now(), Workspace::UNREADABLE_SUFFIX));
                fs::rename(&path, &aside).map_err(|error| DropletError::io_at("move aside", &path, error))?;
                log.warning(format!("the configuration cannot be read ({problem}); it was kept as {}", aside.display()));
                Ok((None, Some(aside)))
            }
        }
    }

    pub fn save_draft(&self, store: &FontStore) -> Result<(), DropletError> {
        let text = serde_json::to_string_pretty(&self.config).map_err(|error| DropletError::io("serialize the configuration", io::Error::other(error)))?;
        DurableFile::write(&Workspace::draft_path(store), text.as_bytes(), Workspace::FILE_MODE, |_| Ok(()))
    }

    /// Stores the settings, then the configuration.
    pub fn save(&self, store: &FontStore) -> Result<(), DropletError> {
        self.settings.save(&Workspace::settings_path(store))?;
        self.save_draft(store)
    }

    /// The recommended configuration (the behaviour of TypeFace Magic) with the bundled fonts.
    pub fn recommended(&self) -> Config {
        self.compose(&Selection::recommended(&self.library.fonts), None)
    }

    /// The configuration the recommended rules make of `selection`. Components, restart targets
    /// and the other options are taken from `base` when there is one. Fonts are named as the
    /// user named them, or else as the recommended configuration names them.
    pub fn compose(&self, selection: &Selection, base: Option<&Config>) -> Config {
        let names = &self.settings.names;
        let mut named = base.cloned().unwrap_or_else(Config::empty);
        named.synchronize(&self.library.fonts);
        for entry in &mut named.fonts {
            entry.rename = names.get(&entry.id).cloned();
        }
        let preset = selection.preset(&named).config();
        let mut composed = preset.clone();
        if let Some(base) = base {
            composed.components = base.components.clone();
            composed.restart = base.restart.clone();
            composed.guard_seconds = base.guard_seconds;
            composed.allow_unknown_versions = base.allow_unknown_versions;
        }
        composed.synchronize(&self.library.fonts);
        for entry in &mut composed.fonts {
            entry.rename = preset.font(&entry.id).and_then(|font| font.rename.clone()).or_else(|| names.get(&entry.id).cloned());
        }
        composed
    }

    /// The fonts chosen for the slots by the configuration.
    pub fn selection(&self) -> Selection {
        Selection::of(&self.config, &self.library.fonts)
    }

    /// Puts `font` (or nothing) into `slot`. A font the library does not have is refused.
    pub fn select(&mut self, slot: Slot, font: Option<String>) -> Result<(), DropletError> {
        if let Some(id) = &font
            && self.library.font(id).is_none()
        {
            return Err(DropletError::Refused(format!("the library has no font {id}")));
        }
        let selection = self.selection().with(slot, font);
        if self.settings.customized {
            selection.apply_to(&mut self.config, &self.library.fonts);
        } else {
            self.config = self.compose(&selection, Some(&self.config.clone()));
        }
        Ok(())
    }

    /// Sets the family name written into the font `id`, or with `None` the name the
    /// configuration gives it.
    pub fn rename(&mut self, id: &str, name: Option<&str>) -> Result<(), DropletError> {
        if self.library.font(id).is_none() {
            return Err(DropletError::Refused(format!("the library has no font {id}")));
        }
        if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty())
            && !Config::is_valid_name(name)
        {
            return Err(DropletError::Refused(format!("a font name must be 1 to {} printable characters", Config::MAX_NAME_LENGTH)));
        }
        self.settings.set_name(id, name);
        if self.settings.customized {
            let rename = self.settings.name(id).cloned();
            for entry in &mut self.config.fonts {
                if entry.id == id {
                    entry.rename = rename.clone();
                }
            }
        } else {
            let selection = self.selection();
            self.config = self.compose(&selection, Some(&self.config.clone()));
        }
        Ok(())
    }

    /// Edits roles and rules by hand: from then on, choosing fonts only changes the faces of the
    /// roles.
    pub fn customize(&mut self, edit: impl FnOnce(&mut Config) -> Result<(), DropletError>) -> Result<(), DropletError> {
        self.edit(edit)?;
        self.settings.customized = true;
        Ok(())
    }

    /// Changes options that do not touch roles and rules.
    pub fn configure(&mut self, edit: impl FnOnce(&mut Config) -> Result<(), DropletError>) -> Result<(), DropletError> {
        self.edit(edit)
    }

    /// Applies `edit` to a copy of the configuration and keeps it, unless the edit brought a
    /// problem the configuration did not have (`Config::validate`). Problems that were there
    /// before stay allowed, so that one of them never blocks every other edit.
    pub fn edit(&mut self, edit: impl FnOnce(&mut Config) -> Result<(), DropletError>) -> Result<(), DropletError> {
        let before = self.config.validate();
        let mut config = self.config.clone();
        edit(&mut config)?;
        let new: Vec<String> = config.validate().into_iter().filter(|problem| !before.contains(problem)).collect();
        if !new.is_empty() {
            return Err(DropletError::Config(new));
        }
        self.config = config;
        Ok(())
    }

    /// Replaces the configuration with `config`, as edited by hand. Its fonts follow the library:
    /// a role that uses a font the library does not have is refused by the check.
    pub fn replace(&mut self, mut config: Config) -> Result<(), DropletError> {
        config.synchronize(&self.library.fonts);
        config.name_fonts(&self.settings.names);
        config.check()?;
        self.config = config;
        self.settings.customized = true;
        Ok(())
    }

    /// Returns to the recommended configuration with the bundled fonts.
    pub fn reset(&mut self) {
        self.config = self.recommended();
        self.settings.customized = false;
    }

    /// Imports the font file `path` into the library; the configuration lists it from then on.
    pub fn import(&mut self, path: &Path, name: &str, log: &mut Log) -> Result<(LibraryFont, bool), DropletError> {
        let imported = self.library.import(path, name, log)?;
        self.library.save()?;
        self.config.synchronize(&self.library.fonts);
        self.config.name_fonts(&self.settings.names);
        Ok(imported)
    }

    /// Removes an imported font that no role uses; a font a role uses is refused.
    pub fn remove_font(&mut self, id: &str) -> Result<(), DropletError> {
        let roles: Vec<&str> = self.config.roles.iter().filter(|role| role.faces.iter().any(|face| face.font == id)).map(|role| role.name.as_str()).collect();
        if !roles.is_empty() {
            return Err(DropletError::Refused(format!("the font is used by the roles {}", roles.join(", "))));
        }
        if !self.library.remove(id)? {
            return Err(DropletError::Refused(format!("the library has no imported font {id}")));
        }
        self.config.synchronize(&self.library.fonts);
        self.settings.names.remove(id);
        Ok(())
    }

    /// The configuration to apply: the one edited, with its fonts where the library has them now.
    pub fn applying(&self) -> Config {
        let mut config = self.config.clone();
        config.relocate(&self.library.fonts);
        config
    }

    /// Whether the configuration changed since it was last applied, while it is applied (`saved`
    /// for the boot hook and shown by the system now). Unknown (no digest) is not a change.
    pub fn pending(&self, saved: bool, shown: bool) -> bool {
        saved && shown && self.settings.applied_digest.as_ref().is_some_and(|digest| *digest != self.config.digest())
    }
}
