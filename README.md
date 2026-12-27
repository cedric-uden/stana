# Stana

A storage analyzer for macOS and Windows. It scans a disk and draws it as a ring
chart: the disk in the center, one ring per folder level, each arc as wide as its
share of storage.

Pick files or folders in the list, review them, then move them to the Trash or
Recycle Bin. Stana never deletes anything permanently, and refuses paths the
system or your account needs (see `protect.rs`).

## Install

Download the `.dmg` (Apple silicon) or the `-setup.exe` (Windows) from the
[releases](https://github.com/cedric-uden/stana/releases).

Neither is signed with a paid certificate, so the system warns when you first open it:

- **macOS:** try to open Stana once, then go to System Settings › Privacy & Security
  and choose "Open Anyway".
- **Windows:** choose "More info", then "Run anyway".

## Develop

Needs Rust, Node and pnpm, plus the Xcode Command Line Tools on macOS or the
Microsoft C++ Build Tools on Windows.

```sh
pnpm install
pnpm tauri dev                                  # run the app
pnpm tauri build                                # build an installer
cd src-tauri && cargo test                      # run the tests
cargo run --release --example scan -- /Applications   # scan without the UI
```

## Layout

| Path | Purpose |
|---|---|
| `src-tauri/src/platform/` | Everything specific to one operating system: volumes, folder reading, permissions |
| `src-tauri/src/scan.rs` | Parallel directory walk |
| `src-tauri/src/tree.rs` | In-memory file tree and chart layout |
| `src-tauri/src/protect.rs` | Paths that can never be trashed |
| `src-tauri/src/trash_bin.rs` | Moves reviewed items to the trash |
| `src/Review.tsx` | Review list and confirmation |
| `src/Sunburst.tsx` | Canvas chart |
| `src/palette.ts` | Colors and the outward fade |

## Good to know

- Sizes are allocated disk space, like `du`. Hard links count once. APFS clones
  count in full each time, so totals can exceed what is really used.
- Files stored only in iCloud count as what they occupy locally, and scanning does not
  download them.
- Finder's "Put Back" is not available for items Stana moved to the Trash. Drag them
  out instead.
- On Windows, sizes come from the folder listing, which can be off for compressed files
  and for files that are being written.
- Without Full Disk Access, macOS hides some folders. The app says how many.
