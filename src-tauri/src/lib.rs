pub mod platform;
pub mod scan;
pub mod tree;

use platform::Volume;
use scan::Progress;
use serde::Serialize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use tauri::{State, async_runtime::spawn_blocking, ipc::Channel};
use tree::{Tree, View};

const RINGS: u8 = 6;
/// About half a degree, the thinnest arc still worth drawing.
const MIN_SHARE: f64 = 0.0015;

#[derive(Default)]
struct AppState {
    /// Cancel flag of the most recent scan.
    cancel: Mutex<Arc<AtomicBool>>,
    tree: Mutex<Option<Arc<Tree>>>,
}

impl AppState {
    fn tree(&self) -> Result<Arc<Tree>, String> {
        self.tree.lock().unwrap().clone().ok_or_else(|| "Nothing has been scanned yet".into())
    }
}

#[derive(Serialize)]
struct Summary {
    size: u64,
    unreadable: u64,
}

#[tauri::command]
async fn list_volumes() -> Result<Vec<Volume>, String> {
    spawn_blocking(platform::list_volumes).await.map_err(|e| e.to_string())?
}

/// Resolves to `null` when the scan is cancelled.
#[tauri::command]
async fn start_scan(
    path: String,
    name: String,
    on_progress: Channel<Progress>,
    state: State<'_, AppState>,
) -> Result<Option<Summary>, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    std::mem::replace(&mut *state.cancel.lock().unwrap(), cancel.clone()).store(true, Relaxed);
    *state.tree.lock().unwrap() = None;

    let flag = cancel.clone();
    let outcome = spawn_blocking(move || {
        scan::scan(Path::new(&path), &name, &flag, |p| {
            // Fails only when the window is gone.
            let _ = on_progress.send(p);
        })
    })
    .await
    .map_err(|e| e.to_string())??;

    let Some(outcome) = outcome else { return Ok(None) };
    let mut slot = state.tree.lock().unwrap();
    if cancel.load(Relaxed) {
        return Ok(None);
    }
    let summary = Summary { size: outcome.tree.size(), unreadable: outcome.unreadable };
    *slot = Some(Arc::new(outcome.tree));
    Ok(Some(summary))
}

#[tauri::command]
fn cancel_scan(state: State<AppState>) {
    state.cancel.lock().unwrap().store(true, Relaxed);
}

#[tauri::command]
async fn get_view(id: u32, state: State<'_, AppState>) -> Result<View, String> {
    state.tree()?.view(id, RINGS, MIN_SHARE).ok_or_else(|| "Unknown item".into())
}

#[tauri::command]
async fn reveal(id: u32, state: State<'_, AppState>) -> Result<(), String> {
    let path = state.tree()?.path(id).ok_or("Unknown item")?;
    tauri_plugin_opener::reveal_item_in_dir(path).map_err(|e| e.to_string())
}

#[tauri::command]
fn has_full_access() -> bool {
    platform::has_full_access()
}

#[tauri::command]
fn open_access_settings() -> Result<(), String> {
    platform::open_access_settings()
}

pub fn run() {
    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            list_volumes,
            start_scan,
            cancel_scan,
            get_view,
            reveal,
            has_full_access,
            open_access_settings
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
