//! Keeps the last scan in a file, so Stana can open with it.
//!
//! The file starts with a version line and the details of the scan as JSON. Then
//! follow the root path, one short record for each node, and all names in one block.
//! Whatever can be worked out from the rest, such as totals, is left out.

use crate::platform::Volume;
use crate::tree::{Kind, Node, ROOT, Tree};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::{fs, io};

/// Change the number whenever the format changes. Other files are then ignored.
const MAGIC: &[u8] = b"stana scan 1\n";
const NO_PARENT: u32 = u32::MAX;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    /// As it was at the time of the scan.
    pub volume: Volume,
    /// Everything found, before anything was moved to the trash.
    pub size: u64,
    pub unreadable: u64,
    /// In milliseconds since 1970.
    pub scanned_at: u64,
}

pub struct Scan {
    pub info: Info,
    pub tree: Tree,
}

/// Replaces the file in one step, so a crash or a full disk leaves the old one intact.
pub fn write(file: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let draft = file.with_extension("tmp");
    fs::write(&draft, data).and_then(|()| fs::rename(&draft, file)).inspect_err(|_| {
        let _ = fs::remove_file(&draft);
    })
}

/// `None` if there is no file, or none this version understands.
pub fn read(file: &Path) -> Option<Scan> {
    decode(&fs::read(file).ok()?)
}

/// `None` for a root path that is not valid Unicode.
pub fn encode(scan: &Scan) -> Option<Vec<u8>> {
    let tree = &scan.tree;
    let info = serde_json::to_vec(&scan.info).ok()?;
    let root = tree.root_path.to_str()?;

    // Without the children, which are added up again when reading.
    let mut own: Vec<u64> = tree.nodes.iter().map(|n| n.size).collect();
    for n in tree.nodes.iter().skip(1).filter(|n| n.kind != Kind::Removed) {
        // A removed folder counts as empty, although its contents are still stored.
        let parent = &mut own[n.parent as usize];
        *parent = parent.saturating_sub(n.size);
    }

    let mut out = Vec::with_capacity(tree.names.len() + tree.nodes.len() * 8 + info.len() + 100);
    out.extend_from_slice(MAGIC);
    put(&mut out, info.len() as u64);
    out.extend_from_slice(&info);
    put(&mut out, root.len() as u64);
    out.extend_from_slice(root.as_bytes());
    put(&mut out, tree.nodes.len() as u64);
    for (n, own) in tree.nodes.iter().zip(own) {
        out.push(match n.kind {
            Kind::File => 0,
            Kind::Dir => 1,
            Kind::Removed => 2,
        });
        put(&mut out, n.name_len.into());
        put(&mut out, own);
        put(&mut out, n.child_count.into());
        if n.child_count > 0 {
            put(&mut out, n.first_child.into());
        }
    }
    out.extend_from_slice(tree.names.as_bytes());
    Some(out)
}

/// Checks everything the tree relies on, since a file can be damaged.
fn decode(data: &[u8]) -> Option<Scan> {
    let mut data = data.strip_prefix(MAGIC)?;
    let input = &mut data;
    let len = get(input)?;
    let info: Info = serde_json::from_slice(take(input, len)?).ok()?;
    let len = get(input)?;
    let root_path = PathBuf::from(str::from_utf8(take(input, len)?).ok()?);

    let count = u32::try_from(get(input)?).ok()?;
    // A node takes at least four bytes, so a wrong count cannot ask for endless memory.
    if count == 0 || count as usize > input.len() / 4 {
        return None;
    }
    let mut nodes = Vec::with_capacity(count as usize);
    let mut name_offset = 0u64;
    for _ in 0..count {
        let kind = match take(input, 1)?[0] {
            0 => Kind::File,
            1 => Kind::Dir,
            2 => Kind::Removed,
            _ => return None,
        };
        let name_len = u16::try_from(get(input)?).ok()?;
        let size = get(input)?;
        let child_count = u32::try_from(get(input)?).ok()?;
        let first_child = if child_count > 0 { u32::try_from(get(input)?).ok()? } else { 0 };
        let files = (kind == Kind::File) as u32;
        nodes.push(Node { size, name_offset, parent: NO_PARENT, first_child, child_count, files, name_len, kind });
        name_offset += u64::from(name_len);
    }

    let names = str::from_utf8(input).ok()?;
    if names.len() as u64 != name_offset || nodes[0].kind != Kind::Dir {
        return None;
    }
    nodes[0].parent = ROOT;
    let mut total = 0u64;
    for i in 0..nodes.len() {
        let Node { size, name_offset, first_child, child_count, .. } = nodes[i];
        total = total.checked_add(size)?;
        if !names.is_char_boundary(name_offset as usize) || nodes[i].parent == NO_PARENT {
            return None;
        }
        if child_count == 0 {
            continue;
        }
        let end = first_child.checked_add(child_count).filter(|&end| end <= count)?;
        if first_child as usize <= i {
            return None;
        }
        for child in &mut nodes[first_child as usize..end as usize] {
            if child.parent != NO_PARENT {
                return None;
            }
            child.parent = i as u32;
        }
    }
    let mut tree = Tree { root_path, nodes, names: names.to_owned() };
    tree.finish();
    Some(Scan { info, tree })
}

/// Seven bits a byte, smallest first. Most numbers here are small.
fn put(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn get(input: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let byte = take(input, 1)?[0];
        n |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(n);
        }
    }
    None
}

fn take<'a>(input: &mut &'a [u8], len: u64) -> Option<&'a [u8]> {
    let (head, rest) = input.split_at_checked(usize::try_from(len).ok()?)?;
    *input = rest;
    Some(head)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::Entry;

    fn scan() -> Scan {
        let mut tree = Tree::new(Path::new("/disk"), "Disk");
        let entry = |name, kind, size| Entry { name, kind, size };
        let top = tree.add_children(
            ROOT,
            &[entry("Fotos für Zoë", Kind::Dir, 4096), entry("empty", Kind::Dir, 0), entry("big.bin", Kind::File, 5_000_000_000)],
        );
        tree.add_children(top, &[entry("a.jpg", Kind::File, 300), entry("b.jpg", Kind::File, 20)]);
        tree.finish();
        let volume = Volume {
            name: "Disk".into(),
            mount: "/disk".into(),
            file_system: "APFS".into(),
            total: 9_000_000_000,
            free: 1,
            is_system: false,
            disk_id: "disk1".into(),
            disk_name: "SSD".into(),
            disk_size: 9_000_000_000,
            internal: true,
        };
        Scan { info: Info { volume, size: tree.size(), unreadable: 3, scanned_at: 1_700_000_000_000 }, tree }
    }

    fn views(tree: &Tree) -> String {
        let ids = 0..tree.nodes.len() as u32;
        format!("{:?}", ids.map(|id| tree.view(id, 6, 0.0)).collect::<Vec<_>>())
    }

    #[test]
    fn a_saved_scan_comes_back_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new folder/scan");
        let mut scan = scan();
        for removed in [None, Some(4), Some(1)] {
            if let Some(id) = removed {
                scan.tree.remove(id);
            }
            write(&file, &encode(&scan).unwrap()).unwrap();
            let back = read(&file).unwrap();
            assert_eq!(views(&back.tree), views(&scan.tree));
            assert_eq!(format!("{:?}", back.info), format!("{:?}", scan.info));
        }
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn damaged_files_never_crash() {
        assert!(read(Path::new("/does/not/exist")).is_none());
        let good = encode(&scan()).unwrap();
        for len in 0..good.len() {
            assert!(decode(&good[..len]).is_none(), "cut off after {len} bytes");
        }
        // Some changes still make a valid file, such as another letter in a name.
        for i in 0..good.len() {
            for value in [0, 1, 2, 5, 0x7f, 0x80, 0xff] {
                let mut bad = good.clone();
                bad[i] = value;
                if let Some(mut scan) = decode(&bad) {
                    views(&scan.tree);
                    scan.tree.remove(1);
                    encode(&scan);
                }
            }
        }
    }
}
