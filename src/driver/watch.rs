//! Exact content snapshots and debounce. No filesystem event assumptions or mtime shortcuts.
use crate::package::PackageError;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Entry {
    Bytes(Vec<u8>),
    Missing,
    Error(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    entries: BTreeMap<PathBuf, Entry>,
}

#[derive(Clone, Debug, Default)]
pub struct Inputs {
    pub roots: BTreeSet<PathBuf>,
    pub files: BTreeSet<PathBuf>,
    pub excluded: BTreeSet<PathBuf>,
    /// None watches whole roots. File watch adds only imported directories,
    /// each of which is a single module (subdirectories are separate modules).
    pub(super) source_modules: Option<BTreeSet<PathBuf>>,
}

impl Inputs {
    fn includes(&self, path: &Path) -> bool {
        !crate::package::is_source(path)
            || self.files.contains(path)
            || self
                .source_modules
                .as_ref()
                .is_none_or(|modules| path.parent().is_some_and(|parent| modules.contains(parent)))
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut result = Snapshot::default();
        for path in &self.roots {
            scan(path, 0, &mut result, &self.excluded, Some(self));
        }
        for path in &self.files {
            if !self.excluded.iter().any(|e| path.starts_with(e)) {
                read(path, &mut result);
            }
        }
        result
            .entries
            .retain(|path, _| !self.excluded.iter().any(|e| path.starts_with(e)));
        result
    }
}

impl Snapshot {
    pub fn errors(&self) -> impl Iterator<Item = PackageError> + '_ {
        self.entries.iter().filter_map(|(p, e)| {
            if let Entry::Error(message) = e {
                Some(PackageError::new(p, message))
            } else {
                None
            }
        })
    }
}

fn read(path: &Path, out: &mut Snapshot) {
    let value = match std::fs::read(path) {
        Ok(bytes) => Entry::Bytes(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Entry::Missing,
        Err(e) => Entry::Error(e.to_string()),
    };
    out.entries.insert(path.to_owned(), value);
}

fn scan(
    path: &Path,
    depth: usize,
    out: &mut Snapshot,
    excluded: &BTreeSet<PathBuf>,
    selection: Option<&Inputs>,
) {
    if excluded.iter().any(|e| path.starts_with(e)) {
        return;
    }
    if depth > 64 {
        out.entries.insert(
            path.to_owned(),
            Entry::Error("watch nesting exceeds 64".into()),
        );
        return;
    }
    let entries = match std::fs::read_dir(path) {
        Ok(e) => e,
        Err(e) => {
            out.entries.insert(
                path.to_owned(),
                if e.kind() == std::io::ErrorKind::NotFound {
                    Entry::Missing
                } else {
                    Entry::Error(e.to_string())
                },
            );
            return;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                out.entries
                    .insert(path.to_owned(), Entry::Error(e.to_string()));
                continue;
            }
        };
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.')
            || name == "node_modules"
            || (depth == 0 && matches!(name.as_ref(), "build" | "target"))
        {
            continue;
        }
        let path = entry.path();
        match entry.file_type() {
            Ok(ty) if ty.is_dir() => scan(&path, depth + 1, out, excluded, selection),
            Ok(ty)
                if ty.is_file()
                    && selection.is_none_or(|inputs| inputs.includes(&path))
                    && (crate::package::is_source(&path)
                        || matches!(
                            name.as_ref(),
                            "package.toml" | "corbo.lock" | "CMakeLists.txt"
                        )) =>
            {
                read(&path, out)
            }
            Err(e) => {
                out.entries.insert(path, Entry::Error(e.to_string()));
            }
            _ => {}
        }
    }
}

/// Captures new roots *before* they are read by package/source loading. Edits
/// during a slow check stay visible against this baseline on the next poll.
#[derive(Default)]
pub struct Tracker {
    pub inputs: Inputs,
    pub before: Snapshot,
}

fn watch_identity(path: &Path) -> Result<PathBuf, PackageError> {
    crate::package::absolute(path).or_else(|_| {
        if path.is_absolute() {
            Ok(path.to_owned())
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .map_err(|e| PackageError::io(path, e))
        }
    })
}

impl Tracker {
    pub fn root(&mut self, path: &Path) -> Result<(), PackageError> {
        let path = watch_identity(path)?;
        if self.inputs.roots.insert(path.clone()) {
            let mut observed = Snapshot::default();
            scan(&path, 0, &mut observed, &self.inputs.excluded, None);
            for (path, entry) in observed.entries {
                self.before.entries.entry(path).or_insert(entry);
            }
        }
        Ok(())
    }
    /// Keep the original pre-read bytes, including for a failing dependency.
    /// Re-reading here would lose edits made while checking.
    pub(super) fn finish_selection(&mut self) {
        if self.inputs.source_modules.is_some() {
            self.before
                .entries
                .retain(|path, _| self.inputs.includes(path));
        }
    }

    pub fn exclude(&mut self, path: &Path) {
        self.inputs.excluded.insert(path.to_owned());
        self.before.entries.retain(|p, _| !p.starts_with(path));
    }
    pub fn file(&mut self, path: &Path) -> Result<(), PackageError> {
        let path = watch_identity(path)?;
        if self.inputs.files.insert(path.clone()) {
            let mut observed = Snapshot::default();
            read(&path, &mut observed);
            for (path, entry) in observed.entries {
                self.before.entries.entry(path).or_insert(entry);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Debounce {
    committed: Snapshot,
    pending: Option<Snapshot>,
}

impl Debounce {
    pub fn new(committed: Snapshot) -> Self {
        Self {
            committed,
            pending: None,
        }
    }
    /// A transition must survive two polls; callers supply 250ms pacing.
    pub fn update(&mut self, snapshot: Snapshot) -> bool {
        if snapshot == self.committed {
            self.pending = None;
            return false;
        }
        if self.pending.as_ref() == Some(&snapshot) {
            self.committed = snapshot;
            self.pending = None;
            return true;
        }
        self.pending = Some(snapshot);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn content_snapshots_debounce_edits_and_ignore_generated_or_hidden_entries() {
        let root = std::env::temp_dir().join(format!("corbo-watch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir(&root).unwrap();
        let file = root.join("a.crb");
        std::fs::write(&file, "one").unwrap();
        let inputs = Inputs {
            roots: BTreeSet::from([root.clone()]),
            files: BTreeSet::new(),
            excluded: BTreeSet::new(),
            source_modules: None,
        };
        let initial = inputs.snapshot();
        let mut d = Debounce::new(initial.clone());
        assert!(!d.update(initial.clone()));
        std::fs::write(&file, "two").unwrap();
        let edited = inputs.snapshot();
        assert_ne!(initial, edited);
        assert!(!d.update(edited.clone()));
        assert!(d.update(edited.clone()));
        assert!(!d.update(edited.clone()));
        for dir in ["build", "target", ".hidden", "node_modules"] {
            std::fs::create_dir(root.join(dir)).unwrap();
            std::fs::write(root.join(dir).join("ignored.crb"), "bad").unwrap();
        }
        assert_eq!(edited, inputs.snapshot());
        std::fs::write(root.join("package.toml"), "new").unwrap();
        assert_ne!(edited, inputs.snapshot());
        std::fs::remove_file(&file).unwrap();
        let absent = inputs.snapshot();
        std::fs::write(&file, "two").unwrap();
        assert_ne!(absent, inputs.snapshot());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&root, root.join("loop")).unwrap();
            let before = inputs.snapshot();
            std::fs::write(root.join(".hidden/x.crb"), "changed").unwrap();
            assert_eq!(before, inputs.snapshot());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
