use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;

use fontxml::{Document, Font};

use crate::{Config, DocumentKind, DropletError, FontInfo, FontKey, FontSource, FontStore, GenerationReport, Generator, InstalledFont, Log, SystemDocument};

/// The family names of the original fonts of the system documents, read from their `name`
/// tables (the typographic family, otherwise the legacy family, as Firefox reads them) and
/// remembered by path and face index, so that each font is read once.
#[derive(Default)]
pub struct OriginalFamilies {
    names: RefCell<HashMap<(PathBuf, u32), Option<String>>>,
}

impl OriginalFamilies {
    /// The family name of `font` of a document of `kind`, if its file can be read.
    pub fn family(&self, kind: DocumentKind, font: &Font) -> Option<String> {
        let index = u32::try_from(font.index()).unwrap_or(0);
        let path = kind.font_directory().join(&font.file);
        self.names
            .borrow_mut()
            .entry((path, index))
            .or_insert_with_key(|(path, index)| {
                let info = FontInfo::inspect(&FontSource::file(path)).ok()?;
                info.faces.into_iter().nth(*index as usize)?.family
            })
            .clone()
    }
}

/// An original system document, parsed.
pub struct OriginalDocument {
    pub kind: DocumentKind,
    /// The SELinux context of the system document, which the generated one takes over.
    pub label: Option<String>,
    pub document: Document,
}

impl OriginalDocument {
    pub fn parse(original: SystemDocument) -> Result<OriginalDocument, DropletError> {
        let document = Document::parse(original.text).map_err(|source| DropletError::Document { path: original.kind.path().to_path_buf(), source })?;
        Ok(OriginalDocument { kind: original.kind, label: original.label, document })
    }
}

/// A document generated for this application, written to the store and ready to be mounted.
#[derive(Clone, Debug)]
pub struct GeneratedDocument {
    pub kind: DocumentKind,
    pub path: PathBuf,
    pub report: GenerationReport,
}

/// The documents of a configuration, from their originals to the generated ones.
///
/// Planning comes first and installs nothing: the documents are generated once to learn the
/// family each role replaces first (the `primary` family of the role, whose copies its inserted
/// fallback families use), and once more to collect every copy of a font the documents need
/// (`requested`). Once those copies are installed, `generate` writes the documents.
pub struct FontPlan<'a> {
    pub config: &'a Config,
    /// The API level of the system, which decides what the documents may use.
    pub api: u32,
    pub originals: Vec<OriginalDocument>,
    pub families: OriginalFamilies,
    /// The family name of the copies each role uses in inserted fallback families, by role name.
    pub primary: HashMap<String, Option<String>>,
    /// The copies of fonts the documents need.
    pub requested: BTreeSet<FontKey>,
}

impl<'a> FontPlan<'a> {
    pub fn new(config: &'a Config, api: u32, originals: Vec<SystemDocument>) -> Result<FontPlan<'a>, DropletError> {
        let originals = originals.into_iter().map(OriginalDocument::parse).collect::<Result<_, _>>()?;
        let mut plan = FontPlan { config, api, originals, families: OriginalFamilies::default(), primary: HashMap::new(), requested: BTreeSet::new() };
        let none = HashMap::new();
        for pass in 0..2 {
            plan.requested.clear();
            let mut primary = HashMap::new();
            for original in &plan.originals {
                let family_of = |font: &Font| plan.families.family(original.kind, font);
                let mut generator = Generator::new(original.kind, api, config, &none).with_families(&family_of).with_primary(plan.primary.clone());
                original.document.transform(&mut generator);
                if pass == 0 {
                    for (role, family) in generator.role_families {
                        primary.entry(role).or_insert(family);
                    }
                }
                plan.requested.extend(generator.report.requested);
            }
            if pass == 0 {
                plan.primary = primary;
            }
        }
        Ok(plan)
    }

    /// Generates and checks every document, and writes it to the directory of `generation`
    /// in `store` with the label of its original. Nothing of the system is touched.
    pub fn generate(
        &self,
        store: &FontStore,
        installed: &HashMap<FontKey, InstalledFont>,
        generation: u64,
        log: &mut Log,
    ) -> Result<Vec<GeneratedDocument>, DropletError> {
        let directory = store.generation_directory(generation);
        fs::create_dir_all(&directory).map_err(|error| DropletError::io_at("create", &directory, error))?;
        let mut generated = Vec::new();
        for original in &self.originals {
            let kind = original.kind;
            let family_of = |font: &Font| self.families.family(kind, font);
            let mut generator = Generator::new(kind, self.api, self.config, installed).with_families(&family_of).with_primary(self.primary.clone());
            let output = generator.generate(&original.document).map_err(|reason| DropletError::Generation { path: kind.path().to_path_buf(), reason })?;
            let path = directory.join(kind.file_name());
            if let Err(error) = store.write(&path, output.as_bytes(), original.label.as_deref()) {
                // A label the root domain may not set; the label of the store is readable as well.
                log.warning(format!("cannot give {} the label of the original ({error}); using the label of the store", kind.file_name()));
                store.write(&path, output.as_bytes(), None)?;
            }
            for (family, role) in &generator.report.replaced {
                log.info(format!("{}: {family} -> {role}", kind.file_name()));
            }
            for (language, roles) in &generator.report.inserted {
                log.info(format!("{}: inserted {} before lang={language}", kind.file_name(), roles.join("+")));
            }
            generated.push(GeneratedDocument { kind, path, report: generator.report });
        }
        Ok(generated)
    }
}
