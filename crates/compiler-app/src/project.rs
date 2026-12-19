//! Lazy directory listings for the project explorer. Filesystem work runs off the UI thread.
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub directory: bool,
}

#[derive(Clone, Debug)]
pub enum RowKind {
    Directory { expanded: bool },
    File,
    Notice(String),
}

#[derive(Clone, Debug)]
pub struct Row {
    pub path: PathBuf,
    pub depth: usize,
    pub kind: RowKind,
}

#[derive(Debug, Default)]
struct Directory {
    expanded: bool,
    requested: bool,
    entries: Option<Result<Vec<Entry>, String>>,
}

#[derive(Debug)]
pub struct Project {
    pub root: PathBuf,
    pub rows: Vec<Row>,
    pub cargo: bool,
    directories: BTreeMap<PathBuf, Directory>,
}

impl Project {
    pub fn new(root: PathBuf) -> Self {
        let mut project = Self {
            directories: BTreeMap::from([(
                root.clone(),
                Directory {
                    expanded: true,
                    requested: true,
                    entries: None,
                },
            )]),
            root,
            rows: vec![],
            cargo: false,
        };
        project.rebuild_rows();
        project
    }

    /// Returns whether this folder needs its first listing.
    pub fn toggle(&mut self, path: &Path) -> bool {
        let directory = self.directories.entry(path.into()).or_default();
        directory.expanded = !directory.expanded;
        let load = directory.expanded && !directory.requested;
        directory.requested |= load;
        self.rebuild_rows();
        load
    }

    pub fn loaded(&mut self, path: PathBuf, entries: Result<Vec<Entry>, String>) {
        if path == self.root {
            self.cargo = entries.as_ref().is_ok_and(|entries| {
                entries
                    .iter()
                    .any(|entry| !entry.directory && entry.path.ends_with("Cargo.toml"))
            });
        }
        if let Some(directory) = self.directories.get_mut(&path) {
            directory.entries = Some(entries);
            self.rebuild_rows();
        }
    }

    /// Refresh expanded folders while retaining their disclosure state.
    pub fn refresh(&mut self) -> Vec<PathBuf> {
        let mut paths = vec![];
        for (path, directory) in &mut self.directories {
            directory.entries = None;
            directory.requested = directory.expanded;
            if directory.expanded {
                paths.push(path.clone());
            }
        }
        self.rebuild_rows();
        paths
    }

    fn rebuild_rows(&mut self) {
        let mut rows = vec![];
        self.append_directory(&self.root, 0, &mut rows);
        self.rows = rows;
    }

    fn append_directory(&self, path: &Path, depth: usize, rows: &mut Vec<Row>) {
        let directory = self.directories.get(path);
        let expanded = directory.is_some_and(|directory| directory.expanded);
        rows.push(Row {
            path: path.into(),
            depth,
            kind: RowKind::Directory { expanded },
        });
        if !expanded {
            return;
        }
        let notice = match directory.and_then(|directory| directory.entries.as_ref()) {
            None => "Loading…".into(),
            Some(Err(error)) => format!("Could not read folder: {error}. Try Refresh."),
            Some(Ok(entries)) if entries.is_empty() => "Empty folder".into(),
            Some(Ok(entries)) => {
                for entry in entries {
                    if entry.directory {
                        self.append_directory(&entry.path, depth + 1, rows);
                    } else {
                        rows.push(Row {
                            path: entry.path.clone(),
                            depth: depth + 1,
                            kind: RowKind::File,
                        });
                    }
                }
                return;
            }
        };
        rows.push(Row {
            path: path.into(),
            depth: depth + 1,
            kind: RowKind::Notice(notice),
        });
    }
}

pub fn read_directory(path: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = vec![];
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        // Never recurse into symbolic links; omit sockets, devices and named pipes.
        if kind.is_dir() || kind.is_file() || kind.is_symlink() {
            entries.push(Entry {
                path: entry.path(),
                directory: kind.is_dir(),
            });
        }
    }
    entries.sort_by_cached_key(|entry| {
        let name = entry.path.file_name().unwrap_or_default();
        (
            !entry.directory,
            name.to_string_lossy().to_lowercase(),
            name.to_owned(),
        )
    });
    Ok(entries)
}

pub fn read_file(path: &Path) -> io::Result<String> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::other("select a regular text file"));
    }
    let mut bytes = vec![];
    fs::File::open(path)?
        .take((MAX_FILE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(io::Error::other("file exceeds the 2 MiB editor limit"));
    }
    if bytes.contains(&0) {
        return Err(io::Error::other(
            "binary files cannot be opened in the text editor",
        ));
    }
    String::from_utf8(bytes).map_err(|_| io::Error::other("file is not UTF-8 text"))
}

/// Atomically save text, preserving the permissions and target of an existing file.
pub fn write_file(path: &Path, source: &str) -> io::Result<()> {
    let target = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => fs::canonicalize(path)?,
        Ok(_) => path.to_owned(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => path.to_owned(),
        Err(error) => return Err(error),
    };
    let permissions = match fs::metadata(&target) {
        Ok(metadata) if metadata.is_file() => Some(metadata.permissions()),
        Ok(_) => return Err(io::Error::other("select a regular text file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(source.as_bytes())?;
    if let Some(permissions) = permissions {
        file.as_file().set_permissions(permissions)?;
    }
    file.persist(&target).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn saves_preserve_file_permissions_and_symbolic_links() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("script.sh");
        let alias = dir.path().join("alias.sh");
        fs::write(&target, "old").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
        symlink(&target, &alias).unwrap();
        write_file(&alias, "new").unwrap();
        assert!(
            fs::symlink_metadata(&alias)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o755
        );
    }

    #[test]
    fn folders_are_sorted_first_and_loaded_only_when_expanded() {
        let dir = tempfile::tempdir().expect("project fixture");
        fs::create_dir(dir.path().join("src")).expect("src");
        fs::create_dir(dir.path().join("Empty")).expect("empty folder");
        fs::write(dir.path().join("z.rs"), "fn main() {} ").expect("source");
        fs::write(dir.path().join("Cargo.toml"), "[package]").expect("manifest");
        let entries = read_directory(dir.path()).expect("listing");
        let names: Vec<_> = entries
            .iter()
            .map(|entry| entry.path.file_name().expect("name"))
            .collect();
        assert_eq!(names, ["Empty", "src", "Cargo.toml", "z.rs"]);
        let mut project = Project::new(dir.path().into());
        project.loaded(dir.path().into(), Ok(entries));
        assert_eq!(project.rows.len(), 5);
        let empty = dir.path().join("Empty");
        assert!(project.toggle(&empty));
        project.loaded(empty.clone(), Ok(vec![]));
        assert!(matches!(&project.rows[2].kind, RowKind::Notice(text) if text == "Empty folder"));
        assert!(!project.toggle(&empty));
        assert!(!project.toggle(&empty), "cached folder needs no new read");
        let paths = project.refresh();
        assert!(paths.contains(&empty));
        assert!(paths.contains(&dir.path().to_path_buf()));
    }

    #[test]
    fn symbolic_links_do_not_create_recursive_folders() {
        let dir = tempfile::tempdir().expect("project fixture");
        std::os::unix::fs::symlink(dir.path(), dir.path().join("loop")).expect("symlink");
        let entries = read_directory(dir.path()).expect("listing");
        assert_eq!(entries.len(), 1);
        assert!(!entries[0].directory);
        assert!(read_file(&entries[0].path).is_err());
    }

    #[test]
    fn text_reads_reject_binary_invalid_utf8_and_oversized_files() {
        let dir = tempfile::tempdir().expect("project fixture");
        let path = dir.path().join("test");
        for bytes in [vec![0, 1], vec![255], vec![b'a'; MAX_FILE_BYTES + 1]] {
            fs::write(&path, bytes).expect("file");
            assert!(read_file(&path).is_err());
        }
        let text = "// โปรเจกต์\nfn main() {}";
        fs::write(&path, text).expect("UTF-8 file");
        assert_eq!(read_file(&path).expect("text"), text);
        assert!(read_file(dir.path()).is_err());
        fs::write(&path, vec![b'a'; 65_537]).expect("larger project file");
        assert_eq!(
            read_file(&path)
                .expect("editor limit is independent of compiler limit")
                .len(),
            65_537
        );
    }
}
