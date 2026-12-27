pub mod cleanup;
pub mod platform;
mod protect;
mod saved;
pub mod scan;
pub mod search;
mod trash_bin;
pub mod tree;

use cleanup::Group;
use platform::{Preview, Volume};
use saved::{Info, Scan};
use scan::Progress;
use search::{Match, Matches};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State, async_runtime::spawn_blocking, ipc::Channel};
use trash_bin::{Request, TrashReport};
use tree::{Tree, View};

const RINGS: u8 = 6;
/// About half a degree, the thinnest arc still worth drawing.
const MIN_SHARE: f64 = 0.0015;

/// In the cache folder, because it can be made again and does not belong in backups.
const SAVED: &str = "last-scan";

#[derive(Default)]
struct AppState {
    /// Cancel flag of the most recent scan.
    cancel: Mutex<Arc<AtomicBool>>,
    scan: Arc<RwLock<Option<Scan>>>,
    /// Held while the scan is written to its file.
    saving: Arc<Mutex<()>>,
}

const NO_SCAN: &str = "Nothing has been scanned yet";

impl AppState {
    fn read<T>(&self, query: impl FnOnce(&Tree) -> Option<T>) -> Result<T, String> {
        let scan = self.scan.read().unwrap();
        query(&scan.as_ref().ok_or(NO_SCAN)?.tree).ok_or_else(|| "This item is no longer there".into())
    }

    /// Saves the scan in the background. Failing only means that Stana opens without it.
    fn save(&self, app: &AppHandle) {
        let (scan, saving) = (self.scan.clone(), self.saving.clone());
        let Ok(folder) = app.path().app_cache_dir() else { return };
        spawn_blocking(move || {
            let _one_at_a_time = saving.lock().unwrap();
            let data = scan.read().unwrap().as_ref().and_then(saved::encode);
            if let Some(Err(e)) = data.map(|data| saved::write(&folder.join(SAVED), &data)) {
                eprintln!("could not save the scan: {e}");
            }
        });
    }
}

#[tauri::command]
async fn list_volumes() -> Result<Vec<Volume>, String> {
    spawn_blocking(platform::list_volumes).await.map_err(|e| e.to_string())?
}

/// Resolves to `null` when the scan is cancelled.
#[tauri::command]
async fn start_scan(
    volume: Volume,
    on_progress: Channel<Progress>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<Info>, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    std::mem::replace(&mut *state.cancel.lock().unwrap(), cancel.clone()).store(true, Relaxed);
    *state.scan.write().unwrap() = None;

    let flag = cancel.clone();
    let (path, name) = (volume.mount.clone(), volume.name.clone());
    let outcome = spawn_blocking(move || {
        scan::scan(Path::new(&path), &name, &flag, |p| {
            // Fails only when the window is gone.
            let _ = on_progress.send(p);
        })
    })
    .await
    .map_err(|e| e.to_string())??;

    let Some(outcome) = outcome else { return Ok(None) };
    let scanned_at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64);
    let info = Info { volume, size: outcome.tree.size(), unreadable: outcome.unreadable, scanned_at };
    {
        let mut slot = state.scan.write().unwrap();
        if cancel.load(Relaxed) {
            return Ok(None);
        }
        *slot = Some(Scan { info: info.clone(), tree: outcome.tree });
    }
    state.save(&app);
    Ok(Some(info))
}

/// Brings back the last scan, unless its disk is not connected.
#[tauri::command]
async fn restore_scan(app: AppHandle, state: State<'_, AppState>) -> Result<Option<Info>, String> {
    let slot = state.scan.clone();
    let folder = app.path().app_cache_dir().map_err(|e| e.to_string())?;
    spawn_blocking(move || {
        // Still there when only the page was loaded again.
        if let Some(scan) = &*slot.read().unwrap() {
            return Ok(Some(scan.info.clone()));
        }
        let Some(scan) = saved::read(&folder.join(SAVED)) else { return Ok(None) };
        // Disk ids change between restarts, so they say nothing here.
        let known = &scan.info.volume;
        let same = |v: &Volume| (&v.mount, &v.name, v.total) == (&known.mount, &known.name, known.total);
        if !platform::list_volumes()?.iter().any(same) {
            return Ok(None);
        }
        let info = scan.info.clone();
        *slot.write().unwrap() = Some(scan);
        Ok(Some(info))
    })
    .await
    .map_err(|e| e.to_string())?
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
async fn move_to_trash(
    items: Vec<Request>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<TrashReport, String> {
    let scan = state.scan.clone();
    let report = spawn_blocking(move || {
        // Held throughout, so the ids cannot start to mean something else.
        let mut scan = scan.write().unwrap();
        Ok::<_, String>(trash_bin::move_to_trash(&mut scan.as_mut().ok_or(NO_SCAN)?.tree, &items))
    })
    .await
    .map_err(|e| e.to_string())??;
    if !report.trashed.is_empty() {
        state.save(&app);
    }
    Ok(report)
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
            restore_scan,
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
