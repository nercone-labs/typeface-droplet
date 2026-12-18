use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use android::ComponentName;
use serde::{Deserialize, Serialize};
use sfnt::Tag;

use crate::{DropletError, Pattern};

/// Where the bytes of a font file are: a whole file, or a range of a file
/// (such as an uncompressed asset inside an APK).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FontSource {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "FontSource::is_zero")]
    pub offset: u64,
    /// The length of the range; the rest of the file when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u64>,
}

impl FontSource {
    pub fn file(path: impl Into<PathBuf>) -> FontSource {
        FontSource { path: path.into(), offset: 0, length: None }
    }

    pub fn is_zero(value: &u64) -> bool {
        *value == 0
    }
}

/// A font file known to the configuration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FontEntry {
    /// The lowercase hexadecimal SHA-256 of the source bytes.
    pub id: String,
    pub source: FontSource,
    /// The face of a font collection (TTC) to use; 0 for a single-face file.
    #[serde(default)]
    pub index: u32,
    /// A family name to write into the font's `name` table. Applications that look fonts up
    /// by name rather than through the system configuration (such as Firefox) see this name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rename: Option<String>,
}

/// The style a face provides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FaceStyle {
    Normal,
    Italic,
}

/// One font of a role.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Face {
    /// The `id` of a `FontEntry`.
    pub font: String,
    /// The style; detected from the font (OS/2 and head flags) when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<FaceStyle>,
    /// A fixed weight. For a static font it overrides the weight class of the font;
    /// for a variable font it pins the `wght` axis to this weight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    /// Fixed values of variation axes other than `wght` and `ital`, overriding those of the role.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub axes: BTreeMap<String, f32>,
}

/// A named set of faces that replaces font families.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Role {
    pub name: String,
    pub faces: Vec<Face>,
    /// Fixed values of variation axes other than `wght` and `ital`, for every face.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub axes: BTreeMap<String, f32>,
}

/// What a rule matches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Matcher {
    /// A named family or family list whose name matches.
    Family(Pattern),
    /// A named family or family list that uses a font file whose name, without the
    /// `.ttf`/`.otf`/`.ttc` extension, matches.
    File(Pattern),
    /// An unnamed (fallback) family whose first language tag matches.
    Language(Pattern),
}

/// A family inserted before a matched fallback family.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FallbackEntry {
    pub role: String,
    /// The generic family this font is a fallback for (`serif`, `monospace`, ...),
    /// written as the `fallbackFor` attribute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_for: Option<String>,
}

/// What a rule does to the elements it matches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    /// Replace the fonts of the element with the faces of the role.
    Replace(String),
    /// Insert a fallback family made of these entries before the first matched family.
    /// Only valid with `Matcher::Language`, and only in `<familyset>` documents.
    Prepend(Vec<FallbackEntry>),
}

/// A rule. Rules are tried in order; the first rule that matches an element decides its edit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rule {
    #[serde(rename = "match")]
    pub matcher: Matcher,
    #[serde(flatten)]
    pub action: Action,
}

/// The complete configuration of the engine.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    #[serde(default)]
    pub fonts: Vec<FontEntry>,
    #[serde(default)]
    pub roles: Vec<Role>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// Components (`package/class`) to disable for every user while the configuration is applied.
    #[serde(default)]
    pub components: Vec<String>,
    /// Packages whose processes are restarted after applying, so that they load the new fonts.
    /// `@home` stands for the default home application and `@background` for every process
    /// the activity manager may kill safely (cached and other background processes).
    #[serde(default)]
    pub restart: Vec<String>,
    /// How long to watch system_server after reloading the fonts; 0 disables the guard.
    #[serde(default = "Config::default_guard_seconds")]
    pub guard_seconds: u32,
    /// Accept font configuration documents whose version this engine does not know.
    #[serde(default)]
    pub allow_unknown_versions: bool,
}

impl Config {
    pub const VERSION: u32 = 1;
    pub const HOME: &'static str = "@home";
    pub const BACKGROUND: &'static str = "@background";
    pub const MAX_GUARD_SECONDS: u32 = 3600;
    pub const MAX_NAME_LENGTH: usize = 63;

    pub fn default_guard_seconds() -> u32 {
        60
    }

    pub fn parse(text: &str) -> Result<Config, String> {
        let value: serde_json::Value = serde_json::from_str(text).map_err(|error| format!("invalid configuration JSON: {error}"))?;
        let version = value.get("version").and_then(serde_json::Value::as_u64);
        if version != Some(u64::from(Config::VERSION)) {
            return Err(format!("unsupported configuration version {version:?} (this engine reads version {})", Config::VERSION));
        }
        serde_json::from_value(value).map_err(|error| format!("invalid configuration: {error}"))
    }

    pub fn font(&self, id: &str) -> Option<&FontEntry> {
        self.fonts.iter().find(|font| font.id == id)
    }

    pub fn role(&self, name: &str) -> Option<&Role> {
        self.roles.iter().find(|role| role.name == name)
    }

    /// The roles that some rule uses.
    pub fn used_roles(&self) -> Vec<&Role> {
        let names: HashSet<&str> = self
            .rules
            .iter()
            .flat_map(|rule| match &rule.action {
                Action::Replace(role) => vec![role.as_str()],
                Action::Prepend(entries) => entries.iter().map(|entry| entry.role.as_str()).collect(),
            })
            .collect();
        self.roles.iter().filter(|role| names.contains(role.name.as_str())).collect()
    }

    /// The fonts that a used role uses.
    pub fn used_fonts(&self) -> Vec<&FontEntry> {
        let ids: HashSet<&str> = self.used_roles().iter().flat_map(|role| role.faces.iter().map(|face| face.font.as_str())).collect();
        self.fonts.iter().filter(|font| ids.contains(font.id.as_str())).collect()
    }

    /// Refuses a configuration with problems (`Config::validate`), naming every one.
    pub fn check(&self) -> Result<(), DropletError> {
        let problems = self.validate();
        if problems.is_empty() { Ok(()) } else { Err(DropletError::Config(problems)) }
    }

    /// Checks every reference and value, and returns a description of each problem.
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.version != Config::VERSION {
            problems.push(format!("unsupported configuration version {}", self.version));
        }
        let mut ids = HashSet::new();
        for font in &self.fonts {
            if font.id.len() != 64 || !font.id.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) {
                problems.push(format!("font id \"{}\" is not a lowercase SHA-256", font.id));
            }
            if !ids.insert(font.id.as_str()) {
                problems.push(format!("font id {} is listed twice", font.id));
            }
            if !font.source.path.is_absolute() {
                problems.push(format!("font source {} is not an absolute path", font.source.path.display()));
            }
            if let Some(name) = &font.rename
                && !Config::is_valid_name(name)
            {
                problems.push(format!("font name \"{name}\" must be 1 to {} printable characters", Config::MAX_NAME_LENGTH));
            }
        }
        let mut names = HashSet::new();
        for role in &self.roles {
            if !Config::is_valid_name(&role.name) {
                problems.push(format!("role name \"{}\" must be 1 to {} printable characters", role.name, Config::MAX_NAME_LENGTH));
            }
            if !names.insert(role.name.as_str()) {
                problems.push(format!("role {} is defined twice", role.name));
            }
            if role.faces.is_empty() {
                problems.push(format!("role {} has no faces", role.name));
            }
            problems.extend(Config::axis_problems(&role.axes, &format!("role {}", role.name)));
            for face in &role.faces {
                if self.font(&face.font).is_none() {
                    problems.push(format!("role {} uses an unknown font {}", role.name, face.font));
                }
                if let Some(weight) = face.weight
                    && !(1..=1000).contains(&weight)
                {
                    problems.push(format!("role {} has a face with weight {weight} outside 1 to 1000", role.name));
                }
                problems.extend(Config::axis_problems(&face.axes, &format!("a face of role {}", role.name)));
            }
        }
        for (index, rule) in self.rules.iter().enumerate() {
            let pattern = match &rule.matcher {
                Matcher::Family(pattern) | Matcher::File(pattern) | Matcher::Language(pattern) => pattern,
            };
            if pattern.text().is_empty() {
                problems.push(format!("rule {} has an empty pattern", index + 1));
            }
            match &rule.action {
                Action::Replace(role) => {
                    if self.role(role).is_none() {
                        problems.push(format!("rule {} uses an unknown role {role}", index + 1));
                    }
                }
                Action::Prepend(entries) => {
                    if !matches!(rule.matcher, Matcher::Language(_)) {
                        problems.push(format!("rule {} prepends a fallback family, which needs a language match", index + 1));
                    }
                    if entries.is_empty() {
                        problems.push(format!("rule {} prepends an empty family", index + 1));
                    }
                    for entry in entries {
                        if self.role(&entry.role).is_none() {
                            problems.push(format!("rule {} uses an unknown role {}", index + 1, entry.role));
                        }
                        if entry.fallback_for.as_deref().is_some_and(|name| !Config::is_valid_name(name)) {
                            problems.push(format!("rule {} has an invalid fallbackFor", index + 1));
                        }
                    }
                }
            }
        }
        for component in &self.components {
            if ComponentName::parse(component).is_none() {
                problems.push(format!("component \"{component}\" is not of the form package/class"));
            }
        }
        for target in &self.restart {
            if !Config::is_restart_target(target) {
                problems.push(format!("restart target \"{target}\" is not a package name, {} or {}", Config::HOME, Config::BACKGROUND));
            }
        }
        if self.guard_seconds > Config::MAX_GUARD_SECONDS {
            problems.push(format!("guardSeconds must be at most {}", Config::MAX_GUARD_SECONDS));
        }
        problems
    }

    pub fn axis_problems(axes: &BTreeMap<String, f32>, owner: &str) -> Vec<String> {
        axes.iter()
            .filter_map(|(tag, value)| match Tag::parse(tag) {
                None => Some(format!("{owner} has an invalid axis tag \"{tag}\"")),
                Some(tag) if tag == sfnt::VariationAxis::WEIGHT || tag == sfnt::VariationAxis::ITALIC => {
                    Some(format!("{owner} sets {tag}, which is controlled by weights and styles"))
                }
                Some(_) if !value.is_finite() => Some(format!("{owner} has a non-finite value for {tag}")),
                Some(_) => None,
            })
            .collect()
    }

    pub fn is_valid_name(name: &str) -> bool {
        !name.is_empty() && name.chars().count() <= Config::MAX_NAME_LENGTH && !name.chars().any(char::is_control)
    }

    pub fn is_restart_target(target: &str) -> bool {
        target == Config::HOME || target == Config::BACKGROUND || Config::is_package_name(target)
    }

    pub fn is_package_name(name: &str) -> bool {
        let segments: Vec<&str> = name.split('.').collect();
        segments.len() >= 2
            && segments.iter().all(|segment| {
                segment.chars().next().is_some_and(|first| first.is_ascii_alphabetic())
                    && segment.chars().all(|character| character.is_ascii_alphanumeric() || character == '_')
            })
    }
}

impl Action {
    /// The roles the action uses.
    pub fn roles(&self) -> Vec<&str> {
        match self {
            Action::Replace(role) => vec![role.as_str()],
            Action::Prepend(entries) => entries.iter().map(|entry| entry.role.as_str()).collect(),
        }
    }

    /// The action with the role `from` named `to`.
    pub fn rename_role(&self, from: &str, to: &str) -> Action {
        match self {
            Action::Replace(role) if role == from => Action::Replace(to.to_string()),
            Action::Replace(_) => self.clone(),
            Action::Prepend(entries) => Action::Prepend(
                entries.iter().map(|entry| if entry.role == from { FallbackEntry { role: to.to_string(), ..entry.clone() } } else { entry.clone() }).collect(),
            ),
        }
    }

    /// The action without the role `name`, or `None` if nothing would be left of it.
    pub fn without_role(&self, name: &str) -> Option<Action> {
        match self {
            Action::Replace(role) => (role != name).then(|| self.clone()),
            Action::Prepend(entries) => {
                let rest: Vec<FallbackEntry> = entries.iter().filter(|entry| entry.role != name).cloned().collect();
                (!rest.is_empty()).then_some(Action::Prepend(rest))
            }
        }
    }
}

/// What a family is given by `Config::assign`: an existing role, or a single font, for which a
/// role named after the family is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Assignment {
    Role(String),
    Font(String),
}

impl Config {
    /// A configuration of the current version with nothing in it and the default options.
    pub fn empty() -> Config {
        Config {
            version: Config::VERSION,
            fonts: Vec::new(),
            roles: Vec::new(),
            rules: Vec::new(),
            components: Vec::new(),
            restart: Vec::new(),
            guard_seconds: Config::default_guard_seconds(),
            allow_unknown_versions: false,
        }
    }

    /// The rules whose action uses the role `name`.
    pub fn rules_using(&self, name: &str) -> Vec<&Rule> {
        self.rules.iter().filter(|rule| rule.action.roles().contains(&name)).collect()
    }

    /// Replaces the role `name` with `role`, renaming it in every rule; adds `role` when there is
    /// no role `name`.
    pub fn replace_role(&mut self, name: &str, role: Role) {
        let Some(position) = self.roles.iter().position(|existing| existing.name == name) else {
            self.roles.push(role);
            return;
        };
        let renamed = role.name.clone();
        self.roles[position] = role;
        for rule in &mut self.rules {
            rule.action = rule.action.rename_role(name, &renamed);
        }
    }

    /// Removes the role `name` and every use of it; a rule left with nothing to do is removed.
    pub fn delete_role(&mut self, name: &str) {
        self.roles.retain(|role| role.name != name);
        self.rules = self.rules.iter().filter_map(|rule| rule.action.without_role(name).map(|action| Rule { matcher: rule.matcher.clone(), action })).collect();
    }

    /// Replaces the rule `original` with `rule`, in its place. Rules are found by value, not by
    /// an index that may have changed since it was read; of identical rules, the first is
    /// replaced, which applies the same way. Returns whether `original` was found.
    pub fn replace_rule(&mut self, original: &Rule, rule: Rule) -> bool {
        let Some(index) = self.rules.iter().position(|existing| existing == original) else { return false };
        self.rules[index] = rule;
        true
    }

    /// Inserts `rule` at `index` (at the end when it is past the end).
    pub fn insert_rule(&mut self, index: Option<usize>, rule: Rule) {
        let index = index.unwrap_or(self.rules.len()).min(self.rules.len());
        self.rules.insert(index, rule);
    }

    /// Removes the rule `rule` (the first of identical rules). Returns whether it was found.
    pub fn delete_rule(&mut self, rule: &Rule) -> bool {
        let Some(index) = self.rules.iter().position(|existing| existing == rule) else { return false };
        self.rules.remove(index);
        true
    }

    /// Moves the rule `rule` by `offset` places (negative for earlier). A move past either end,
    /// or of a rule that is not there, changes nothing. Returns whether it moved.
    pub fn move_rule(&mut self, rule: &Rule, offset: i64) -> bool {
        let Some(index) = self.rules.iter().position(|existing| existing == rule) else { return false };
        let Some(target) = i64::try_from(index).ok().and_then(|index| index.checked_add(offset)).and_then(|target| usize::try_from(target).ok()) else {
            return false;
        };
        if target >= self.rules.len() {
            return false;
        }
        let moved = self.rules.remove(index);
        self.rules.insert(target, moved);
        true
    }

    /// A role name that no role has yet, based on `base`: `base`, `base (2)`, `base (3)`, ...
    pub fn unique_role_name(&self, base: &str) -> String {
        let names: HashSet<&str> = self.roles.iter().map(|role| role.name.as_str()).collect();
        (1u32..)
            .map(|number| if number == 1 { base.to_string() } else { format!("{base} ({number})") })
            .find(|name| !names.contains(name.as_str()))
            .unwrap_or_else(|| base.to_string())
    }

    /// Gives the named family `family` a role or a font with a rule that matches its name exactly
    /// and goes first, so that it wins; an earlier rule of the same match is replaced. A font gets
    /// a role of its own, named after the family.
    pub fn assign(&mut self, family: &str, assignment: Assignment) {
        let matcher = Matcher::Family(Pattern::new(family));
        self.rules.retain(|rule| rule.matcher != matcher);
        let role = match assignment {
            Assignment::Role(role) => role,
            Assignment::Font(font) => {
                let name = self.unique_role_name(family);
                self.roles.push(Role {
                    name: name.clone(),
                    faces: vec![Face { font, style: None, weight: None, axes: BTreeMap::new() }],
                    axes: BTreeMap::new(),
                });
                name
            }
        };
        self.rules.insert(0, Rule { matcher, action: Action::Replace(role) });
    }

    /// Replaces the font ids of `ids` (earlier id to new id) in the fonts and the faces.
    pub fn replace_fonts(&mut self, ids: &BTreeMap<String, String>) {
        if ids.is_empty() {
            return;
        }
        let mut seen = HashSet::new();
        let fonts = std::mem::take(&mut self.fonts);
        for mut font in fonts {
            if let Some(id) = ids.get(&font.id) {
                font.id = id.clone();
            }
            if seen.insert(font.id.clone()) {
                self.fonts.push(font);
            }
        }
        for role in &mut self.roles {
            for face in &mut role.faces {
                if let Some(id) = ids.get(&face.font) {
                    face.font = id.clone();
                }
            }
        }
    }

    /// The SHA-256 of what applying the configuration changes: the fonts the roles use (by id,
    /// face and family name, not where their files are), the roles, the rules and the options.
    /// Fonts no role uses are left out, so that importing a font changes nothing here.
    pub fn digest(&self) -> String {
        use sha2::{Digest, Sha256};
        let used: HashSet<&str> = self.roles.iter().flat_map(|role| role.faces.iter().map(|face| face.font.as_str())).collect();
        let mut essence = self.clone();
        essence.fonts =
            self.fonts.iter().filter(|font| used.contains(font.id.as_str())).map(|font| FontEntry { source: FontSource::file(""), ..font.clone() }).collect();
        essence.fonts.sort_by(|a, b| a.id.cmp(&b.id));
        let bytes = serde_json::to_vec(&essence).unwrap_or_default();
        Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

impl Config {
    /// The family names earlier versions wrote into the fonts of the roles sans, serif and mono
    /// when the user named none. The engine now names each copy after the family it replaces,
    /// which a fixed name would prevent, so these are dropped (`Config::name_fonts`).
    pub const FORMER_DEFAULT_NAMES: [&'static str; 3] = ["Roboto", "Noto Serif", "Droid Sans Mono"];

    /// Makes `fonts` list every font of `library`: new fonts are added, fonts the library no
    /// longer has are dropped, and fonts that moved get their new source.
    pub fn synchronize(&mut self, library: &[crate::LibraryFont]) {
        let known: std::collections::HashMap<&str, &FontEntry> = self.fonts.iter().map(|font| (font.id.as_str(), font)).collect();
        let fonts = library
            .iter()
            .map(|font| match known.get(font.id.as_str()) {
                Some(entry) => FontEntry { source: font.source.clone(), ..(*entry).clone() },
                None => FontEntry { id: font.id.clone(), source: font.source.clone(), index: 0, rename: None },
            })
            .collect();
        self.fonts = fonts;
    }

    /// Points the fonts at where `library` has them now (an update of the application moves the
    /// bundled fonts). A font the library no longer has keeps its entry: the engine installed a
    /// copy of it, which it finds by id without opening the source.
    pub fn relocate(&mut self, library: &[crate::LibraryFont]) {
        for entry in &mut self.fonts {
            if let Some(font) = library.iter().find(|font| font.id == entry.id) {
                entry.source = font.source.clone();
            }
        }
    }

    /// Gives every font the family name the user wrote in `names`. A name the configuration has
    /// otherwise stays, unless it is one of `FORMER_DEFAULT_NAMES`.
    pub fn name_fonts(&mut self, names: &BTreeMap<String, String>) {
        for entry in &mut self.fonts {
            entry.rename = names.get(&entry.id).cloned().or_else(|| entry.rename.take().filter(|name| !Config::FORMER_DEFAULT_NAMES.contains(&name.as_str())));
        }
    }
}
