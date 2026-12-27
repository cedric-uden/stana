# Stana

A storage analyzer for macOS and Windows. It scans a disk and draws it as a ring
chart: the disk in the center, one ring per folder level, each arc as wide as its
share of storage.

**Status:** macOS scanning and the chart work. Deleting files and the Windows
scanner are not built yet. Scanning never changes anything on disk.

## Develop

Needs Rust, Node, pnpm and the Xcode Command Line Tools.

```sh
pnpm install
pnpm tauri dev                                  # run the app
pnpm tauri build --bundles app                  # build Stana.app
cd src-tauri && cargo test                      # run the tests
cargo run --release --example scan -- /Applications   # scan without the UI
```

## Layout

| Path | Purpose |
|---|---|
| `src-tauri/src/platform/` | Everything specific to one operating system: volumes, folder reading, permissions |
| `src-tauri/src/scan.rs` | Parallel directory walk |
| `src-tauri/src/tree.rs` | In-memory file tree and chart layout |
| `src/Sunburst.tsx` | Canvas chart |
| `src/palette.ts` | Colors and the outward fade |

To add Windows, write `platform/windows.rs` with the same functions as `macos.rs`.

## Good to know

- Sizes are allocated disk space, like `du`. Hard links count once. APFS clones
  count in full each time, so totals can exceed what is really used.
- Files stored only in iCloud count as what they occupy locally, and scanning does not
  download them.
- Without Full Disk Access, macOS hides some folders. The app says how many.
