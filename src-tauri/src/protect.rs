//! Paths Stana refuses to move to the trash, whatever the interface asks for.
//!
//! The rules take path components instead of paths, so both systems' rules can
//! be tested on either one.

use std::path::{Component, Path};

const HOME_FOLDERS: [&str; 13] = [
    "Applications", "Contacts", "Desktop", "Documents", "Downloads", "Favorites", "Library", "Movies", "Music",
    "OneDrive", "Pictures", "Public", "Videos",
];

/// Folders that macOS shows as one item. An app keeps track of what is inside, so
/// taking out single files would break it. The whole item can still go.
const PACKAGES: [&str; 9] = [
    ".app", ".photoslibrary", ".photolibrary", ".musiclibrary", ".tvlibrary", ".imovielibrary", ".fcpbundle", ".logicx",
    ".band",
];

pub fn is_protected(path: &Path) -> bool {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => match name.to_str() {
                Some(name) => parts.push(name),
                None => return true,
            },
            Component::ParentDir | Component::CurDir => return true,
            Component::Prefix(_) | Component::RootDir => {}
        }
    }
    if !path.is_absolute() {
        return true;
    }
    if cfg!(windows) { windows(&parts) } else { macos(&parts) }
}

fn macos(parts: &[&str]) -> bool {
    // Already in the trash.
    if parts.iter().any(|p| matches!(*p, ".Trash" | ".Trashes")) {
        return true;
    }
    if let [folders @ .., _] = parts
        && folders.iter().any(|f| PACKAGES.iter().any(|p| f.to_lowercase().ends_with(p)))
    {
        return true;
    }
    match parts {
        [] => true,
        ["System" | "bin" | "sbin" | "dev" | "private" | "etc" | "var" | "tmp" | "cores" | "home", ..] => true,
        ["usr", "local", _, _, ..] => false,
        ["usr", ..] => true,
        ["Volumes"] | ["Volumes", _] => true,
        ["Applications"] | ["Applications", "Utilities"] => true,
        ["opt"] | ["opt", "homebrew"] => true,
        ["Library", "Apple" | "Keychains", ..] => true,
        ["Library"] | ["Library", _] => true,
        ["Users"] | ["Users", _] => true,
        ["Users", _, "Library", "Keychains", ..] => true,
        ["Users", _, "Library", "Mobile Documents" | "CloudStorage", _] => true,
        ["Users", _, "Library", _] => true,
        ["Users", _, folder] => HOME_FOLDERS.contains(folder),
        // Hidden system files at the top of the disk.
        [name] => name.starts_with('.'),
        _ => false,
    }
}

fn windows(parts: &[&str]) -> bool {
    let lower: Vec<String> = parts.iter().map(|p| p.to_lowercase()).collect();
    let lower: Vec<&str> = lower.iter().map(String::as_str).collect();
    match lower.as_slice() {
        [] => true,
        [
            "windows" | "$recycle.bin" | "system volume information" | "recovery" | "boot" | "efi" | "perflogs"
            | "$winreagent" | "$sysreset" | "config.msi" | "documents and settings",
            ..,
        ] => true,
        ["pagefile.sys" | "hiberfil.sys" | "swapfile.sys" | "bootmgr" | "bootnxt" | "dumpstack.log.tmp"] => true,
        // Installed programs should be uninstalled, not deleted.
        ["program files" | "program files (x86)", ..] => true,
        ["programdata"] | ["programdata", _] | ["programdata", "microsoft" | "package cache", ..] => true,
        ["users"] | ["users", _] => true,
        ["users", _, "appdata"] | ["users", _, "appdata", _] => true,
        ["users", _, "appdata", "local" | "roaming", "microsoft" | "packages"] => true,
        ["users", _, folder] => {
            folder.starts_with("ntuser")
                || folder.starts_with("onedrive - ")
                || HOME_FOLDERS.iter().any(|f| f.eq_ignore_ascii_case(folder))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(path: &str) -> Vec<&str> {
        path.split('/').filter(|p| !p.is_empty()).collect()
    }

    #[test]
    fn macos_rules() {
        for path in [
            "/", "/System", "/System/Library/Fonts/a.ttf", "/usr", "/usr/bin/ls", "/usr/local", "/usr/local/bin",
            "/private/var/db/x", "/Library", "/Library/Caches", "/Library/Keychains/System.keychain", "/Applications",
            "/Users", "/Users/me", "/Users/me/Documents", "/Users/me/Library", "/Users/me/Library/Caches",
            "/Users/me/Library/Keychains/login.keychain-db", "/Users/me/Library/Mobile Documents/com~apple~CloudDocs",
            "/Users/me/.Trash", "/Users/me/.Trash/old.zip", "/Volumes", "/Volumes/USB", "/Volumes/USB/.Trashes/501/a",
            "/.VolumeIcon.icns", "/Applications/Old.app/Contents/Info.plist",
            "/Users/me/Pictures/Photos Library.photoslibrary/originals/1/a.heic",
        ] {
            assert!(macos(&split(path)), "{path} must be protected");
        }
        for path in [
            "/Applications/Old.app", "/Library/Caches/com.example", "/Users/me/Downloads/big.dmg",
            "/Users/me/Library/Caches/com.example", "/Users/me/code", "/usr/local/Cellar/old",
            "/Volumes/USB/movie.mov", "/opt/homebrew/Cellar/old", "/Users/me/Pictures/Old.photoslibrary",
        ] {
            assert!(!macos(&split(path)), "{path} should be removable");
        }
    }

    #[test]
    fn windows_rules_ignore_case() {
        for path in [
            "", "WINDOWS/system32/ntdll.dll", "Program Files/App", "ProgramData/Vendor", "pagefile.sys", "$Recycle.Bin/x",
            "Users", "users/Me", "Users/Me/documents", "Users/Me/NTUSER.DAT", "Users/Me/AppData/Local",
        ] {
            assert!(windows(&split(path)), "{path} must be protected");
        }
        for path in ["Games/Old", "Users/Me/Downloads/setup.exe", "Users/Me/AppData/Local/Temp", "ProgramData/Vendor/cache"] {
            assert!(!windows(&split(path)), "{path} should be removable");
        }
    }

    #[test]
    fn relative_and_unresolved_paths_are_protected() {
        assert!(is_protected(Path::new("Users/me/Downloads/a")));
        assert!(is_protected(Path::new("/Users/me/Downloads/../../../System/x")));
    }
}
