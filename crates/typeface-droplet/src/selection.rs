use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Serialize, Serializer};

use crate::{Config, Face, FaceStyle, FontEntry, FontOrigin, LibraryFont, Preset};

/// A generic family the recommended configuration replaces, through the role of the same name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    Sans,
    Serif,
    Mono,
}

impl Category {
    pub const ALL: [Category; 3] = [Category::Sans, Category::Serif, Category::Mono];

    /// The name of the role of the category.
    pub fn role(&self) -> &'static str {
        match self {
            Category::Sans => Preset::SANS,
            Category::Serif => Preset::SERIF,
            Category::Mono => Preset::MONO,
        }
    }
}

/// A place for one font: a category in one style. Written `sans`, `sans-italic`, `serif`,
/// `serif-italic`, `mono` or `mono-italic`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot {
    pub category: Category,
    pub italic: bool,
}

impl Slot {
    pub const ALL: [Slot; 6] = [
        Slot { category: Category::Sans, italic: false },
        Slot { category: Category::Sans, italic: true },
        Slot { category: Category::Serif, italic: false },
        Slot { category: Category::Serif, italic: true },
        Slot { category: Category::Mono, italic: false },
        Slot { category: Category::Mono, italic: true },
    ];

    pub fn style(&self) -> FaceStyle {
        if self.italic { FaceStyle::Italic } else { FaceStyle::Normal }
    }

    /// The asset name of the bundled font of the slot.
    pub fn bundled(&self) -> &'static str {
        match (self.category, self.italic) {
            (Category::Sans, false) => "Sans.ttf",
            (Category::Sans, true) => "Sans-Italic.ttf",
            (Category::Serif, false) => "Serif.ttf",
            (Category::Serif, true) => "Serif-Italic.ttf",
            (Category::Mono, false) => "Mono.ttf",
            (Category::Mono, true) => "Mono-Italic.ttf",
        }
    }
}

impl fmt::Display for Slot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.category.role())?;
        if self.italic { formatter.write_str("-italic") } else { Ok(()) }
    }
}

impl FromStr for Slot {
    type Err = String;

    fn from_str(text: &str) -> Result<Slot, String> {
        Slot::ALL
            .into_iter()
            .find(|slot| slot.to_string() == text)
            .ok_or_else(|| format!("unknown slot {text}; one of {}", Slot::ALL.iter().map(Slot::to_string).collect::<Vec<_>>().join(", ")))
    }
}

impl Serialize for Slot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// The fonts chosen for the slots, by font id. This is all a user has to decide: the
/// recommended configuration derives the roles and rules from it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Selection {
    pub fonts: BTreeMap<Slot, String>,
}

impl Selection {
    pub fn font(&self, slot: Slot) -> Option<&String> {
        self.fonts.get(&slot)
    }

    /// The selection with `font` (or nothing) in `slot`.
    pub fn with(&self, slot: Slot, font: Option<String>) -> Selection {
        let mut fonts = self.fonts.clone();
        match font {
            Some(font) => fonts.insert(slot, font),
            None => fonts.remove(&slot),
        };
        Selection { fonts }
    }

    /// The bundled fonts in their slots.
    pub fn recommended(library: &[LibraryFont]) -> Selection {
        let fonts = Slot::ALL
            .into_iter()
            .filter_map(|slot| {
                library.iter().find(|font| font.origin == FontOrigin::Bundled && font.name == slot.bundled()).map(|font| (slot, font.id.clone()))
            })
            .collect();
        Selection { fonts }
    }

    /// The style of a face: its own, or else the style of its font.
    pub fn style_of(face: &Face, library: &[LibraryFont]) -> FaceStyle {
        face.style.unwrap_or_else(|| {
            if library.iter().find(|font| font.id == face.font).is_some_and(LibraryFont::italic) { FaceStyle::Italic } else { FaceStyle::Normal }
        })
    }

    /// The selection a configuration makes: the faces of the roles named after the categories,
    /// the first face of each style counting.
    pub fn of(config: &Config, library: &[LibraryFont]) -> Selection {
        let mut fonts = BTreeMap::new();
        for category in Category::ALL {
            let Some(role) = config.role(category.role()) else { continue };
            for face in &role.faces {
                let slot = Slot { category, italic: Selection::style_of(face, library) == FaceStyle::Italic };
                fonts.entry(slot).or_insert_with(|| face.font.clone());
            }
        }
        Selection { fonts }
    }

    /// The input of the recommended configuration, with the font entries (and their family
    /// names) of `config`.
    pub fn preset(&self, config: &Config) -> Preset {
        let entry = |category: Category, italic: bool| -> Option<FontEntry> { self.font(Slot { category, italic }).and_then(|id| config.font(id)).cloned() };
        Preset {
            sans: entry(Category::Sans, false),
            sans_italic: entry(Category::Sans, true),
            serif: entry(Category::Serif, false),
            serif_italic: entry(Category::Serif, true),
            mono: entry(Category::Mono, false),
            mono_italic: entry(Category::Mono, true),
        }
    }

    /// Puts the chosen fonts into the roles of the categories of a configuration whose roles and
    /// rules were edited by hand. Only the font of the first face of each style changes; its
    /// weight, axes and the other faces stay as written. A style without a font loses its faces,
    /// unless that would leave the role without any face. Roles that do not exist stay absent.
    pub fn apply_to(&self, config: &mut Config, library: &[LibraryFont]) {
        for category in Category::ALL {
            let Some(role) = config.role(category.role()).cloned() else { continue };
            let mut faces = role.faces.clone();
            for italic in [false, true] {
                let slot = Slot { category, italic };
                let style = slot.style();
                let index = faces.iter().position(|face| Selection::style_of(face, library) == style);
                match (self.font(slot), index) {
                    (None, _) => faces.retain(|face| Selection::style_of(face, library) != style),
                    (Some(chosen), None) => faces.push(Face { font: chosen.clone(), style: Some(style), weight: None, axes: BTreeMap::new() }),
                    (Some(chosen), Some(index)) if &faces[index].font == chosen => {}
                    (Some(chosen), Some(index)) => {
                        faces[index].font = chosen.clone();
                        faces[index].style = Some(style);
                    }
                }
            }
            if !faces.is_empty() {
                let name = role.name.clone();
                config.replace_role(&name, crate::Role { faces, ..role });
            }
        }
    }
}
