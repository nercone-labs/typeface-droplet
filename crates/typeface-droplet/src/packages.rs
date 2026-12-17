use std::fs;
use std::path::PathBuf;

/// Directories that applications are installed into, read directly from the file system, so
/// that an installation can be told before the package manager runs (as the boot hook must).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageDirectories {
    pub paths: Vec<PathBuf>,
}

impl PackageDirectories {
    /// The directory the package manager installs applications into. Applications live in
    /// `<directory>/<package>-<suffix>` or, since Android 11, in
    /// `<directory>/~~<random>/<package>-<suffix>`.
    pub const SYSTEM: &'static str = "/data/app";
    /// The mount points of storage devices adopted as internal storage, one per volume, each
    /// with an `app` directory of the same layout.
    pub const ADOPTED_STORAGE: &'static str = "/mnt/expand";

    pub fn new(paths: Vec<PathBuf>) -> PackageDirectories {
        PackageDirectories { paths }
    }

    /// `/data/app`, and `app` of every adopted storage device under `/mnt/expand`. Before the
    /// framework starts, adopted storage is not mounted yet; its directories are then unreadable,
    /// which counts as holding every package.
    pub fn system() -> PackageDirectories {
        let mut paths = vec![PathBuf::from(PackageDirectories::SYSTEM)];
        if let Ok(volumes) = fs::read_dir(PackageDirectories::ADOPTED_STORAGE) {
            paths.extend(volumes.flatten().map(|volume| volume.path().join("app")));
        }
        PackageDirectories::new(paths)
    }

    /// Whether one of the directories holds an installation of `package`: `<package>-<suffix>`,
    /// directly or inside a `~~<random>` directory. A directory that cannot be read counts as
    /// holding it, so that the engine never gives up on a configuration only because it cannot look.
    pub fn contains(&self, package: &str) -> bool {
        let prefix = format!("{package}-");
        let installs = |name: &str| name.starts_with(&prefix);
        self.paths.iter().any(|directory| match fs::read_dir(directory) {
            Err(_) => true,
            Ok(entries) => entries.flatten().any(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                installs(&name)
                    || (name.starts_with("~~")
                        && fs::read_dir(entry.path()).is_ok_and(|inner| inner.flatten().any(|child| installs(&child.file_name().to_string_lossy()))))
            }),
        })
    }
}
