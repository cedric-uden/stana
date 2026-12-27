//! The scanned file tree, stored as a flat arena, and the queries the UI runs on it.

use crate::protect::is_protected;
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const ROOT: u32 = 0;
/// Top-level entries that get their own hue; the rest are drawn neutral.
const BRANCHES: usize = 8;
const LISTED_CHILDREN: usize = 200;
/// The smallest entries of a folder are summed up instead of listed while they
/// stay within both limits together. Entries that take up no space always are.
const TINY_BYTES: u64 = 1_000_000;
const TINY_SHARE: u64 = 1000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    File,
    Dir,
    /// Moved to the trash since the scan.
    Removed,
}

pub(crate) struct Node {
    /// Allocated bytes, including all descendants once `finish` has run.
    pub size: u64,
    pub name_offset: u64,
    pub parent: u32,
    pub first_child: u32,
    pub child_count: u32,
    /// Files below this node (1 for a file itself).
    pub files: u32,
    pub name_len: u16,
    pub kind: Kind,
}

pub struct Entry<'a> {
    pub name: &'a str,
    pub kind: Kind,
    pub size: u64,
}

/// Children of a node are contiguous, and always stored after their parent.
pub struct Tree {
    pub(crate) root_path: PathBuf,
    pub(crate) nodes: Vec<Node>,
    /// The names of all nodes, in the same order.
    pub(crate) names: String,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Arc {
    /// `None` for the "smaller items" group.
    pub id: Option<u32>,
    pub name: String,
    pub size: u64,
    /// 0 is the innermost ring.
    pub depth: u8,
    /// Angular range as fractions of the full circle.
    pub start: f64,
    pub end: f64,
    pub branch: Option<u8>,
    pub is_dir: bool,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Child {
    pub id: u32,
    pub name: String,
    pub path: PathBuf,
    pub protected: bool,
    pub size: u64,
    pub files: u32,
    pub branch: Option<u8>,
    pub is_dir: bool,
}

#[derive(Serialize, Debug)]
pub struct Crumb {
    pub id: u32,
    pub name: String,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub id: u32,
    pub size: u64,
    pub files: u32,
    /// From the scan root down to and including this node.
    pub path: Vec<Crumb>,
    pub arcs: Vec<Arc>,
    /// Largest first.
    pub children: Vec<Child>,
    pub unlisted_count: u32,
    pub unlisted_size: u64,
}

impl Tree {
    pub fn new(root_path: &Path, root_name: &str) -> Self {
        let mut tree = Tree {
            root_path: root_path.to_owned(),
            nodes: Vec::new(),
            names: String::new(),
        };
        tree.push(ROOT, &Entry { name: root_name, kind: Kind::Dir, size: 0 });
        tree
    }

    fn push(&mut self, parent: u32, entry: &Entry) {
        // Filesystems cap names far below 64 KiB.
        let name_len = u16::try_from(entry.name.len()).expect("file name too long");
        self.nodes.push(Node {
            size: entry.size,
            name_offset: self.names.len() as u64,
            parent,
            first_child: 0,
            child_count: 0,
            files: (entry.kind == Kind::File) as u32,
            name_len,
            kind: entry.kind,
        });
        self.names.push_str(entry.name);
    }

    /// Adds all children of `parent` at once and returns the id of the first.
    pub fn add_children(&mut self, parent: u32, entries: &[Entry]) -> u32 {
        let first = u32::try_from(self.nodes.len()).expect("too many files");
        for entry in entries {
            self.push(parent, entry);
        }
        let node = &mut self.nodes[parent as usize];
        node.first_child = first;
        node.child_count = entries.len() as u32;
        first
    }

    /// Rolls sizes and file counts up to the root. Call once, after the last insert.
    pub fn finish(&mut self) {
        for i in (1..self.nodes.len()).rev() {
            let (size, files, parent) = {
                let n = &self.nodes[i];
                if n.kind == Kind::Removed {
                    continue;
                }
                (n.size, n.files, n.parent as usize)
            };
            self.nodes[parent].size += size;
            self.nodes[parent].files += files;
        }
    }

    pub fn size(&self) -> u64 {
        self.nodes[0].size
    }

    pub fn files(&self) -> u32 {
        self.nodes[0].files
    }

    pub fn kind(&self, id: u32) -> Kind {
        self.nodes[id as usize].kind
    }

    pub fn size_of(&self, id: u32) -> u64 {
        self.nodes[id as usize].size
    }

    pub fn name(&self, id: u32) -> &str {
        let n = &self.nodes[id as usize];
        let start = n.name_offset as usize;
        &self.names[start..start + n.name_len as usize]
    }

    /// Ids from the root down to `id`.
    pub fn ancestry(&self, mut id: u32) -> Vec<u32> {
        let mut ids = vec![id];
        while id != ROOT {
            id = self.nodes[id as usize].parent;
            ids.push(id);
        }
        ids.reverse();
        ids
    }

    /// `None` for unknown ids and for anything that was removed.
    pub fn path(&self, id: u32) -> Option<PathBuf> {
        self.nodes.get(id as usize)?;
        let ids = self.ancestry(id);
        if ids.iter().any(|&i| self.nodes[i as usize].kind == Kind::Removed) {
            return None;
        }
        let mut path = self.root_path.clone();
        path.extend(ids[1..].iter().map(|&i| self.name(i)));
        Some(path)
    }

    /// Takes `id` out of the tree and its size off all parents.
    pub fn remove(&mut self, id: u32) {
        if id == ROOT || self.path(id).is_none() {
            return;
        }
        let ids = self.ancestry(id);
        let (size, files) = (self.nodes[id as usize].size, self.nodes[id as usize].files);
        for i in ids {
            let node = &mut self.nodes[i as usize];
            node.size -= size;
            node.files -= files;
        }
        self.nodes[id as usize].kind = Kind::Removed;
    }

    pub fn parent(&self, id: u32) -> Option<u32> {
        (id != ROOT).then(|| self.nodes[id as usize].parent)
    }

    /// Follows `names` down from `folder`. Like both systems, it ignores case.
    pub fn descend<'a>(&self, folder: u32, names: impl IntoIterator<Item = &'a str>) -> Option<u32> {
        names.into_iter().try_fold(folder, |id, name| {
            let n = &self.nodes[id as usize];
            (n.first_child..n.first_child + n.child_count)
                .find(|&i| self.kind(i) != Kind::Removed && self.name(i).eq_ignore_ascii_case(name))
        })
    }

    pub fn find(&self, path: &Path) -> Option<u32> {
        let names: Option<Vec<&str>> = path.strip_prefix(&self.root_path).ok()?.iter().map(|n| n.to_str()).collect();
        self.descend(ROOT, names?)
    }

    /// Everything inside `folder` that still exists, at any depth.
    pub fn below(&self, folder: u32) -> impl Iterator<Item = u32> {
        let mut inside = vec![false; self.nodes.len()];
        inside[folder as usize] = true;
        // Parents are stored before their children, so one pass is enough.
        (folder + 1..self.nodes.len() as u32).filter(move |&id| {
            let node = &self.nodes[id as usize];
            inside[id as usize] = inside[node.parent as usize] && node.kind != Kind::Removed;
            inside[id as usize]
        })
    }

    pub fn sorted_children(&self, id: u32) -> Vec<u32> {
        let n = &self.nodes[id as usize];
        let mut ids: Vec<u32> = (n.first_child..n.first_child + n.child_count)
            .filter(|&i| self.nodes[i as usize].kind != Kind::Removed)
            .collect();
        ids.sort_by_key(|&i| std::cmp::Reverse(self.nodes[i as usize].size));
        ids
    }

    /// How many of `ids`, sorted largest first, are worth a line of their own.
    fn listed(&self, ids: &[u32], total: u64) -> usize {
        let limit = TINY_BYTES.min(total / TINY_SHARE);
        let mut rest = 0;
        let tiny = ids.iter().rev().take_while(|&&i| {
            rest += self.nodes[i as usize].size;
            rest <= limit
        });
        (ids.len() - tiny.count()).min(LISTED_CHILDREN)
    }

    /// A line of a list. `rank` is the place of its slice in the chart, if it has one.
    pub fn child(&self, id: u32, rank: Option<usize>) -> Option<Child> {
        let path = self.path(id)?;
        let n = &self.nodes[id as usize];
        Some(Child {
            id,
            protected: is_protected(&path),
            path,
            name: self.name(id).to_owned(),
            size: n.size,
            files: n.files,
            branch: rank.and_then(branch),
            is_dir: n.kind == Kind::Dir,
        })
    }

    /// What the UI needs to draw `id` as the center. Entries below `min_share`
    /// of the whole circle are merged into one "smaller items" arc.
    pub fn view(&self, id: u32, rings: u8, min_share: f64) -> Option<View> {
        self.path(id)?;
        let node = &self.nodes[id as usize];
        let children = self.sorted_children(id);
        let mut arcs = Vec::new();
        if node.size > 0 {
            let layout = Layout { tree: self, rings, min_share, total: node.size as f64 };
            layout.ring(&children, 0, 0.0, None, &mut arcs);
        }
        let listed = self.listed(&children, node.size);
        Some(View {
            id,
            size: node.size,
            files: node.files,
            path: self
                .ancestry(id)
                .into_iter()
                .map(|id| Crumb { id, name: self.name(id).to_owned() })
                .collect(),
            arcs,
            unlisted_count: (children.len() - listed) as u32,
            unlisted_size: children[listed..].iter().map(|&i| self.nodes[i as usize].size).sum(),
            children: children[..listed]
                .iter()
                .enumerate()
                .filter_map(|(rank, &id)| self.child(id, Some(rank)))
                .collect(),
        })
    }
}

fn branch(rank: usize) -> Option<u8> {
    (rank < BRANCHES).then_some(rank as u8)
}

struct Layout<'a> {
    tree: &'a Tree,
    rings: u8,
    min_share: f64,
    total: f64,
}

impl Layout<'_> {
    /// `ids` must be sorted largest first.
    fn ring(&self, ids: &[u32], depth: u8, mut start: f64, parent_branch: Option<u8>, out: &mut Vec<Arc>) {
        for (rank, &id) in ids.iter().enumerate() {
            let node = &self.tree.nodes[id as usize];
            let share = node.size as f64 / self.total;
            if share < self.min_share {
                let rest = &ids[rank..];
                let size: u64 = rest.iter().map(|&i| self.tree.nodes[i as usize].size).sum();
                let share = size as f64 / self.total;
                if share >= self.min_share {
                    out.push(Arc {
                        id: None,
                        name: format!("{} smaller items", rest.len()),
                        size,
                        depth,
                        start,
                        end: start + share,
                        branch: parent_branch,
                        is_dir: false,
                    });
                }
                return;
            }
            let branch = if depth == 0 { branch(rank) } else { parent_branch };
            out.push(Arc {
                id: Some(id),
                name: self.tree.name(id).to_owned(),
                size: node.size,
                depth,
                start,
                end: start + share,
                branch,
                is_dir: node.kind == Kind::Dir,
            });
            if depth + 1 < self.rings {
                self.ring(&self.tree.sorted_children(id), depth + 1, start, branch, out);
            }
            start += share;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, size: u64) -> Entry<'_> {
        Entry { name, kind: Kind::File, size }
    }
    fn dir(name: &str) -> Entry<'_> {
        Entry { name, kind: Kind::Dir, size: 0 }
    }

    /// root: big/{a: 600, b: 200}, mid: 199, tiny: 1
    fn sample() -> Tree {
        let mut t = Tree::new(Path::new("/data"), "Disk");
        let first = t.add_children(ROOT, &[file("tiny", 1), dir("big"), file("mid", 199)]);
        t.add_children(first + 1, &[file("b", 200), file("a", 600)]);
        t.finish();
        t
    }

    #[test]
    fn rolls_up_sizes_and_sorts() {
        let v = sample().view(ROOT, 6, 0.0).unwrap();
        assert_eq!((v.size, v.files), (1000, 4));
        let listed: Vec<_> = v.children.iter().map(|c| (c.name.as_str(), c.size)).collect();
        assert_eq!(listed, [("big", 800), ("mid", 199)]);
        assert_eq!((v.unlisted_count, v.unlisted_size), (1, 1));
    }

    #[test]
    fn sums_up_only_empty_and_tiny_entries() {
        let listed = |sizes: &[u64]| {
            let mut t = Tree::new(Path::new("/"), "t");
            t.add_children(ROOT, &sizes.iter().map(|&s| file("f", s)).collect::<Vec<_>>());
            t.finish();
            let v = t.view(ROOT, 6, 0.0).unwrap();
            (v.children.len(), v.unlisted_count, v.unlisted_size)
        };
        assert_eq!(listed(&[4096, 0, 4096, 0]), (2, 2, 0));
        assert_eq!(listed(&[0, 0]), (0, 2, 0));
        // Together they must stay tiny, not just each one.
        assert_eq!(listed(&[1_000_000, 400, 400, 400]), (2, 2, 800));
        // On a full disk, 0.1% would hide far too much.
        assert_eq!(listed(&[400_000_000_000, 100_000_000, 900_000]), (2, 1, 900_000));
    }

    #[test]
    fn child_arcs_stay_inside_parent_and_inherit_branch() {
        let v = sample().view(ROOT, 6, 0.0).unwrap();
        let find = |n: &str| v.arcs.iter().find(|a| a.name == n).unwrap();
        let (big, a, b) = (find("big"), find("a"), find("b"));
        assert_eq!((big.depth, a.depth), (0, 1));
        assert_eq!(a.start, big.start);
        assert_eq!(a.end, b.start);
        assert!((b.end - big.end).abs() < 1e-9);
        assert_eq!(a.branch, big.branch);
    }

    #[test]
    fn groups_small_items_and_limits_rings() {
        let v = sample().view(ROOT, 1, 0.2).unwrap();
        let names: Vec<_> = v.arcs.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["big", "2 smaller items"]);
    }

    #[test]
    fn resolves_paths_and_rejects_unknown_ids() {
        let t = sample();
        let v = t.view(ROOT, 6, 0.0).unwrap();
        let a = v.arcs.iter().find(|a| a.name == "a").unwrap().id.unwrap();
        assert_eq!(t.path(a).unwrap(), Path::new("/data/big/a"));
        assert_eq!(t.path(ROOT).unwrap(), Path::new("/data"));
        assert!(t.path(999).is_none() && t.view(999, 6, 0.0).is_none());
    }

    #[test]
    fn removing_updates_parents_and_hides_descendants() {
        let mut t = sample();
        let find = |t: &Tree, n: &str| t.view(ROOT, 6, 0.0).unwrap().arcs.iter().find(|a| a.name == n).and_then(|a| a.id);
        let (big, a, b) = (find(&t, "big").unwrap(), find(&t, "a").unwrap(), find(&t, "b").unwrap());
        t.remove(a);
        t.remove(a);
        assert_eq!((t.size(), t.files()), (400, 3));
        assert_eq!(t.view(big, 6, 0.0).unwrap().size, 200);
        t.remove(big);
        assert_eq!((t.size(), t.files()), (200, 2));
        assert!(t.path(b).is_none() && t.view(b, 6, 0.0).is_none() && find(&t, "big").is_none());
        t.remove(b);
        t.remove(ROOT);
        assert_eq!(t.size(), 200);
    }

    #[test]
    fn empty_tree_has_no_arcs() {
        let mut t = Tree::new(Path::new("/"), "Empty");
        t.finish();
        assert!(t.view(ROOT, 6, 0.0).unwrap().arcs.is_empty());
    }
}
