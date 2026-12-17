use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

/// One line of `/proc/<pid>/mountinfo` (see proc_pid_mountinfo(5)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountEntry {
    pub id: u32,
    pub parent_id: u32,
    pub device: String,
    /// The path inside the source file system that is mounted.
    pub root: PathBuf,
    pub mount_point: PathBuf,
    pub options: String,
    /// Optional fields such as `shared:1` or `master:2`.
    pub propagation: Vec<String>,
    pub file_system: String,
    pub source: String,
    pub super_options: String,
}

impl MountEntry {
    /// Parses one line. The line is bytes: the kernel escapes only the space, tab, line feed and
    /// backslash of a path, and leaves every other byte as it is, so a line need not be UTF-8.
    pub fn parse(line: impl AsRef<[u8]>) -> Option<MountEntry> {
        let mut fields = line.as_ref().split(|byte| *byte == b' ');
        let mut text = || -> Option<String> { Some(String::from_utf8_lossy(fields.next()?).into_owned()) };
        let id = text()?.parse().ok()?;
        let parent_id = text()?.parse().ok()?;
        let device = text()?;
        let root = PathBuf::from(MountEntry::unescape(fields.next()?));
        let mount_point = PathBuf::from(MountEntry::unescape(fields.next()?));
        let options = String::from_utf8_lossy(fields.next()?).into_owned();
        let mut propagation = Vec::new();
        loop {
            let field = fields.next()?;
            if field == b"-" {
                break;
            }
            propagation.push(String::from_utf8_lossy(field).into_owned());
        }
        let file_system = MountEntry::unescape(fields.next()?).to_string_lossy().into_owned();
        let source = MountEntry::unescape(fields.next()?).to_string_lossy().into_owned();
        let super_options = fields.next().map(|field| String::from_utf8_lossy(field).into_owned()).unwrap_or_default();
        Some(MountEntry { id, parent_id, device, root, mount_point, options, propagation, file_system, source, super_options })
    }

    /// Decodes the octal escapes (`\040` for a space, and so on) the kernel uses in paths.
    /// Paths are bytes, which need not be UTF-8, so the result is an `OsString`.
    pub fn unescape(field: impl AsRef<[u8]>) -> OsString {
        let bytes = field.as_ref();
        let mut output = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'\\' && index + 4 <= bytes.len() && bytes[index + 1..index + 4].iter().all(|digit| (b'0'..=b'7').contains(digit)) {
                let value = bytes[index + 1..index + 4].iter().fold(0u32, |value, digit| value * 8 + u32::from(digit - b'0'));
                if let Ok(byte) = u8::try_from(value) {
                    output.push(byte);
                    index += 4;
                    continue;
                }
            }
            output.push(bytes[index]);
            index += 1;
        }
        OsString::from_vec(output)
    }

    pub fn is_shared(&self) -> bool {
        self.propagation.iter().any(|field| field.starts_with("shared:"))
    }
}

/// The mounts visible to a process, in mount order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MountTable {
    pub entries: Vec<MountEntry>,
}

impl MountTable {
    /// Parses the text of a mountinfo file; lines that do not parse are left out.
    pub fn parse(text: impl AsRef<[u8]>) -> MountTable {
        MountTable { entries: text.as_ref().split(|byte| *byte == b'\n').filter_map(MountEntry::parse).collect() }
    }

    /// The mounts of the calling thread's mount namespace.
    pub fn current() -> io::Result<MountTable> {
        Ok(MountTable::parse(fs::read("/proc/thread-self/mountinfo").or_else(|_| fs::read("/proc/self/mountinfo"))?))
    }

    pub fn of_process(pid: u32) -> io::Result<MountTable> {
        Ok(MountTable::parse(fs::read(format!("/proc/{pid}/mountinfo"))?))
    }

    /// Every mount whose mount point is exactly `path`, bottom first.
    pub fn at<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = &'a MountEntry> + 'a {
        self.entries.iter().filter(move |entry| entry.mount_point == path)
    }

    /// The topmost mount at `path`: the one that path lookups resolve to.
    /// A mount stacked on another mount at the same path has that mount as its parent,
    /// so the topmost one is the mount that is not the parent of any other mount there.
    pub fn top(&self, path: &Path) -> Option<&MountEntry> {
        let stack: Vec<&MountEntry> = self.entries.iter().filter(|entry| entry.mount_point == path).collect();
        stack.iter().copied().find(|entry| !stack.iter().any(|other| other.parent_id == entry.id))
    }

    /// The mount that contains `path`: the topmost mount at the deepest mount point that is
    /// `path` or one of its ancestors.
    pub fn containing(&self, path: &Path) -> Option<&MountEntry> {
        let deepest = self.entries.iter().filter(|entry| path.starts_with(&entry.mount_point)).max_by_key(|entry| entry.mount_point.components().count())?;
        self.top(&deepest.mount_point)
    }
}
