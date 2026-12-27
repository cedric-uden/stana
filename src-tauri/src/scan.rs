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
    /// Ids of possibly hard-linked files already counted.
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn run(root: &Path) -> Outcome {
        scan(root, "t", &AtomicBool::new(false), |_| {}).unwrap().unwrap()
    }

    #[cfg(unix)]
    fn allocated(path: &Path) -> u64 {
        std::os::unix::fs::MetadataExt::blocks(&fs::metadata(path).unwrap()) * 512
    }

    /// Whole 4 KiB clusters, the default on every NTFS volume below 16 TB.
    #[cfg(windows)]
    fn allocated(path: &Path) -> u64 {
        fs::metadata(path).unwrap().len().next_multiple_of(4096)
    }

    #[cfg(unix)]
    fn link_dir(target: &Path, link: &Path) {
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    /// A junction, because symlinks need special rights on Windows.
    #[cfg(windows)]
    fn link_dir(target: &Path, link: &Path) {
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target).output();
        assert!(made.unwrap().status.success());
    }

    #[test]
    fn matches_allocated_size_and_names() {
        let t = tempfile::tempdir().unwrap();
        let (a, b) = (t.path().join("a"), t.path().join("sub").join("ünï 📁").join("b"));
        fs::create_dir_all(b.parent().unwrap()).unwrap();
        fs::write(&a, vec![1u8; 100_000]).unwrap();
        fs::write(&b, vec![1u8; 9_000]).unwrap();
        let out = run(t.path());
        let expected = allocated(&a) + allocated(&b);
        assert_eq!((out.tree.size(), out.tree.files(), out.unreadable), (expected, 2, 0));
        let names: Vec<_> = out.tree.view(ROOT, 6, 0.0).unwrap().arcs.into_iter().map(|a| a.name).collect();
        assert_eq!(names, ["a", "sub", "ünï 📁", "b"]);
    }

    #[test]
    fn hard_links_count_once_and_links_are_not_followed() {
        let t = tempfile::tempdir().unwrap();
        let (dir, file) = (t.path().join("d"), t.path().join("d").join("a"));
        fs::create_dir(&dir).unwrap();
        fs::write(&file, vec![1u8; 50_000]).unwrap();
        fs::hard_link(&file, t.path().join("b")).unwrap();
        link_dir(&dir, &t.path().join("loop"));
        let out = run(t.path());
        // Unix counts the link itself as a file, Windows as an empty folder.
        let files = if cfg!(unix) { 3 } else { 2 };
        assert_eq!((out.tree.size(), out.tree.files()), (allocated(&file), files));
    }

    #[test]
    fn reads_folders_larger_than_one_batch() {
        let t = tempfile::tempdir().unwrap();
        for i in 0..5000 {
            fs::write(t.path().join(format!("file-with-a-longer-name-{i}")), "").unwrap();
        }
        assert_eq!(run(t.path()).tree.files(), 5000);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_folders_are_counted_and_skipped() {
        use std::os::unix::fs::PermissionsExt;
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
        let t = tempfile::tempdir().unwrap();
        assert!(scan(&t.path().join("nope"), "t", &AtomicBool::new(false), |_| {}).is_err());
    }
}
