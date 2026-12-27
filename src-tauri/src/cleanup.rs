//! Suggests known spots whose contents are created or downloaded again when needed.
//!
//! The rules prefer missing something over suggesting something that is hard to
//! get back. Nothing here removes anything: items go through the same review.

use crate::search::{Match, locate};
use crate::tree::{Kind, ROOT, Tree};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::HashSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Smaller finds are not worth a decision.
const MIN_SIZE: u64 = 1_000_000;
const LIMIT: usize = 50;

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Topic {
    /// Installed packages and build results inside projects.
    Projects,
    /// What package managers keep of their downloads.
    Packages,
    Xcode,
    Caches,
    Installers,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    #[serde(flatten)]
    pub found: Match,
    /// When something in the project last changed, in milliseconds since 1970.
    pub last_used: Option<u64>,
}

#[derive(Serialize, Debug)]
pub struct Group {
    pub topic: Topic,
    /// Of all items, including those beyond the limit.
    pub size: u64,
    pub total: usize,
    /// Largest first.
    pub items: Vec<Suggestion>,
}

/// Folders relative to the home folder. A final `*` stands for each entry inside.
#[cfg(not(windows))]
const SPOTS: &[(Topic, &str)] = &[
    (Topic::Packages, ".npm/_cacache"),
    (Topic::Packages, ".yarn/berry/cache"),
    (Topic::Packages, ".bun/install/cache"),
    (Topic::Packages, ".cargo/registry"),
    (Topic::Packages, ".gradle/caches"),
    (Topic::Packages, ".nuget/packages"),
    (Topic::Packages, "go/pkg/mod"),
    (Topic::Xcode, "Library/Developer/Xcode/DerivedData/*"),
    (Topic::Xcode, "Library/Developer/Xcode/iOS DeviceSupport/*"),
    (Topic::Xcode, "Library/Developer/CoreSimulator/Caches"),
    (Topic::Caches, "Library/Caches/*"),
    (Topic::Caches, ".cache/*"),
    (Topic::Installers, "Downloads/*"),
];
#[cfg(windows)]
const SPOTS: &[(Topic, &str)] = &[
    (Topic::Packages, "AppData/Local/npm-cache"),
    (Topic::Packages, "AppData/Local/pip/cache"),
    (Topic::Packages, ".cargo/registry"),
    (Topic::Packages, ".gradle/caches"),
    (Topic::Packages, ".nuget/packages"),
    (Topic::Caches, "AppData/Local/Temp/*"),
    (Topic::Caches, "AppData/Local/CrashDumps/*"),
    (Topic::Caches, "AppData/Local/Google/Chrome/User Data/Default/Cache"),
    (Topic::Caches, "AppData/Local/Microsoft/Edge/User Data/Default/Cache"),
    (Topic::Installers, "Downloads/*"),
];

/// Caches of macOS itself that lack its usual prefix.
const APPLE_CACHES: [&str; 7] =
    ["CloudKit", "FamilyCircle", "GameKit", "GeoServices", "PassKit", "askpermissiond", "familycircled"];

const LOCK_FILES: [&str; 6] =
    ["package-lock.json", "npm-shrinkwrap.json", "pnpm-lock.yaml", "yarn.lock", "bun.lock", "bun.lockb"];

/// Finds suggestions in the whole scan. `chart` is the folder the chart shows.
pub fn suggest(tree: &Tree, home: Option<&Path>, chart: u32) -> Option<Vec<Group>> {
    tree.path(chart)?;
    let home = home.and_then(|path| tree.find(path));
    let base = home.unwrap_or(ROOT);

    let mut found: Vec<(Topic, u32)> = projects(tree, base).into_iter().map(|id| (Topic::Projects, id)).collect();
    for &(topic, spot) in SPOTS {
        let Some(home) = home else { break };
        let each = spot.strip_suffix("/*");
        let Some(id) = tree.descend(home, each.unwrap_or(spot).split('/')) else { continue };
        match each {
            None => found.push((topic, id)),
            Some(_) => found.extend(tree.sorted_children(id).into_iter().filter(|&i| wanted(tree, topic, i)).map(|i| (topic, i))),
        }
    }

    let topics = [Topic::Projects, Topic::Packages, Topic::Xcode, Topic::Caches, Topic::Installers];
    let groups = topics.into_iter().filter_map(|topic| {
        let mut ids: Vec<u32> = found
            .iter()
            .filter(|&&(t, id)| t == topic && tree.size_of(id) >= MIN_SIZE)
            .map(|&(_, id)| id)
            .filter(|&id| tree.child(id, None).is_some_and(|c| !c.protected))
            .collect();
        ids.sort_by_key(|&id| Reverse(tree.size_of(id)));
        let ranked = tree.sorted_children(chart);
        let items: Vec<_> = ids
            .iter()
            .take(LIMIT)
            .filter_map(|&id| {
                let found = locate(tree, id, base, chart, &ranked)?;
                let project = found.child.path.parent().filter(|_| topic == Topic::Projects);
                Some(Suggestion { last_used: project.and_then(last_change), found })
            })
            .collect();
        (!items.is_empty()).then(|| Group {
            topic,
            size: ids.iter().map(|&id| tree.size_of(id)).sum(),
            total: ids.len(),
            items,
        })
    });
    Some(groups.collect())
}

/// Whether an entry of a folder that is looked through one by one may be suggested.
fn wanted(tree: &Tree, topic: Topic, id: u32) -> bool {
    let name = tree.name(id);
    match topic {
        Topic::Caches => !name.starts_with("com.apple.") && !APPLE_CACHES.contains(&name),
        Topic::Installers => tree.kind(id) == Kind::File && is_installer(name),
        _ => true,
    }
}

fn is_installer(name: &str) -> bool {
    let name = name.to_lowercase();
    let Some((stem, extension)) = name.rsplit_once('.') else { return false };
    match extension {
        "dmg" | "pkg" | "xip" => cfg!(not(windows)),
        "msi" => cfg!(windows),
        // Other programs may well be meant to be run from here.
        "exe" => cfg!(windows) && (stem.contains("setup") || stem.contains("install")),
        _ => false,
    }
}

/// Folders below `base` that a project's own tools can create again.
fn projects(tree: &Tree, base: u32) -> Vec<u32> {
    let mut found = HashSet::new();
    let mut ids = Vec::new();
    for id in tree.below(base) {
        if tree.kind(id) != Kind::Dir || !matches!(tree.name(id), "node_modules" | "target" | ".next" | "Pods") {
            continue;
        }
        let above = tree.ancestry(id);
        let above = &above[above.iter().position(|&i| i == base).map_or(0, |i| i + 1)..above.len() - 1];
        // Tools and apps keep packages in such places that nothing would install again.
        let foreign = above.iter().any(|&i| {
            let name = tree.name(i);
            found.contains(&i)
                || name.starts_with('.')
                || matches!(name, "node_modules" | "Library" | "AppData" | "Applications")
                || name.ends_with(".app")
        });
        if !foreign && can_be_rebuilt(tree, id) {
            found.insert(id);
            ids.push(id);
        }
    }
    ids
}

fn can_be_rebuilt(tree: &Tree, id: u32) -> bool {
    let Some(project) = tree.parent(id) else { return false };
    let has = |folder: u32, name: &str| tree.descend(folder, [name]).is_some_and(|i| tree.kind(i) == Kind::File);
    match tree.name(id) {
        // Without a lock file, other versions could come back.
        "node_modules" => has(project, "package.json") && LOCK_FILES.iter().any(|f| has(project, f)),
        ".next" => has(project, "package.json"),
        // Cargo marks its own folder, so another folder of that name stays out.
        "target" => has(project, "Cargo.toml") && has(id, "CACHEDIR.TAG"),
        "Pods" => has(project, "Podfile.lock"),
        _ => false,
    }
}

/// The latest change right inside a project, which includes its `.git` folder.
fn last_change(project: &Path) -> Option<u64> {
    let entries = std::fs::read_dir(project).ok()?;
    let latest: SystemTime = entries.filter_map(|e| e.ok()?.metadata().ok()?.modified().ok()).max()?;
    Some(latest.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Entry;

    /// Builds a tree from paths; those with a size are files.
    fn tree(paths: &[(&str, u64)]) -> Tree {
        fn fill(t: &mut Tree, id: u32, paths: &[(&str, u64)]) {
            let mut names: Vec<&str> = Vec::new();
            for (path, _) in paths {
                let name = path.split('/').next().unwrap();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            let entries: Vec<_> = names
                .iter()
                .map(|&name| match paths.iter().find(|(p, _)| *p == name) {
                    Some(&(_, size)) => Entry { name, kind: Kind::File, size },
                    None => Entry { name, kind: Kind::Dir, size: 0 },
                })
                .collect();
            let first = t.add_children(id, &entries);
            for (i, name) in names.iter().enumerate() {
                let inner: Vec<_> = paths
                    .iter()
                    .filter_map(|&(p, size)| Some((p.strip_prefix(name)?.strip_prefix('/')?, size)))
                    .collect();
                if !inner.is_empty() {
                    fill(t, first + i as u32, &inner);
                }
            }
        }
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        let mut t = Tree::new(Path::new(root), "Disk");
        fill(&mut t, ROOT, paths);
        t.finish();
        t
    }

    const MB: u64 = 1_000_000;

    fn home() -> &'static Path {
        Path::new(if cfg!(windows) { "C:\\Users\\me" } else { "/Users/me" })
    }

    fn found(t: &Tree, topic: Topic) -> Vec<String> {
        let groups = suggest(t, Some(home()), ROOT).unwrap();
        let items = groups.into_iter().filter(|g| g.topic == topic).flat_map(|g| g.items);
        items.map(|s| format!("{}/{}", s.found.location, s.found.child.name).replace('\\', "/")).collect()
    }

    #[test]
    fn suggests_only_project_folders_that_can_be_rebuilt() {
        let t = tree(&[
            ("Users/me/code/web/package.json", 1),
            ("Users/me/code/web/yarn.lock", 1),
            ("Users/me/code/web/node_modules/a/big.js", 9 * MB),
            ("Users/me/code/web/node_modules/a/node_modules/b.js", 5 * MB),
            ("Users/me/code/rust/Cargo.toml", 1),
            ("Users/me/code/rust/target/CACHEDIR.TAG", 1),
            ("Users/me/code/rust/target/debug", 8 * MB),
            // No lock file, not made by Cargo, and too small.
            ("Users/me/code/loose/package.json", 1),
            ("Users/me/code/loose/node_modules/a.js", 9 * MB),
            ("Users/me/code/shop/target/customers.csv", 9 * MB),
            ("Users/me/code/tiny/package.json", 1),
            ("Users/me/code/tiny/yarn.lock", 1),
            ("Users/me/code/tiny/node_modules/a.js", 1000),
        ]);
        assert_eq!(found(&t, Topic::Projects), ["code/web/node_modules", "code/rust/target"]);
    }

    #[test]
    fn leaves_the_packages_of_tools_and_apps_alone() {
        for place in [
            "Users/me/.vscode/extensions/x", "Users/me/Library/Application Support/x", "Users/me/AppData/Local/x",
            "Users/me/Tool.app/Contents", "Applications/x", "Users/other/code/x", "opt/x",
        ] {
            let paths = ["package.json", "yarn.lock", "node_modules/a.js"].map(|f| format!("{place}/{f}"));
            let mut all: Vec<_> = paths.iter().map(|p| (p.as_str(), 9 * MB)).collect();
            all.push(("Users/me/x", 1));
            assert_eq!(found(&tree(&all), Topic::Projects), [""; 0], "{place}");
        }
    }

    #[test]
    fn looks_for_projects_everywhere_on_other_disks() {
        let t = tree(&[("web/package.json", 1), ("web/yarn.lock", 1), ("web/node_modules/a.js", 9 * MB)]);
        assert_eq!(found(&t, Topic::Projects), ["web/node_modules"]);
    }

    #[cfg(not(windows))]
    #[test]
    fn finds_known_spots_in_the_home_folder() {
        let t = tree(&[
            ("Users/me/Library/Caches/com.example/data", 9 * MB),
            ("Users/me/Library/Caches/com.apple.Safari/data", 9 * MB),
            ("Users/me/Library/Caches/CloudKit/data", 9 * MB),
            ("Users/me/.cargo/registry/cache", 3 * MB),
            ("Users/me/.cargo/bin/tool", 3 * MB),
            ("Users/me/Downloads/App.DMG", 2 * MB),
            ("Users/me/Downloads/holiday.mov", 2 * MB),
            ("Users/other/Library/Caches/com.example/data", 9 * MB),
        ]);
        assert_eq!(found(&t, Topic::Caches), ["Library/Caches/com.example"]);
        assert_eq!(found(&t, Topic::Packages), [".cargo/registry"]);
        assert_eq!(found(&t, Topic::Installers), ["Downloads/App.DMG"]);
        assert_eq!(found(&t, Topic::Xcode), [""; 0]);
    }

    #[cfg(windows)]
    #[test]
    fn finds_known_spots_in_the_home_folder() {
        let t = tree(&[
            ("Users/me/AppData/Local/Temp/x/data", 9 * MB),
            ("Users/me/AppData/Roaming/x/data", 9 * MB),
            ("Users/me/Downloads/app-setup.exe", 2 * MB),
            ("Users/me/Downloads/portable.exe", 2 * MB),
        ]);
        assert_eq!(found(&t, Topic::Caches), ["AppData/Local/Temp/x"]);
        assert_eq!(found(&t, Topic::Installers), ["Downloads/app-setup.exe"]);
    }

    #[test]
    fn forgets_what_was_removed() {
        let mut t = tree(&[("web/package.json", 1), ("web/yarn.lock", 1), ("web/node_modules/a.js", 9 * MB)]);
        let groups = suggest(&t, None, ROOT).unwrap();
        assert_eq!((groups.len(), groups[0].total, groups[0].size), (1, 1, 9 * MB));
        t.remove(groups[0].items[0].found.child.id);
        assert!(suggest(&t, None, ROOT).unwrap().is_empty());
    }
}
