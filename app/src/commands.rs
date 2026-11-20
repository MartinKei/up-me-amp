//! Tauri commands for the phase 3 views. The UI reads the SQLite cache read-only.
//! Archive and unarchive call Amp, then a background sync refreshes the cache.
use crate::actions;
use rusqlite::Connection;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Builder, Emitter, Runtime, State};
use uma_core::{
    amp::Amp,
    db::{self, Thread},
    sync,
};

/// Everything the commands touch. Tests inject a fake `amp`, a fake `open`, and a
/// temp database; the app builds it from the environment.
#[derive(Clone, Debug)]
pub struct Config {
    pub db_path: PathBuf,
    pub amp: Amp,
    pub open_bin: PathBuf,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let mut amp = Amp::from_env()?;
        if !amp.bin.is_absolute()
            && let Some(found) = actions::find_bin("amp")
        {
            amp.bin = found;
        }
        #[allow(unused_mut)]
        let mut open_bin = PathBuf::from("/usr/bin/open");
        // Test seam only: the opt-in live test replaces `open`, so it never opens Amp.
        #[cfg(feature = "test-seam")]
        if let Some(p) = std::env::var_os("UMA_OPEN_BIN") {
            open_bin = PathBuf::from(p);
        }
        Ok(Self {
            db_path: db::db_path()?,
            amp,
            open_bin,
        })
    }
}

/// One background sync at a time. A request during a sync runs one more pass after it,
/// so an archive action never waits on a stale pass.
#[derive(Default)]
pub struct SyncState {
    running: AtomicBool,
    again: AtomicBool,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Link {
    pub from_id: String,
    pub to_id: String,
    pub kind: String,
    pub source: String,
}

#[derive(Debug, Serialize)]
pub struct Snapshot {
    pub threads: Vec<Thread>,
    pub links: Vec<Link>,
    pub db_path: String,
    pub error: Option<String>,
    pub syncing: bool,
}

/// Adds the commands and their state to a builder (the app and the tests use this).
pub fn register<R: Runtime>(builder: Builder<R>, config: Config) -> Builder<R> {
    builder
        .manage(config)
        .manage(Arc::new(SyncState::default()))
        .invoke_handler(tauri::generate_handler![
            snapshot,
            sync_now,
            open_in_amp,
            set_archived
        ])
}

/// Reads all threads and links. Never creates the database.
pub fn load_snapshot(path: &Path, syncing: bool) -> Snapshot {
    let mut snap = Snapshot {
        threads: Vec::new(),
        links: Vec::new(),
        db_path: path.display().to_string(),
        error: None,
        syncing,
    };
    let result = db::open_read_only(path).and_then(|conn| {
        snap.threads = db::list(&conn, None, None)?;
        snap.links = read_links(&conn).unwrap_or_default();
        Ok(())
    });
    if let Err(e) = result {
        snap.error = Some(format!("{e:#}"));
    }
    snap
}

fn read_links(conn: &Connection) -> rusqlite::Result<Vec<Link>> {
    let mut st =
        conn.prepare("SELECT from_id, to_id, kind, source FROM links ORDER BY created_at")?;
    st.query_map([], |r| {
        Ok(Link {
            from_id: r.get(0)?,
            to_id: r.get(1)?,
            kind: r.get(2)?,
            source: r.get(3)?,
        })
    })?
    .collect()
}

fn cached_thread(config: &Config, id: &str) -> Result<Thread, String> {
    if !actions::valid_thread_id(id) {
        return Err(format!("invalid thread ID: {id}"));
    }
    let conn = db::open_read_only(&config.db_path).map_err(|e| format!("{e:#}"))?;
    db::get(&conn, id)
        .map_err(|e| format!("{e:#}"))?
        .ok_or_else(|| format!("thread {id} is not in the cache"))
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("{e:#}"))
}

fn run_sync(config: &Config) -> anyhow::Result<String> {
    let mut conn = db::open_writable(&config.db_path)?;
    let r = sync::sync(&mut conn, &config.amp)?;
    Ok(format!("synced {} threads, {} changes", r.total, r.events))
}

/// Starts a background sync and emits `sync-finished` after each pass.
fn start_sync<R: Runtime>(app: AppHandle<R>, config: Config, state: Arc<SyncState>) {
    state.again.store(true, Ordering::SeqCst);
    if state.running.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = app.emit("sync-started", ());
    std::thread::spawn(move || {
        loop {
            state.again.store(false, Ordering::SeqCst);
            let payload = match run_sync(&config) {
                Ok(m) => serde_json::json!({ "ok": true, "message": m }),
                Err(e) => serde_json::json!({ "ok": false, "message": format!("{e:#}") }),
            };
            state.running.store(false, Ordering::SeqCst);
            let _ = app.emit("sync-finished", payload);
            if !state.again.load(Ordering::SeqCst) || state.running.swap(true, Ordering::SeqCst) {
                break;
            }
        }
    });
}

#[tauri::command]
pub async fn snapshot(
    config: State<'_, Config>,
    state: State<'_, Arc<SyncState>>,
) -> Result<Snapshot, String> {
    let path = config.db_path.clone();
    let syncing = state.running.load(Ordering::SeqCst);
    blocking(move || Ok(load_snapshot(&path, syncing))).await
}

#[tauri::command]
pub fn sync_now<R: Runtime>(
    app: AppHandle<R>,
    config: State<'_, Config>,
    state: State<'_, Arc<SyncState>>,
) {
    start_sync(app, config.inner().clone(), state.inner().clone());
}

#[tauri::command]
pub async fn open_in_amp(config: State<'_, Config>, id: String) -> Result<(), String> {
    cached_thread(&config, &id)?;
    let open_bin = config.open_bin.clone();
    blocking(move || actions::open_in_amp(&open_bin, &id)).await
}

#[tauri::command]
pub async fn set_archived<R: Runtime>(
    app: AppHandle<R>,
    config: State<'_, Config>,
    state: State<'_, Arc<SyncState>>,
    id: String,
    archived: bool,
) -> Result<(), String> {
    cached_thread(&config, &id)?;
    let (bin, timeout) = (config.amp.bin.clone(), config.amp.timeout);
    blocking(move || actions::set_archived(&bin, &id, archived, timeout)).await?;
    start_sync(app, config.inner().clone(), state.inner().clone());
    Ok(())
}
