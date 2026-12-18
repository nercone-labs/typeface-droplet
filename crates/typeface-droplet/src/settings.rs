use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{DropletError, DurableFile};

/// The choices of the user that are not part of a configuration (`settings.json` of the store).
///
/// Fields this version does not know (written by a newer version) are kept in `other` and
/// written back as they were, so that using an older version never drops a newer choice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub version: u32,
    /// Whether the root manager applies the configuration at every boot, before the framework starts.
    pub boot_hook: bool,
    /// Whether `after-boot` applies the configuration applied last when it is not applied yet.
    pub apply_after_boot: bool,
    /// Whether roles and rules were edited by hand; otherwise they follow the chosen fonts.
    pub customized: bool,
    /// The family names the user wrote for fonts, by font id. Fonts without one get the name
    /// the recommended configuration gives the family they replace.
    pub names: BTreeMap<String, String>,
    /// `Config::digest` of the configuration as it was edited when it was last applied, or
    /// `None` when it is not known (nothing applied since a restoration).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied_digest: Option<String>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            version: Settings::VERSION,
            boot_hook: true,
            apply_after_boot: true,
            customized: false,
            names: BTreeMap::new(),
            applied_digest: None,
            other: Map::new(),
        }
    }
}

impl Settings {
    pub const VERSION: u32 = 1;
    pub const FILE_MODE: u32 = 0o600;

    /// The settings stored at `path`, or the defaults when there are none. A file that cannot
    /// be decoded is an error rather than the defaults: replacing it would lose the user's
    /// choices, and the defaults may apply fonts after a boot that the user turned off.
    pub fn load(path: &Path) -> Result<Option<Settings>, DropletError> {
        match fs::read_to_string(path) {
            Ok(text) => {
                serde_json::from_str(&text).map(Some).map_err(|error| DropletError::Config(vec![format!("{} cannot be read: {error}", path.display())]))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(DropletError::io_at("read", path, error)),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), DropletError> {
        let text = serde_json::to_string_pretty(self).map_err(|error| DropletError::io("serialize the settings", io::Error::other(error)))?;
        DurableFile::write(path, text.as_bytes(), Settings::FILE_MODE, |_| Ok(()))
    }

    /// The name the user wrote for the font `id`.
    pub fn name(&self, id: &str) -> Option<&String> {
        self.names.get(id)
    }

    /// Sets the name of the font `id`, or removes it with `None` or an empty name.
    pub fn set_name(&mut self, id: &str, name: Option<&str>) {
        match name.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => self.names.insert(id.to_string(), name.to_string()),
            None => self.names.remove(id),
        };
    }

    /// Moves the names of renewed fonts (earlier id to new id) to their new ids.
    pub fn renew(&mut self, renewals: &BTreeMap<String, String>) {
        for (earlier, current) in renewals {
            if let Some(name) = self.names.remove(earlier) {
                self.names.entry(current.clone()).or_insert(name);
            }
        }
    }
}
