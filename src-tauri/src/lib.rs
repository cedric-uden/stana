pub mod cleanup;
pub mod platform;
mod protect;
pub mod scan;
pub mod search;
mod trash_bin;
pub mod tree;

use cleanup::Group;
use platform::{Preview, Volume};
use scan::Progress;
use search::{Match, Matches};
use serde::Serialize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};
use tauri::{State, async_runtime::spawn_blocking, ipc::Channel};
use trash_bin::{Request, TrashReport};
use tree::{Tree, View};

const RINGS: u8 = 6;
/// About half a degree, the thinnest arc still worth drawing.
const MIN_SHARE: f64 = 0.0015;

#[derive(Default)]
struct AppState {
    /// Cancel flag of the most recent scan.
    cancel: Mutex<Arc<AtomicBool>>,
    tree: Arc<RwLock<Option<Tree>>>,
}

const NO_SCAN: &str = "Nothing has been scanned yet";

impl AppState {
    fn read<T>(&self, query: impl FnOnce(&Tree) -> Option<T>) -> Result<T, String> {
        let tree = self.tree.read().unwrap();
        query(tree.as_ref().ok_or(NO_SCAN)?).ok_or_else(|| "This item is no longer there".into())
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
    *state.tree.write().unwrap() = None;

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
    let mut slot = state.tree.write().unwrap();
    if cancel.load(Relaxed) {
        return Ok(None);
    }
    let summary = Summary { size: outcome.tree.size(), unreadable: outcome.unreadable };
    *slot = Some(outcome.tree);
    Ok(Some(summary))
}

#[tauri::command]
fn cancel_scan(state: State<AppState>) {
    state.cancel.lock().unwrap().store(true, Relaxed);
}

#[tauri::command]
async fn get_view(id: u32, state: State<'_, AppState>) -> Result<View, String> {
    state.read(|tree| tree.view(id, RINGS, MIN_SHARE))
}

#[tauri::command]
async fn search(
    folder: u32,
    query: String,
    files_only: bool,
    state: State<'_, AppState>,
) -> Result<Matches, String> {
    state.read(|tree| search::search(tree, folder, &query, files_only))
}

/// `chart` is the folder the chart shows, for the colors.
#[tauri::command]
async fn suggest_cleanup(chart: u32, state: State<'_, AppState>) -> Result<Vec<Group>, String> {
    let home = std::env::home_dir();
    state.read(|tree| cleanup::suggest(tree, home.as_deref(), chart))
}

/// Details of any entry, such as one that only the chart shows.
#[tauri::command]
async fn get_item(id: u32, state: State<'_, AppState>) -> Result<Match, String> {
    state.read(|tree| {
        tree.path(id)?;
        search::locate(tree, id, tree::ROOT, tree::ROOT, &tree.sorted_children(tree::ROOT))
    })
}

#[tauri::command]
async fn copy_path(id: u32, state: State<'_, AppState>) -> Result<(), String> {
    let path = state.read(|tree| tree.path(id))?;
    arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.set_text(path.to_string_lossy()))
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn reveal(id: u32, state: State<'_, AppState>) -> Result<(), String> {
    let path = state.read(|tree| tree.path(id))?;
    tauri_plugin_opener::reveal_item_in_dir(path).map_err(|e| e.to_string())
}

/// Not async, because Quick Look only works on the main thread.
#[tauri::command]
fn quick_look(
    id: Option<u32>,
    action: Preview,
    window: tauri::WebviewWindow,
    state: State<AppState>,
) -> Result<bool, String> {
    let path = id.map(|id| state.read(|tree| tree.path(id))).transpose()?;
    platform::quick_look(&window, path, action)
}

/// Moves reviewed items to the trash. Nothing is ever deleted permanently here.
#[tauri::command]
async fn move_to_trash(items: Vec<Request>, state: State<'_, AppState>) -> Result<TrashReport, String> {
    let tree = state.tree.clone();
    spawn_blocking(move || {
        // Held throughout, so the ids cannot start to mean something else.
        let mut tree = tree.write().unwrap();
        Ok(trash_bin::move_to_trash(tree.as_mut().ok_or(NO_SCAN)?, &items))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_trash() -> Result<(), String> {
    platform::open_trash()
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
            search,
            suggest_cleanup,
            get_item,
            copy_path,
            reveal,
            quick_look,
            move_to_trash,
            open_trash,
            has_full_access,
            open_access_settings
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
