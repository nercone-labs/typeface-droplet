use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use android::PackageManager;
use archive::{CompressionMethod, ZipArchive};
use serde::{Deserialize, Serialize};

use crate::{DropletError, DurableFile, FaceInfo, FontInfo, FontSource, FontStore, Log, SourceReader};

/// Where a font of the library comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FontOrigin {
    /// An uncompressed asset of the application's APK, read in place.
    Bundled,
    /// A file the user imported, copied into the library directory of the store.
    Imported,
}

/// A font the user can choose.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFont {
    /// The SHA-256 of the font bytes; the id of the font in configurations.
    pub id: String,
    pub source: FontSource,
    pub info: FontInfo,
    pub origin: FontOrigin,
    /// For a bundled font, its asset name under `fonts/`; for an imported font, the name of the
    /// file it was imported from.
    pub name: String,
}

impl LibraryFont {
    /// The first face, which a library font is chosen by.
    pub fn face(&self) -> Option<&FaceInfo> {
        self.info.faces.first()
    }

    pub fn italic(&self) -> bool {
        self.face().is_some_and(|face| face.italic)
    }

    /// The name shown to users: the family and the subfamily of the first face (other than
    /// Regular), or else the file name.
    pub fn label(&self) -> String {
        let Some(face) = self.face() else { return self.name.clone() };
        let parts: Vec<&str> = [face.family.as_deref(), face.subfamily.as_deref().filter(|subfamily| *subfamily != "Regular")].into_iter().flatten().collect();
        if parts.is_empty() { self.name.clone() } else { parts.join(" ") }
    }
}

/// The identity of the APK the bundled fonts were read from: an update of the application
/// installs a new file, so a file of the same path, size and time of change is the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct APKStamp {
    pub path: PathBuf,
    pub size: u64,
    pub modified: i64,
    pub modified_nanos: i64,
}

impl APKStamp {
    pub fn of(path: &Path) -> io::Result<APKStamp> {
        let metadata = fs::metadata(path)?;
        Ok(APKStamp { path: path.to_path_buf(), size: metadata.len(), modified: metadata.mtime(), modified_nanos: metadata.mtime_nsec() })
    }
}

/// The stored form of the library (`library.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryIndex {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apk: Option<APKStamp>,
    #[serde(default)]
    pub fonts: Vec<LibraryFont>,
}

/// The fonts the user can choose: the fonts bundled in the application's APK and the fonts the
/// user imported, kept by the engine in its store.
///
/// Bundled fonts are uncompressed assets, referred to in place as a range of the APK, so they are
/// never copied; they are read again only when the APK changed (`APKStamp`). Imported fonts are
/// copied into `library/` of the store as `<sha256>.<format>`. The list is `library.json`; when it
/// is missing or damaged, the imported fonts are found again from their files.
pub struct FontLibrary {
    pub directory: PathBuf,
    pub index_path: PathBuf,
    pub apk: Option<APKStamp>,
    pub fonts: Vec<LibraryFont>,
}

impl FontLibrary {
    pub const VERSION: u32 = 1;
    /// The directory of the bundled fonts inside the APK.
    pub const ASSET_PREFIX: &'static str = "assets/fonts/";
    pub const EXTENSIONS: [&'static str; 3] = ["ttf", "otf", "ttc"];
    /// The copy of a font being imported, in the library directory.
    pub const TEMPORARY: &'static str = ".import.tmp";
    /// The largest font file the library takes.
    pub const MAX_FONT_SIZE: u64 = 512 * 1024 * 1024;
    /// The mode of an imported font: only the engine reads it.
    pub const FILE_MODE: u32 = 0o600;
    /// The mode of a copy for the application's previews: its owner, the application, reads it.
    pub const PREVIEW_MODE: u32 = 0o600;

    pub fn new(store: &FontStore) -> FontLibrary {
        FontLibrary { directory: store.root.join("library"), index_path: store.root.join("library.json"), apk: None, fonts: Vec::new() }
    }

    /// The library as it is stored. A list that cannot be read is replaced by the imported fonts
    /// found from their files, with a warning; nothing is written here.
    pub fn load(store: &FontStore, log: &mut Log) -> Result<FontLibrary, DropletError> {
        let mut library = FontLibrary::new(store);
        match fs::read_to_string(&library.index_path) {
            Ok(text) => match serde_json::from_str::<LibraryIndex>(&text) {
                Ok(index) if index.version == FontLibrary::VERSION => {
                    library.apk = index.apk;
                    library.fonts = index.fonts;
                }
                Ok(index) => log.warning(format!("the library list is of version {}; the imported fonts are found from their files", index.version)),
                Err(error) => log.warning(format!("the library list cannot be read ({error}); the imported fonts are found from their files")),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(DropletError::io_at("read", &library.index_path, error)),
        }
        library.fonts.retain(|font| font.origin == FontOrigin::Bundled || font.source.path.is_file());
        library.recover(log);
        library.sort();
        Ok(library)
    }

    /// Stores the list durably.
    pub fn save(&self) -> Result<(), DropletError> {
        let index = LibraryIndex { version: FontLibrary::VERSION, apk: self.apk.clone(), fonts: self.fonts.clone() };
        let text = serde_json::to_string_pretty(&index).map_err(|error| DropletError::io("serialize the library", io::Error::other(error)))?;
        DurableFile::write(&self.index_path, text.as_bytes(), FontLibrary::FILE_MODE, |_| Ok(()))
    }

    pub fn font(&self, id: &str) -> Option<&LibraryFont> {
        self.fonts.iter().find(|font| font.id == id)
    }

    /// The bundled font of the asset `name`, if the APK has it.
    pub fn bundled(&self, name: &str) -> Option<&LibraryFont> {
        self.fonts.iter().find(|font| font.origin == FontOrigin::Bundled && font.name == name)
    }

    /// Bundled fonts first, then by family, upright before italic, then by name.
    pub fn sort(&mut self) {
        self.fonts.sort_by(|a, b| {
            let family = |font: &LibraryFont| font.face().and_then(|face| face.family.clone()).unwrap_or_default();
            (a.origin, family(a), a.italic(), &a.name).cmp(&(b.origin, family(b), b.italic(), &b.name))
        });
    }

    /// Whether `name` is the name of an imported font file: its SHA-256 and its format.
    pub fn is_font_file_name(name: &str) -> bool {
        let Some((id, extension)) = name.split_once('.') else { return false };
        id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) && FontLibrary::EXTENSIONS.contains(&extension)
    }

    /// Adds the imported fonts whose files the list lacks, inspected again; their original names
    /// are lost, so they are named after their files. A file whose content no longer has the
    /// SHA-256 it is named after can never be used and is deleted; one that cannot be read now
    /// stays for the next load. A temporary copy left by an interrupted import is deleted.
    pub fn recover(&mut self, log: &mut Log) {
        let _ = fs::remove_file(self.directory.join(FontLibrary::TEMPORARY));
        let Ok(entries) = fs::read_dir(&self.directory) else { return };
        let listed: HashSet<String> = self.fonts.iter().map(|font| font.id.clone()).collect();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !FontLibrary::is_font_file_name(&name) {
                continue;
            }
            let id = name[..64].to_string();
            if listed.contains(&id) {
                continue;
            }
            let source = FontSource::file(entry.path());
            match FontLibrary::describe(&source) {
                Ok((hash, _)) if hash != id => {
                    log.warning(format!("{name} no longer has the content it is named after; it was deleted"));
                    let _ = fs::remove_file(entry.path());
                }
                Ok((_, info)) => {
                    log.info(format!("found the imported font {name} again"));
                    self.fonts.push(LibraryFont { id, source, info, origin: FontOrigin::Imported, name });
                }
                Err(error) => log.warning(format!("{name} cannot be read now; it is kept: {error}")),
            }
        }
    }

    /// The SHA-256 and the description of the font of `source`.
    pub fn describe(source: &FontSource) -> Result<(String, FontInfo), DropletError> {
        let mut reader = SourceReader::open(source).map_err(|error| DropletError::io_at("open", &source.path, error))?;
        let hash = reader.sha256().map_err(|error| DropletError::io_at("read", &source.path, error))?;
        let info = FontInfo::read(&mut reader).map_err(|error| DropletError::Font { path: source.path.clone(), source: error })?;
        Ok((hash, info))
    }

    /// The base APK of `package`: beside the running engine when it runs from the native library
    /// directory of that package (`<directory>/lib/<abi>/<engine>`, the APK being
    /// `<directory>/base.apk`), or else as the package manager names it.
    pub fn locate_apk(package: &str) -> Result<PathBuf, DropletError> {
        if let Ok(executable) = std::env::current_exe()
            && let Some(directory) = executable.parent().and_then(Path::parent).and_then(Path::parent)
            && directory.file_name().is_some_and(|name| name.to_string_lossy().starts_with(&format!("{package}-")))
        {
            let apk = directory.join("base.apk");
            if apk.is_file() {
                return Ok(apk);
            }
        }
        let paths = PackageManager::paths(package)?;
        paths
            .into_iter()
            .find(|path| path.file_name().is_some_and(|name| name == "base.apk"))
            .ok_or_else(|| DropletError::Refused(format!("{package} is not installed, so its bundled fonts cannot be read")))
    }

    /// Reads the bundled fonts of `apk` again when it is not the APK they were read from, and
    /// returns the bundled fonts whose content changed under the same asset name: earlier id to
    /// new id. A font is known by the SHA-256 of its bytes, which a new release of it changes, so
    /// the configuration must follow these. Bundled fonts the APK no longer has leave the list. A
    /// font that cannot be read, or that is compressed in the APK, is left out with a warning.
    pub fn synchronize_bundled(&mut self, apk: &Path, log: &mut Log) -> Result<BTreeMap<String, String>, DropletError> {
        let stamp = APKStamp::of(apk).map_err(|error| DropletError::io_at("read", apk, error))?;
        if self.apk.as_ref() == Some(&stamp) {
            return Ok(BTreeMap::new());
        }
        let file = File::open(apk).map_err(|error| DropletError::io_at("open", apk, error))?;
        let mut archive = ZipArchive::open(io::BufReader::new(file)).map_err(|error| DropletError::io_at("read", apk, io::Error::other(error)))?;
        let assets: Vec<_> = archive
            .entries
            .iter()
            .filter(|entry| {
                entry.name.strip_prefix(FontLibrary::ASSET_PREFIX).is_some_and(|name| {
                    !name.is_empty()
                        && !name.contains('/')
                        && name.rsplit_once('.').is_some_and(|(_, extension)| FontLibrary::EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()))
                })
            })
            .cloned()
            .collect();
        let mut bundled = Vec::new();
        for entry in assets {
            let name = entry.name[FontLibrary::ASSET_PREFIX.len()..].to_string();
            if entry.method != CompressionMethod::Stored || entry.is_encrypted() {
                log.warning(format!("the bundled font {name} is compressed in the APK and cannot be read in place; it is left out"));
                continue;
            }
            let (offset, length) = match archive.data_range(&entry) {
                Ok(range) => range,
                Err(error) => {
                    log.warning(format!("the bundled font {name} cannot be found in the APK; it is left out: {error}"));
                    continue;
                }
            };
            let source = FontSource { path: apk.to_path_buf(), offset, length: Some(length) };
            if let Some(known) = self.fonts.iter().find(|font| font.origin == FontOrigin::Bundled && font.name == name && font.source == source) {
                bundled.push(known.clone());
                continue;
            }
            match FontLibrary::describe(&source) {
                Ok((id, info)) => bundled.push(LibraryFont { id, source, info, origin: FontOrigin::Bundled, name }),
                Err(error) => log.warning(format!("the bundled font {name} cannot be read; it is left out: {error}")),
            }
        }
        let earlier: BTreeMap<&str, &str> =
            self.fonts.iter().filter(|font| font.origin == FontOrigin::Bundled).map(|font| (font.name.as_str(), font.id.as_str())).collect();
        let renewals: BTreeMap<String, String> = bundled
            .iter()
            .filter_map(|font| earlier.get(font.name.as_str()).filter(|id| **id != font.id).map(|id| (id.to_string(), font.id.clone())))
            .collect();
        self.fonts.retain(|font| font.origin == FontOrigin::Imported);
        self.fonts.extend(bundled);
        self.apk = Some(stamp);
        self.sort();
        Ok(renewals)
    }

    /// Imports the font file `path` into the library under the name `name`. Returns the font and
    /// whether the library had it already (the same bytes). A file the engine cannot read as a
    /// font is refused, and nothing of it is kept.
    pub fn import(&mut self, path: &Path, name: &str, log: &mut Log) -> Result<(LibraryFont, bool), DropletError> {
        let size = fs::metadata(path).map_err(|error| DropletError::io_at("read", path, error))?.len();
        if size > FontLibrary::MAX_FONT_SIZE {
            return Err(DropletError::Refused(format!("{} is larger than {} bytes", path.display(), FontLibrary::MAX_FONT_SIZE)));
        }
        let (id, info) = FontLibrary::describe(&FontSource::file(path))?;
        if let Some(known) = self.font(&id) {
            return Ok((known.clone(), true));
        }
        if !FontLibrary::EXTENSIONS.contains(&info.format.as_str()) {
            return Err(DropletError::Refused(format!("unexpected font format {}", info.format)));
        }
        fs::create_dir_all(&self.directory).map_err(|error| DropletError::io_at("create", &self.directory, error))?;
        let target = self.directory.join(format!("{id}.{}", info.format));
        let temporary = self.directory.join(FontLibrary::TEMPORARY);
        let copied = FontLibrary::copy(path, &temporary, &id).and_then(|()| DurableFile::rename(&temporary, &target));
        if copied.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        copied?;
        let font = LibraryFont { id, source: FontSource::file(&target), info, origin: FontOrigin::Imported, name: name.to_string() };
        log.info(format!("imported {} as {}", path.display(), font.label()));
        self.fonts.push(font.clone());
        self.sort();
        Ok((font, false))
    }

    /// Copies `from` to the new file `to` (mode `FILE_MODE`) and syncs it, checking that what was
    /// copied still has the SHA-256 `id`: the source may change while it is read.
    pub fn copy(from: &Path, to: &Path, id: &str) -> Result<(), DropletError> {
        let _ = fs::remove_file(to);
        let mut reader = SourceReader::open(&FontSource::file(from)).map_err(|error| DropletError::io_at("open", from, error))?;
        let mut output = fs::OpenOptions::new();
        std::os::unix::fs::OpenOptionsExt::mode(output.write(true).create_new(true), FontLibrary::FILE_MODE);
        let mut file = output.open(to).map_err(|error| DropletError::io_at("create", to, error))?;
        io::copy(&mut reader, &mut file).map_err(|error| DropletError::io_at("copy to", to, error))?;
        file.sync_all().map_err(|error| DropletError::io_at("write", to, error))?;
        let copied =
            SourceReader::open(&FontSource::file(to)).and_then(|mut reader| reader.sha256()).map_err(|error| DropletError::io_at("read", to, error))?;
        if copied != id {
            return Err(DropletError::Refused(format!("{} changed while it was imported", from.display())));
        }
        Ok(())
    }

    /// Removes the imported font `id`; bundled fonts cannot be removed. The list is stored
    /// without it before its file is deleted, so that a load never finds it again from a file the
    /// list still names. Returns whether a font was removed.
    pub fn remove(&mut self, id: &str) -> Result<bool, DropletError> {
        let Some(position) = self.fonts.iter().position(|font| font.id == id && font.origin == FontOrigin::Imported) else {
            return Ok(false);
        };
        let font = self.fonts.remove(position);
        self.save()?;
        match fs::remove_file(&font.source.path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(DropletError::io_at("remove", &font.source.path, error)),
            _ => Ok(true),
        }
    }

    /// Copies the font `id` into `directory` as `<id>.<format>`, owned by the owner of `directory`
    /// and labeled as it is, so that the application whose directory it is can read it (for its
    /// previews). Returns the path of the copy.
    pub fn export(&self, id: &str, directory: &Path) -> Result<PathBuf, DropletError> {
        let font = self.font(id).ok_or_else(|| DropletError::Refused(format!("the library has no font {id}")))?;
        let metadata = fs::metadata(directory).map_err(|error| DropletError::io_at("read", directory, error))?;
        if !metadata.is_dir() {
            return Err(DropletError::Refused(format!("{} is not a directory", directory.display())));
        }
        let target = directory.join(format!("{}.{}", font.id, font.info.format));
        let temporary = DurableFile::temporary(&target);
        let written = (|| -> Result<(), DropletError> {
            let _ = fs::remove_file(&temporary);
            let mut reader = SourceReader::open(&font.source).map_err(|error| DropletError::io_at("open", &font.source.path, error))?;
            let mut options = fs::OpenOptions::new();
            std::os::unix::fs::OpenOptionsExt::mode(options.write(true).create_new(true), FontLibrary::PREVIEW_MODE);
            let mut file = options.open(&temporary).map_err(|error| DropletError::io_at("create", &temporary, error))?;
            io::copy(&mut reader, &mut file).map_err(|error| DropletError::io_at("copy to", &temporary, error))?;
            file.sync_all().map_err(|error| DropletError::io_at("write", &temporary, error))?;
            std::os::unix::fs::chown(&temporary, Some(metadata.uid()), Some(metadata.gid()))
                .map_err(|error| DropletError::io_at("set the owner of", &temporary, error))?;
            if let Ok(context) = mount::SELinuxContext::get(directory) {
                mount::SELinuxContext::set(&temporary, &context).map_err(|error| DropletError::io_at("label", &temporary, error))?;
            }
            DurableFile::rename(&temporary, &target)
        })();
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        written.map(|()| target)
    }
}
