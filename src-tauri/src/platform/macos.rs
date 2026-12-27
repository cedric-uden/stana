use super::{RawEntry, Volume};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_int, c_void};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const DATA_VOLUME: &str = "/System/Volumes/Data";

// ---------------------------------------------------------------- volumes

struct Mount {
    /// e.g. `disk3s1`; mounts without a `/dev` device are left out.
    device: String,
    path: PathBuf,
    file_system: String,
    browsable: bool,
    total: u64,
    free: u64,
}

fn mounts() -> Vec<Mount> {
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if count <= 0 {
        return Vec::new();
    }
    // Leave room for volumes mounted between the two calls.
    let capacity = count as usize + 8;
    let mut stats: Vec<libc::statfs> = Vec::with_capacity(capacity);
    let bytes = (capacity * size_of::<libc::statfs>()) as c_int;
    let count = unsafe { libc::getfsstat(stats.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
    // SAFETY: the kernel initialized `count` entries, at most `capacity`.
    unsafe { stats.set_len(count.max(0) as usize) };

    let text = |s: &[libc::c_char]| {
        // SAFETY: the kernel NUL-terminates these fixed-size fields.
        unsafe { CStr::from_ptr(s.as_ptr()) }.to_string_lossy().into_owned()
    };
    stats
        .iter()
        .filter(|s| s.f_flags & libc::MNT_LOCAL as u32 != 0)
        .filter_map(|s| {
            Some(Mount {
                device: text(&s.f_mntfromname).strip_prefix("/dev/")?.to_owned(),
                path: text(&s.f_mntonname).into(),
                file_system: text(&s.f_fstypename),
                browsable: s.f_flags & libc::MNT_DONTBROWSE as u32 == 0,
                total: s.f_blocks * s.f_bsize as u64,
                free: s.f_bavail * s.f_bsize as u64,
            })
        })
        .collect()
}

/// `disk3s1s1` -> `disk3`
fn whole_disk(device: &str) -> &str {
    let digits = device.strip_prefix("disk").unwrap_or("");
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    &device[..device.len() - digits.len() + end]
}

fn disk_info(target: &str) -> Option<plist::Dictionary> {
    let out = Command::new("/usr/sbin/diskutil").args(["info", "-plist", target]).output().ok()?;
    plist::from_bytes(&out.stdout).ok()
}

pub fn list_volumes() -> Result<Vec<Volume>, String> {
    let mut disks: HashMap<String, Option<plist::Dictionary>> = HashMap::new();
    let mut volumes = Vec::new();
    for m in mounts().into_iter().filter(|m| m.browsable) {
        let Some(info) = disk_info(&m.device) else { continue };
        let string = |d: &plist::Dictionary, key: &str| {
            d.get(key).and_then(|v| v.as_string()).filter(|s| !s.is_empty()).map(str::to_owned)
        };
        if string(&info, "BusProtocol").as_deref() == Some("Disk Image") {
            continue;
        }
        // APFS volumes live on a virtual disk; follow it to the physical one.
        let store = info
            .get("APFSPhysicalStores")
            .and_then(|v| v.as_array()?.first()?.as_dictionary()?.get("APFSPhysicalStore")?.as_string());
        let disk_id = whole_disk(store.unwrap_or(&m.device)).to_owned();
        let disk = disks.entry(disk_id.clone()).or_insert_with(|| disk_info(&disk_id));
        let disk = disk.as_ref().unwrap_or(&info);
        volumes.push(Volume {
            name: string(&info, "VolumeName").unwrap_or_else(|| m.path.display().to_string()),
            is_system: m.path == Path::new("/"),
            mount: m.path.to_string_lossy().into_owned(),
            file_system: string(&info, "FilesystemUserVisibleName").unwrap_or(m.file_system),
            total: m.total,
            free: m.free,
            disk_name: string(disk, "MediaName").unwrap_or_else(|| disk_id.clone()),
            disk_size: disk.get("Size").and_then(|v| v.as_unsigned_integer()).unwrap_or(m.total),
            internal: disk.get("Internal").and_then(|v| v.as_boolean()).unwrap_or(false),
            disk_id,
        });
    }
    volumes.sort_by_key(|v| (!v.is_system, !v.internal, v.disk_id.clone(), v.mount.clone()));
    Ok(volumes)
}

// ---------------------------------------------------------------- permissions

/// Full Disk Access cannot be queried, but this file is only readable with it.
pub fn has_full_access() -> bool {
    File::open("/Library/Application Support/com.apple.TCC/TCC.db").is_ok()
}

pub fn open_access_settings() -> Result<(), String> {
    Command::new("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
        .status()
        .map(drop)
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- trash

/// Uses NSFileManager: Finder scripting would need one more permission.
pub fn trash(path: &Path) -> Result<(), trash::Error> {
    use trash::macos::{DeleteMethod, TrashContextExtMacos};
    let mut context = trash::TrashContext::new();
    context.set_delete_method(DeleteMethod::NsFileManager);
    context.delete(path)
}

pub fn open_trash() -> Result<(), String> {
    let home = std::env::home_dir().ok_or("No home folder")?;
    Command::new("/usr/bin/open").arg(home.join(".Trash")).status().map(drop).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- directory reading

unsafe extern "C" {
    fn setiopolicy_np(iotype: c_int, scope: c_int, policy: c_int) -> c_int;
}

/// Keeps the scan from downloading files that only exist in iCloud.
pub fn prepare_thread() {
    const IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES: c_int = 3;
    const IOPOL_SCOPE_THREAD: c_int = 1;
    const IOPOL_MATERIALIZE_DATALESS_FILES_OFF: c_int = 1;
    unsafe {
        setiopolicy_np(
            IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES,
            IOPOL_SCOPE_THREAD,
            IOPOL_MATERIALIZE_DATALESS_FILES_OFF,
        );
    }
}

/// Which folders belong to one scan.
pub struct Scope {
    devices: HashSet<u64>,
    skip: HashSet<PathBuf>,
}

impl Scope {
    pub fn new(root: &Path) -> io::Result<Self> {
        let mut devices = HashSet::from([std::fs::metadata(root)?.dev()]);
        let mut skip = HashSet::new();
        if root == Path::new("/") {
            // The startup disk is several volumes sharing one container. Include
            // the hidden system ones (swap, preboot, ...) that use its space.
            let mounts = mounts();
            let container = mounts.iter().find(|m| m.path == root).map(|m| whole_disk(&m.device).to_owned());
            for m in &mounts {
                if m.path.starts_with("/System/Volumes") && Some(whole_disk(&m.device)) == container.as_deref() {
                    devices.extend(std::fs::metadata(&m.path).map(|md| md.dev()));
                }
            }
            // Firmlinks show Data volume folders at the root as well. Visit them
            // there only, and just the leftovers under /System/Volumes/Data.
            let firmlinks = std::fs::read_to_string("/usr/share/firmlinks").unwrap_or_default();
            skip.extend(
                firmlinks
                    .lines()
                    .filter_map(|l| l.split_once('\t'))
                    .map(|(_, target)| Path::new(DATA_VOLUME).join(target)),
            );
        }
        Ok(Scope { devices, skip })
    }

    /// Appends the entries of `path`. On error, `out` keeps what was read so far.
    pub fn read_dir(&self, path: &Path, out: &mut Vec<RawEntry>) -> io::Result<()> {
        if self.skip.contains(path) {
            return Ok(());
        }
        let c_path = CString::new(path.as_os_str().as_bytes())?;
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        let fd = unsafe { libc::open(c_path.as_ptr(), flags) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `fd` was just opened and is owned by nothing else.
        let dir = unsafe { File::from_raw_fd(fd) };
        let device = dir.metadata()?.dev();
        // Another disk mounted inside this one is scanned on its own.
        if !self.devices.contains(&device) {
            return Ok(());
        }
        BUFFER.with_borrow_mut(|buffer| read_entries(&dir, device, buffer, out))
    }
}

// u64 elements keep the buffer aligned for the kernel.
thread_local!(static BUFFER: RefCell<Vec<u64>> = RefCell::new(vec![0; 32 * 1024]));

// From <sys/attr.h>, <sys/vnode.h> and <sys/stat.h>; missing in the libc crate.
const ATTR_CMN_ERROR: u32 = 0x2000_0000;
const VDIR: u32 = 2;
const SF_DATALESS: u32 = 0x4000_0000;
const DIR_MNTSTATUS_TRIGGER: u32 = 2;

fn read_entries(dir: &File, device: u64, buffer: &mut [u64], out: &mut Vec<RawEntry>) -> io::Result<()> {
    let mut request = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: libc::ATTR_CMN_RETURNED_ATTRS
            | libc::ATTR_CMN_NAME
            | libc::ATTR_CMN_OBJTYPE
            | libc::ATTR_CMN_FLAGS
            | libc::ATTR_CMN_FILEID
            | ATTR_CMN_ERROR,
        volattr: 0,
        dirattr: libc::ATTR_DIR_MOUNTSTATUS,
        fileattr: libc::ATTR_FILE_LINKCOUNT | libc::ATTR_FILE_ALLOCSIZE,
        forkattr: 0,
    };
    loop {
        let count = unsafe {
            libc::getattrlistbulk(
                dir.as_raw_fd(),
                (&raw mut request).cast::<c_void>(),
                buffer.as_mut_ptr().cast::<c_void>(),
                size_of_val(buffer),
                0,
            )
        };
        match count {
            0 => return Ok(()),
            n if n < 0 => {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
            n => {
                // SAFETY: any initialized u64 slice can be viewed as bytes.
                let mut rest =
                    unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), size_of_val(buffer)) };
                for _ in 0..n {
                    let length = Reader(rest).u32() as usize;
                    let (entry, next) = rest.split_at(length);
                    out.extend(parse_entry(entry, device));
                    rest = next;
                }
            }
        }
    }
}

/// Reads the packed, 4-byte aligned attributes in the order the kernel writes them.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (head, rest) = self.0.split_first_chunk::<N>().expect("truncated directory entry");
        self.0 = rest;
        *head
    }
    fn u32(&mut self) -> u32 {
        u32::from_ne_bytes(self.take())
    }
    fn u64(&mut self) -> u64 {
        u64::from_ne_bytes(self.take())
    }
}

/// See getattrlistbulk(2). Only attributes flagged as returned are present.
fn parse_entry(entry: &[u8], device: u64) -> Option<RawEntry> {
    let mut r = Reader(entry);
    r.u32(); // entry length
    let common = r.u32();
    let _volume = r.u32();
    let dir = r.u32();
    let file = r.u32();
    let _fork = r.u32();

    if common & ATTR_CMN_ERROR != 0 && r.u32() != 0 {
        return None;
    }
    if common & libc::ATTR_CMN_NAME == 0 {
        return None;
    }
    // The name lives at an offset relative to its own reference.
    let reference = entry.len() - r.0.len();
    let offset = r.u32() as i32;
    let length = r.u32() as usize; // includes the trailing NUL
    let start = reference.checked_add_signed(offset as isize)?;
    let name = entry.get(start..start + length.saturating_sub(1))?;

    let kind = if common & libc::ATTR_CMN_OBJTYPE != 0 { r.u32() } else { 0 };
    let flags = if common & libc::ATTR_CMN_FLAGS != 0 { r.u32() } else { 0 };
    let file_id = if common & libc::ATTR_CMN_FILEID != 0 { r.u64() } else { 0 };
    let mount_status = if dir & libc::ATTR_DIR_MOUNTSTATUS != 0 { r.u32() } else { 0 };
    let links = if file & libc::ATTR_FILE_LINKCOUNT != 0 { r.u32() } else { 1 };
    let size = if file & libc::ATTR_FILE_ALLOCSIZE != 0 { r.u64() } else { 0 };

    let is_dir = kind == VDIR;
    Some(RawEntry {
        name: String::from_utf8_lossy(name).into_owned(),
        size,
        is_dir,
        // Dataless folders live in the cloud; triggers would mount something.
        descend: is_dir && flags & SF_DATALESS == 0 && mount_status & DIR_MNTSTATUS_TRIGGER == 0,
        link_id: (links > 1 && !is_dir).then_some((device, file_id)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_slices_from_device_names() {
        for (device, whole) in [("disk3s1s1", "disk3"), ("disk12s4", "disk12"), ("disk0", "disk0"), ("x", "x")] {
            assert_eq!(whole_disk(device), whole);
        }
    }

    #[test]
    fn finds_the_startup_disk() {
        let volumes = list_volumes().unwrap();
        let system = volumes.iter().find(|v| v.is_system).unwrap();
        assert!(system.total > system.free && !system.disk_id.is_empty());
    }
}
