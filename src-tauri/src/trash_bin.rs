//! Moves scanned items to the system trash and keeps the tree in step.

use crate::{platform, protect::is_protected, tree::Tree};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
pub struct Request {
    pub id: u32,
    /// The path the user saw and confirmed.
    pub path: PathBuf,
}

#[derive(Serialize, Debug)]
pub struct Failure {
    pub id: u32,
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Serialize, Default, Debug)]
pub struct TrashReport {
    pub trashed: Vec<u32>,
    pub failed: Vec<Failure>,
}

pub fn move_to_trash(tree: &mut Tree, items: &[Request]) -> TrashReport {
    move_with(tree, items, |path| platform::trash(path).map_err(|e| e.to_string()))
}

fn move_with(tree: &mut Tree, items: &[Request], trash: impl Fn(&Path) -> Result<(), String>) -> TrashReport {
    let mut report = TrashReport::default();
    for item in items {
        match check(tree, item).and_then(|()| trash(&item.path)) {
            Ok(()) => {
                tree.remove(item.id);
                report.trashed.push(item.id);
            }
            Err(reason) => report.failed.push(Failure { id: item.id, path: item.path.clone(), reason }),
        }
    }
    report
}

fn check(tree: &Tree, item: &Request) -> Result<(), String> {
    if tree.path(item.id).as_ref() != Some(&item.path) {
        return Err("The scan has changed since you picked this".into());
    }
    if is_protected(&item.path) {
        return Err("Protected, because the system, your account or an app needs it".into());
    }
    // Looks at a link itself, not its target.
    std::fs::symlink_metadata(&item.path).map(drop).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "No longer there. Scan again to update the chart".into(),
        _ => e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Entry, Kind, ROOT};
    use std::cell::RefCell;
    use std::fs;

    #[test]
    fn only_confirmed_unprotected_existing_items_are_trashed() {
        // Inside the project, because the system temp folder is protected.
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        for name in ["good", "locked", "renamed"] {
            fs::write(dir.path().join(name), "x").unwrap();
        }
        let mut tree = Tree::new(dir.path(), "t");
        let entry = |name| Entry { name, kind: Kind::File, size: 10 };
        let first = tree.add_children(ROOT, &["good", "gone", "locked", "renamed"].map(entry));
        tree.finish();

        let request = |i: u32, name: &str| Request { id: first + i, path: dir.path().join(name) };
        let calls = RefCell::new(Vec::new());
        let items = [
            request(0, "good"),
            request(0, "good"),
            request(1, "gone"),
            request(2, "locked"),
            request(3, "good"),
            Request { id: ROOT, path: "/".into() },
        ];
        let report = move_with(&mut tree, &items, |path| {
            calls.borrow_mut().push(path.to_owned());
            if path.ends_with("locked") { Err("denied".into()) } else { Ok(()) }
        });

        assert_eq!(report.trashed, [first]);
        assert_eq!(report.failed.len(), 5);
        assert_eq!(calls.into_inner(), [dir.path().join("good"), dir.path().join("locked")]);
        assert_eq!(tree.size(), 30);
    }

    #[test]
    fn scan_roots_and_system_paths_are_refused() {
        let mut tree = Tree::new(Path::new("/"), "root");
        let system = tree.add_children(ROOT, &[Entry { name: "System", kind: Kind::Dir, size: 0 }]);
        tree.finish();
        let items = [Request { id: ROOT, path: "/".into() }, Request { id: system, path: "/System".into() }];
        let report = move_with(&mut tree, &items, |_| panic!("must not be called"));
        assert_eq!((report.trashed.len(), report.failed.len()), (0, 2));
    }
}
