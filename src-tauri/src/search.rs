//! Finds entries by name, and the largest files, anywhere below a folder.

use crate::tree::{Child, Kind, Tree};
use icu_normalizer::ComposingNormalizerBorrowed;
use serde::Serialize;
use std::cmp::Reverse;

const LIMIT: usize = 200;

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Match {
    #[serde(flatten)]
    pub child: Child,
    /// Ids of all folders above it, from the scan root down.
    pub parents: Vec<u32>,
    /// The folders between the searched one and this entry.
    pub location: String,
}

#[derive(Serialize, Debug)]
pub struct Matches {
    /// Largest first.
    pub items: Vec<Match>,
    pub total: usize,
}

/// Searches everything below `folder`. An empty `query` matches every name.
pub fn search(tree: &Tree, folder: u32, query: &str, files_only: bool) -> Option<Matches> {
    tree.path(folder)?;
    let terms = Terms::new(query);
    let mut found: Vec<u32> = tree
        .below(folder)
        .filter(|&id| !(files_only && tree.kind(id) == Kind::Dir) && terms.match_name(tree.name(id)))
        .collect();
    let total = found.len();
    let key = |&id: &u32| (Reverse(tree.size_of(id)), id);
    if total > LIMIT {
        found.select_nth_unstable_by_key(LIMIT, key);
        found.truncate(LIMIT);
    }
    found.sort_unstable_by_key(key);

    let ranked = tree.sorted_children(folder);
    let items = found.into_iter().filter_map(|id| locate(tree, id, folder, folder, &ranked)).collect();
    Some(Matches { items, total })
}

/// Describes `id` as seen from `folder`. It gets the color of the slice it belongs
/// to while the chart shows `chart`, whose sorted children are `ranked`.
pub fn locate(tree: &Tree, id: u32, folder: u32, chart: u32, ranked: &[u32]) -> Option<Match> {
    let mut parents = tree.ancestry(id);
    let slice = parents.iter().position(|&i| i == chart).and_then(|at| parents.get(at + 1));
    let rank = slice.and_then(|slice| ranked.iter().position(|i| i == slice));
    parents.pop();
    let start = parents.iter().position(|&i| i == folder)? + 1;
    let between: Vec<_> = parents[start..].iter().map(|&i| tree.name(i)).collect();
    Some(Match {
        child: tree.child(id, rank)?,
        location: between.join(std::path::MAIN_SEPARATOR_STR),
        parents,
    })
}

/// The words of a query, all of which must be part of a name, in any order.
struct Terms(Vec<String>);

impl Terms {
    fn new(query: &str) -> Self {
        Terms(fold(query).split_whitespace().map(str::to_owned).collect())
    }

    fn match_name(&self, name: &str) -> bool {
        // Nearly all names are ASCII, and those need no copy.
        if name.is_ascii() {
            return self.0.iter().all(|term| {
                name.as_bytes().windows(term.len()).any(|part| part.eq_ignore_ascii_case(term.as_bytes()))
            });
        }
        let name = fold(name);
        self.0.iter().all(|term| name.contains(term))
    }
}

/// Ignores case, and whether an accent is stored as a character of its own, as macOS often does.
fn fold(text: &str) -> String {
    ComposingNormalizerBorrowed::new_nfc().normalize(text).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Entry, ROOT};
    use std::path::Path;

    fn entry(name: &str, kind: Kind, size: u64) -> Entry<'_> {
        Entry { name, kind, size }
    }

    /// root: Movies/{Holiday Clip.MOV: 500, old/{clip.txt: 5}}, U\u{308}bung.pdf: 90, clips/{}
    fn sample() -> Tree {
        let mut t = Tree::new(Path::new("/data"), "Disk");
        let top = [
            entry("Movies", Kind::Dir, 0),
            entry("U\u{308}bung.pdf", Kind::File, 90),
            entry("clips", Kind::Dir, 0),
        ];
        let movies = t.add_children(ROOT, &top);
        let inner = t.add_children(movies, &[entry("Holiday Clip.MOV", Kind::File, 500), entry("old", Kind::Dir, 0)]);
        t.add_children(inner + 1, &[entry("clip.txt", Kind::File, 5)]);
        t.finish();
        t
    }

    fn names(t: &Tree, folder: u32, query: &str, files_only: bool) -> Vec<String> {
        search(t, folder, query, files_only).unwrap().items.into_iter().map(|m| m.child.name).collect()
    }

    #[test]
    fn finds_names_at_any_depth_largest_first() {
        let t = sample();
        assert_eq!(names(&t, ROOT, "CLIP", false), ["Holiday Clip.MOV", "clip.txt", "clips"]);
        assert_eq!(names(&t, ROOT, "mov holi", false), ["Holiday Clip.MOV"]);
        assert_eq!(names(&t, ROOT, "nothing", false), [""; 0]);
        assert_eq!(names(&t, ROOT, "disk", false), [""; 0], "the folder itself is not a match");
    }

    #[test]
    fn ignores_how_accents_are_stored() {
        let t = sample();
        assert_eq!(names(&t, ROOT, "übung", false), ["U\u{308}bung.pdf"]);
        assert_eq!(names(&t, ROOT, "u\u{308}BUNG", false), ["U\u{308}bung.pdf"]);
    }

    #[test]
    fn lists_the_largest_files_below_a_folder() {
        let t = sample();
        assert_eq!(names(&t, ROOT, "", true), ["Holiday Clip.MOV", "U\u{308}bung.pdf", "clip.txt"]);
        let movies = search(&t, ROOT, "movies", false).unwrap().items[0].child.id;
        assert_eq!(names(&t, movies, "", true), ["Holiday Clip.MOV", "clip.txt"]);
    }

    #[test]
    fn tells_where_a_match_is() {
        let t = sample();
        let found = search(&t, ROOT, "clip.txt", true).unwrap();
        let m = &found.items[0];
        assert_eq!(m.location, ["Movies", "old"].join(std::path::MAIN_SEPARATOR_STR));
        assert_eq!(m.child.path, Path::new("/data/Movies/old/clip.txt"));
        assert_eq!((m.parents.len(), m.parents[0]), (3, ROOT));
        // Movies is the largest slice, so it has the first color.
        assert_eq!(m.child.branch, Some(0));
        assert_eq!(search(&t, m.parents[2], "", true).unwrap().items[0].location, "");
    }

    #[test]
    fn leaves_out_removed_folders_with_all_they_contain() {
        let mut t = sample();
        let movies = search(&t, ROOT, "movies", false).unwrap().items[0].child.id;
        t.remove(movies);
        assert_eq!(names(&t, ROOT, "", true), ["U\u{308}bung.pdf"]);
        assert!(search(&t, movies, "", true).is_none());
    }

    #[test]
    fn keeps_only_the_largest_but_counts_all() {
        let mut t = Tree::new(Path::new("/"), "t");
        let sizes: Vec<_> = (0..500).map(|i| entry("f", Kind::File, (i * 7919) % 500)).collect();
        t.add_children(ROOT, &sizes);
        t.finish();
        let found = search(&t, ROOT, "f", false).unwrap();
        let sizes: Vec<_> = found.items.iter().map(|m| m.child.size).collect();
        assert_eq!(found.total, 500);
        assert_eq!(sizes, (300..500).rev().collect::<Vec<u64>>());
    }
}
