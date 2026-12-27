//! Everything that differs per operating system. Each platform module provides
//! `list_volumes`, `Scope`, `prepare_thread`, `trash`, `open_trash`, `quick_look`,
//! `has_full_access` and `open_access_settings`.

use serde::{Deserialize, Serialize};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(target_os = "macos")]
mod quick_look;
#[cfg(target_os = "macos")]
pub use quick_look::quick_look;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Preview {
    /// Opens the preview, or closes it when it is open.
    Toggle,
    /// Shows another item if the preview is open.
    Update,
    Close,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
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
    /// (device, file id), set for files that may have more than one hard link.
    pub link_id: Option<(u64, u64)>,
}
