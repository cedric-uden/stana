//! Platform-independent parallel directory walk. Strictly read-only.

use crate::platform::{self, RawEntry};
use crate::tree::{Entry, Kind, ROOT, Tree};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

#[derive(Serialize, Clone, Copy, Debug)]
pub struct Progress {
    pub files: u64,
    pub bytes: u64,
}

pub struct Outcome {
    pub tree: Tree,
    /// Folders that could not be read, usually for lack of permission.
    pub unreadable: u64,
}

struct Shared {
    tree: Tree,
    /// File ids of hard-linked files already counted.
    linked: HashSet<(u64, u64)>,
}

struct Scan<'a> {
    scope: platform::Scope,
    cancel: &'a AtomicBool,
    shared: Mutex<Shared>,
    files: AtomicU64,
    bytes: AtomicU64,
    unreadable: AtomicU64,
}

/// Returns `Ok(None)` when cancelled.
pub fn scan(
    root: &Path,
    name: &str,
    cancel: &AtomicBool,
    on_progress: impl Fn(Progress) + Send + Sync,
) -> Result<Option<Outcome>, String> {
    let state = Scan {
        scope: platform::Scope::new(root).map_err(|e| format!("Cannot read {}: {e}", root.display()))?,
        cancel,
        shared: Mutex::new(Shared { tree: Tree::new(root, name), linked: HashSet::new() }),
        files: AtomicU64::new(0),
        bytes: AtomicU64::new(0),
        unreadable: AtomicU64::new(0),
    };
    let pool = rayon::ThreadPoolBuilder::new()
        .start_handler(|_| platform::prepare_thread())
        .build()
        .map_err(|e| e.to_string())?;

    let done = AtomicBool::new(false);
    std::thread::scope(|threads| {
        let ticker = threads.spawn(|| {
            while !done.load(Relaxed) {
                on_progress(Progress { files: state.files.load(Relaxed), bytes: state.bytes.load(Relaxed) });
                std::thread::park_timeout(Duration::from_millis(100));
            }
        });
        // Stop the ticker even if a worker panics, or the scope would never end.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.scope(|s| state.visit(s, ROOT, root.to_owned()));
        }));
        done.store(true, Relaxed);
        ticker.thread().unpark();
        result
    })
    .map_err(|_| "The scan failed unexpectedly".to_string())?;

    if cancel.load(Relaxed) {
        return Ok(None);
    }
    let unreadable = state.unreadable.into_inner();
    let mut tree = state.shared.into_inner().map_err(|e| e.to_string())?.tree;
    tree.finish();
    Ok(Some(Outcome { tree, unreadable }))
}

impl Scan<'_> {
    fn visit<'s>(&'s self, pool: &rayon::Scope<'s>, id: u32, path: PathBuf) {
        if self.cancel.load(Relaxed) {
            return;
        }
        let mut raw: Vec<RawEntry> = Vec::new();
        let complete = self.scope.read_dir(&path, &mut raw);
        if complete.is_err() {
            self.unreadable.fetch_add(1, Relaxed);
        }
        if raw.is_empty() {
            return;
        }

        let mut bytes = 0;
        let first = {
            let mut shared = self.shared.lock().unwrap();
            let Shared { tree, linked } = &mut *shared;
            let entries: Vec<Entry> = raw
                .iter()
                .map(|e| {
                    let counted = e.link_id.is_none_or(|id| linked.insert(id));
                    let size = if counted { e.size } else { 0 };
                    bytes += size;
                    Entry { name: &e.name, kind: if e.is_dir { Kind::Dir } else { Kind::File }, size }
                })
                .collect();
            tree.add_children(id, &entries)
        };
        self.bytes.fetch_add(bytes, Relaxed);
        self.files.fetch_add(raw.iter().filter(|e| !e.is_dir).count() as u64, Relaxed);

        for (i, entry) in raw.into_iter().enumerate() {
            if entry.descend {
                let child = path.join(&entry.name);
                pool.spawn(move |s| self.visit(s, first + i as u32, child));
            }
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    fn run(root: &Path) -> Outcome {
        scan(root, "t", &AtomicBool::new(false), |_| {}).unwrap().unwrap()
    }

    #[test]
    fn matches_allocated_size_and_names() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir_all(t.path().join("sub/ünï 📁")).unwrap();
        fs::write(t.path().join("a"), vec![1u8; 100_000]).unwrap();
        fs::write(t.path().join("sub/ünï 📁/b"), vec![1u8; 5]).unwrap();
        let expected: u64 = ["a", "sub/ünï 📁/b"]
            .iter()
            .map(|p| fs::metadata(t.path().join(p)).unwrap().blocks() * 512)
            .sum();
        let out = run(t.path());
        assert_eq!((out.tree.size(), out.tree.files(), out.unreadable), (expected, 2, 0));
        let names: Vec<_> = out.tree.view(ROOT, 6, 0.0).unwrap().arcs.into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["a", "sub", "ünï 📁", "b"]);
    }

    #[test]
    fn hard_links_count_once_and_symlinks_are_not_followed() {
        let t = tempfile::tempdir().unwrap();
        fs::create_dir(t.path().join("d")).unwrap();
        fs::write(t.path().join("d/a"), vec![1u8; 50_000]).unwrap();
        fs::hard_link(t.path().join("d/a"), t.path().join("b")).unwrap();
        symlink(t.path().join("d"), t.path().join("loop")).unwrap();
        let out = run(t.path());
        let expected = fs::metadata(t.path().join("b")).unwrap().blocks() * 512;
        assert_eq!((out.tree.size(), out.tree.files()), (expected, 3));
    }

    #[test]
    fn reads_folders_larger_than_one_batch() {
        let t = tempfile::tempdir().unwrap();
        for i in 0..5000 {
            fs::write(t.path().join(format!("file-with-a-longer-name-{i}")), "").unwrap();
        }
        assert_eq!(run(t.path()).tree.files(), 5000);
    }

    #[test]
    fn unreadable_folders_are_counted_and_skipped() {
        let t = tempfile::tempdir().unwrap();
        let locked = t.path().join("locked");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let out = run(t.path());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(out.unreadable, 1);
    }

    #[test]
    fn cancelling_returns_nothing() {
        let t = tempfile::tempdir().unwrap();
        assert!(scan(t.path(), "t", &AtomicBool::new(true), |_| {}).unwrap().is_none());
    }

    #[test]
    fn missing_root_is_an_error() {
        assert!(scan(Path::new("/nope/nope"), "t", &AtomicBool::new(false), |_| {}).is_err());
    }
}
