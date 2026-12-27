//! Everything that differs per operating system. Each platform module provides
//! `list_volumes`, `Scope`, `prepare_thread`, `trash`, `open_trash`, `has_full_access` and
//! `open_access_settings`.

use serde::Serialize;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(not(target_os = "macos"))]
mod unsupported;
#[cfg(not(target_os = "macos"))]
pub use unsupported::*;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    pub name: String,
    pub mount: String,
    pub file_system: String,
    pub total: u64,
    pub free: u64,
    pub is_system: bool,
    /// Physical disk this volume lives on.
    pub disk_id: String,
    pub disk_name: String,
    pub disk_size: u64,
    pub internal: bool,
}

pub struct RawEntry {
    pub name: String,
    /// Allocated bytes; 0 for folders.
    pub size: u64,
    pub is_dir: bool,
    /// Whether the walk should enter this folder.
    pub descend: bool,
    /// (device, file id), set only for files with more than one hard link.
    pub link_id: Option<(u64, u64)>,
}
