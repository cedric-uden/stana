//! Placeholder so the app builds elsewhere until the Windows scanner exists.

use super::{RawEntry, Volume};
use std::{io, path::Path};

pub fn list_volumes() -> Result<Vec<Volume>, String> {
    Err("Scanning is not supported on this system yet".into())
}

pub struct Scope;

impl Scope {
    pub fn new(_root: &Path) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn read_dir(&self, _path: &Path, _out: &mut Vec<RawEntry>) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

pub fn prepare_thread() {}

pub fn trash(path: &Path) -> Result<(), trash::Error> {
    trash::delete(path)
}

pub fn open_trash() -> Result<(), String> {
    Err("Opening the trash is not supported on this system yet".into())
}

pub fn has_full_access() -> bool {
    true
}

pub fn open_access_settings() -> Result<(), String> {
    Ok(())
}
