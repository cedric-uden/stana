use super::{Preview, RawEntry, Volume};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{OsString, c_void};
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::offset_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::Foundation::ERROR_NO_MORE_FILES;
use windows_sys::Win32::Storage::FileSystem::{
    BusType1394, BusTypeFileBackedVirtual, BusTypeMmc, BusTypeSd, BusTypeUsb, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY, FileIdBothDirectoryInfo,
    GetDiskFreeSpaceExW, GetDriveTypeW, GetFileInformationByHandleEx, GetLogicalDrives, GetVolumeInformationW,
    GetVolumePathNameW,
};
use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    DISK_GEOMETRY_EX, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_STORAGE_GET_DEVICE_NUMBER,
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER,
    STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
};

fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn from_wide(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

// ---------------------------------------------------------------- volumes

/// Label and file system name of a volume root such as `C:\`.
fn volume_information(root: &[u16]) -> Option<(String, String)> {
    let (mut label, mut file_system) = ([0u16; 261], [0u16; 261]);
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            file_system.as_mut_ptr(),
            file_system.len() as u32,
        )
    };
    (ok != 0).then(|| (from_wide(&label), from_wide(&file_system)))
}

/// Opens a device for metadata only, which needs no administrator rights.
fn open_device(path: &str) -> io::Result<File> {
    OpenOptions::new().access_mode(0).open(path)
}

/// Runs a device query. Returns how many bytes of `output` were filled.
fn device_query<I>(device: &File, code: u32, input: Option<&I>, output: &mut [u64]) -> Option<usize> {
    let mut returned = 0;
    let ok = unsafe {
        DeviceIoControl(
            device.as_raw_handle() as _,
            code,
            input.map_or(std::ptr::null(), |i| (i as *const I).cast::<c_void>()),
            input.map_or(0, |_| size_of::<I>() as u32),
            output.as_mut_ptr().cast::<c_void>(),
            size_of_val(output) as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(returned as usize)
}

/// Reads a `T` that a device query wrote to the start of `buffer`.
fn read_struct<T: Copy>(buffer: &[u64], filled: usize) -> Option<T> {
    if filled < size_of::<T>() || size_of_val(buffer) < size_of::<T>() {
        return None;
    }
    // SAFETY: long enough per the check above, and only used with plain C structs.
    Some(unsafe { buffer.as_ptr().cast::<T>().read_unaligned() })
}

fn disk_number(drive: char) -> Option<u32> {
    let device = open_device(&format!(r"\\.\{drive}:")).ok()?;
    let mut buffer = [0u64; 8];
    let filled = device_query::<()>(&device, IOCTL_STORAGE_GET_DEVICE_NUMBER, None, &mut buffer)?;
    Some(read_struct::<STORAGE_DEVICE_NUMBER>(&buffer, filled)?.DeviceNumber)
}

#[derive(Clone)]
struct Disk {
    name: String,
    size: Option<u64>,
    internal: bool,
    /// A mounted disk image, not a physical disk.
    image: bool,
}

fn disk(number: u32) -> Option<Disk> {
    let device = open_device(&format!(r"\\.\PhysicalDrive{number}")).ok()?;
    let mut buffer = [0u64; 128];

    let size = device_query::<()>(&device, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, None, &mut buffer)
        .filter(|&filled| filled >= offset_of!(DISK_GEOMETRY_EX, DiskSize) + 8)
        .map(|_| buffer[offset_of!(DISK_GEOMETRY_EX, DiskSize) / 8]);

    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let filled = device_query(&device, IOCTL_STORAGE_QUERY_PROPERTY, Some(&query), &mut buffer)?;
    let descriptor: STORAGE_DEVICE_DESCRIPTOR = read_struct(&buffer, filled)?;
    let bytes: Vec<u8> = buffer.iter().flat_map(|v| v.to_ne_bytes()).take(filled).collect();
    let product = match descriptor.ProductIdOffset as usize {
        0 => String::new(),
        offset => {
            let text = bytes.get(offset..).unwrap_or_default();
            let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
            String::from_utf8_lossy(&text[..end]).trim().to_owned()
        }
    };
    #[allow(non_upper_case_globals)]
    let external = matches!(descriptor.BusType, BusTypeUsb | BusTypeSd | BusTypeMmc | BusType1394);
    Some(Disk {
        name: if product.is_empty() { format!("Disk {number}") } else { product },
        size,
        internal: !external,
        image: descriptor.BusType == BusTypeFileBackedVirtual,
    })
}

pub fn list_volumes() -> Result<Vec<Volume>, String> {
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    // An empty card reader should be skipped, not raise a dialog.
    unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, std::ptr::null_mut()) };

    let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let present = unsafe { GetLogicalDrives() };
    if present == 0 {
        return Err(io::Error::last_os_error().to_string());
    }
    let mut disks: HashMap<u32, Option<Disk>> = HashMap::new();
    let mut volumes = Vec::new();
    for letter in ('A'..='Z').enumerate().filter(|(i, _)| present & (1 << i) != 0).map(|(_, c)| c) {
        let mount = format!(r"{letter}:\");
        let root = wide(&mount);
        if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, DRIVE_REMOVABLE | DRIVE_FIXED) {
            continue;
        }
        let Some((label, file_system)) = volume_information(&root) else { continue };
        let (mut free, mut total) = (0, 0);
        if unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) } == 0 {
            continue;
        }
        // Volumes spanning several disks have no single number; show them on their own.
        let number = disk_number(letter);
        let disk = number.and_then(|n| disks.entry(n).or_insert_with(|| disk(n)).clone());
        if disk.as_ref().is_some_and(|d| d.image) {
            continue;
        }
        volumes.push(Volume {
            name: format!("{} ({letter}:)", if label.is_empty() { "Local Disk" } else { &label }),
            file_system,
            total,
            free,
            is_system: system_drive.eq_ignore_ascii_case(&mount[..2]),
            disk_id: number.map_or_else(|| mount[..2].to_owned(), |n| format!("disk{n}")),
            disk_name: match (&disk, number) {
                (Some(d), _) => d.name.clone(),
                (None, Some(n)) => format!("Disk {n}"),
                (None, None) => format!("Drive {letter}:"),
            },
            disk_size: disk.as_ref().and_then(|d| d.size).unwrap_or(total),
            internal: disk.is_none_or(|d| d.internal),
            mount,
        });
    }
    volumes.sort_by_key(|v| (!v.is_system, !v.internal, v.disk_id.clone(), v.mount.clone()));
    Ok(volumes)
}

// ---------------------------------------------------------------- permissions

/// Windows has no switch like macOS' Full Disk Access.
pub fn has_full_access() -> bool {
    true
}

pub fn open_access_settings() -> Result<(), String> {
    Ok(())
}

// ---------------------------------------------------------------- trash

/// Fails, rather than deleting for good, when an item doesn't fit the Recycle Bin.
pub fn trash(path: &Path) -> Result<(), trash::Error> {
    trash::delete(path)
}

pub fn open_trash() -> Result<(), String> {
    Command::new("explorer.exe").arg("shell:RecycleBinFolder").spawn().map(drop).map_err(|e| e.to_string())
}

/// Windows has no built-in counterpart, so the interface doesn't offer it.
pub fn quick_look(_: &tauri::WebviewWindow, _: Option<PathBuf>, _: Preview) -> Result<bool, String> {
    Ok(false)
}

// ---------------------------------------------------------------- directory reading

pub fn prepare_thread() {}

pub struct Scope {
    /// Whether file ids are unique and stable, so hard links can be recognized.
    has_file_ids: bool,
}

/// `C:\x` -> `\\?\C:\x`, which allows long paths and names ending in a dot or space.
fn verbatim(path: &Path) -> OsString {
    let mut full = OsString::new();
    if !path.as_os_str().to_string_lossy().starts_with(r"\\") {
        full.push(r"\\?\");
    }
    full.push(path);
    full
}

fn open_dir(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(verbatim(path))
}

impl Scope {
    pub fn new(root: &Path) -> io::Result<Self> {
        open_dir(root)?;
        let mut volume = [0u16; 261];
        let ok = unsafe { GetVolumePathNameW(wide(root).as_ptr(), volume.as_mut_ptr(), volume.len() as u32) };
        let file_system = if ok != 0 { volume_information(&volume).map(|v| v.1) } else { None };
        Ok(Scope { has_file_ids: file_system.as_deref() == Some("NTFS") })
    }

    /// Appends the entries of `path`. On error, `out` keeps what was read so far.
    pub fn read_dir(&self, path: &Path, out: &mut Vec<RawEntry>) -> io::Result<()> {
        let dir = open_dir(path)?;
        BUFFER.with_borrow_mut(|buffer| {
            loop {
                let ok = unsafe {
                    GetFileInformationByHandleEx(
                        dir.as_raw_handle() as _,
                        FileIdBothDirectoryInfo,
                        buffer.as_mut_ptr().cast::<c_void>(),
                        size_of_val(buffer.as_slice()) as u32,
                    )
                };
                if ok == 0 {
                    let error = io::Error::last_os_error();
                    let done = error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32);
                    return if done { Ok(()) } else { Err(error) };
                }
                self.parse(buffer, out);
            }
        })
    }

    fn parse(&self, buffer: &[u64], out: &mut Vec<RawEntry>) {
        // SAFETY: any initialized u64 slice can be viewed as bytes.
        let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), size_of_val(buffer)) };
        let mut offset = 0;
        loop {
            let entry = &bytes[offset..];
            assert!(entry.len() >= size_of::<FILE_ID_BOTH_DIR_INFO>(), "truncated directory entry");
            // SAFETY: checked to be long enough; the struct is plain data.
            let info = unsafe { entry.as_ptr().cast::<FILE_ID_BOTH_DIR_INFO>().read_unaligned() };
            let start = offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
            let units: Vec<u16> = entry[start..start + info.FileNameLength as usize]
                .as_chunks()
                .0
                .iter()
                .map(|&unit| u16::from_ne_bytes(unit))
                .collect();
            let name = String::from_utf16_lossy(&units);
            if name != "." && name != ".." {
                // For reparse points, `EaSize` holds the reparse tag.
                out.push(self.entry(name, info.FileAttributes, info.EaSize, info.AllocationSize, info.FileId));
            }
            if info.NextEntryOffset == 0 {
                return;
            }
            offset += info.NextEntryOffset as usize;
        }
    }

    fn entry(&self, name: String, attributes: u32, tag: u32, allocated: i64, file_id: i64) -> RawEntry {
        // Set for links, junctions and mounted folders, but not for OneDrive folders.
        const NAME_SURROGATE: u32 = 0x2000_0000;
        let is_link = attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && tag & NAME_SURROGATE != 0;
        let is_dir = attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
        let size = if is_dir { 0 } else { allocated.max(0) as u64 };
        RawEntry {
            name,
            size,
            is_dir,
            // Opening a recall-on-open folder would fetch it from the cloud.
            descend: is_dir && !is_link && attributes & FILE_ATTRIBUTE_RECALL_ON_OPEN == 0,
            // The listing has no link count, so every file is a candidate.
            link_id: (self.has_file_ids && size > 0).then_some((0, file_id as u64)),
        }
    }
}

// u64 elements keep the buffer aligned for the kernel.
thread_local!(static BUFFER: RefCell<Vec<u64>> = RefCell::new(vec![0; 8 * 1024]));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_system_drive() {
        let volumes = list_volumes().unwrap();
        println!("{volumes:#?}");
        let system = volumes.iter().find(|v| v.is_system).unwrap();
        assert!(system.total > system.free && !system.disk_name.is_empty());
        assert!(system.disk_size >= system.total);
    }

    #[test]
    fn cloud_folders_are_entered_but_links_are_not() {
        let scope = Scope { has_file_ids: true };
        let descend = |attributes, tag| {
            scope.entry("x".into(), attributes | FILE_ATTRIBUTE_DIRECTORY, tag, 0, 1).descend
        };
        const ONEDRIVE: u32 = 0x9000_601A;
        const JUNCTION: u32 = 0xA000_0003;
        const SYMLINK: u32 = 0xA000_000C;
        assert!(descend(0, 0));
        assert!(descend(FILE_ATTRIBUTE_REPARSE_POINT, ONEDRIVE));
        assert!(!descend(FILE_ATTRIBUTE_REPARSE_POINT, JUNCTION));
        assert!(!descend(FILE_ATTRIBUTE_REPARSE_POINT, SYMLINK));
        assert!(!descend(FILE_ATTRIBUTE_RECALL_ON_OPEN, 0));
    }

    #[test]
    fn recycles_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("stana-test.txt");
        std::fs::write(&file, "x").unwrap();
        trash(&file).unwrap();
        assert!(!file.exists());
    }
}
