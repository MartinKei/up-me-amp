//! Tauri commands. The UI reads the SQLite cache read-only. Archive and unarchive call
//! Amp, then a background sync refreshes the cache. Fork and Spawn from thread (phase 4)
//! write only through the sync writer.
use crate::actions;
use rusqlite::Connection;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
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
    /// Upper bound for one agent turn (Fork first turn, Spawn parent turn).
    pub turn_timeout: std::time::Duration,
    /// The herdr CLI, if installed.
    pub herdr_bin: Option<PathBuf>,
    /// The git CLI: decides whether a thread folder is in a Git checkout, and its HEAD.
    pub git_bin: PathBuf,
    /// A named herdr session (`herdr --session <name>`); None = the default session.
    pub herdr_session: Option<String>,
    /// The terminal app for `open -a <app> <folder>` when herdr does not run.
    pub terminal_app: String,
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
            turn_timeout: std::time::Duration::from_secs(600),
            herdr_bin: actions::find_bin("herdr"),
            git_bin: actions::find_bin("git").unwrap_or_else(|| PathBuf::from("/usr/bin/git")),
            herdr_session: None,
            terminal_app: std::env::var("UMA_TERMINAL_APP")
                .ok()
                .filter(|a| !a.trim().is_empty())
                .unwrap_or_else(|| "Terminal".into()),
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
    /// The current Amp user ID for the Mine/All filter; null when unknown.
    pub me: Option<String>,
}

/// The current Amp user, looked up once. A failed lookup is tried again after 60 s.
#[derive(Default)]
pub struct CurrentUser(Mutex<Option<(Option<String>, Instant)>>);

impl CurrentUser {
    fn get(&self, config: &Config) -> Option<String> {
        let mut cached = self.0.lock().expect("current user");
        if let Some((me, at)) = cached.as_ref()
            && (me.is_some() || at.elapsed() < Duration::from_secs(60))
        {
            return me.clone();
        }
        let me = actions::current_user(&config.amp.bin, config.amp.timeout);
        *cached = Some((me.clone(), Instant::now()));
        me
    }
}

/// Adds the commands and their state to a builder (the app and the tests use this).
pub fn register<R: Runtime>(builder: Builder<R>, config: Config) -> Builder<R> {
    builder
        .manage(config)
        .manage(Arc::new(SyncState::default()))
        .manage(Arc::new(ForkMemory::default()))
        .manage(Arc::new(SpawnMemory::default()))
        .manage(Arc::new(CurrentUser::default()))
        .manage(Arc::new(TerminalMemory::default()))
        .invoke_handler(tauri::generate_handler![
            snapshot,
            sync_now,
            open_in_amp,
            set_archived,
            fork,
            spawn_from,
            open_terminal,
            herdr_match,
            find_in_herdr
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
        me: None,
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
    user: State<'_, Arc<CurrentUser>>,
) -> Result<Snapshot, String> {
    let cfg = config.inner().clone();
    let user = user.inner().clone();
    let syncing = state.running.load(Ordering::SeqCst);
    blocking(move || {
        let mut snap = load_snapshot(&cfg.db_path, syncing);
        snap.me = user.get(&cfg);
        Ok(snap)
    })
    .await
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

/// Runs `f` as the only database writer of this app. It waits for a running background
/// sync (bounded), holds the writer flag, and starts a sync that was requested meanwhile.
fn exclusive_writer<R: Runtime, T>(
    app: &AppHandle<R>,
    config: &Config,
    state: &Arc<SyncState>,
    f: impl FnOnce() -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let deadline = Instant::now() + Duration::from_secs(300);
    while state.running.swap(true, Ordering::SeqCst) {
        if Instant::now() > deadline {
            anyhow::bail!("the database writer stayed busy for 300 s");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let result = f();
    state.running.store(false, Ordering::SeqCst);
    if state.again.swap(false, Ordering::SeqCst) {
        start_sync(app.clone(), config.clone(), state.clone());
    }
    result
}

const OUTPUT_LIMIT: usize = 4000;

fn tail(text: &str) -> String {
    let t = text.trim();
    match t.char_indices().rev().nth(OUTPUT_LIMIT) {
        Some((i, _)) => format!("…{}", &t[i..]),
        None => t.to_string(),
    }
}

/// Forks by (parent, task). The child ID is kept when the link or the first turn
/// fails, so the same fork again reuses the child instead of creating a duplicate.
#[derive(Default)]
pub struct ForkMemory(Mutex<HashMap<(String, String), ForkEntry>>);

#[derive(Clone)]
struct ForkEntry {
    child: Option<String>,
    in_flight: bool,
}

#[derive(Debug, Serialize)]
pub struct ForkResult {
    pub child_id: String,
    pub link_recorded: bool,
    pub link_error: Option<String>,
    pub reused: bool,
    pub first_turn_ok: bool,
    pub first_turn_error: Option<String>,
    pub first_turn_output: Option<String>,
}

/// Fork: a new, independent Amp thread whose first turn gets the parent URL and the
/// task. One local fork link is recorded through the sync writer before the turn runs.
#[tauri::command]
pub async fn fork<R: Runtime>(
    app: AppHandle<R>,
    config: State<'_, Config>,
    state: State<'_, Arc<SyncState>>,
    forks: State<'_, Arc<ForkMemory>>,
    id: String,
    task: String,
) -> Result<ForkResult, String> {
    let parent = cached_thread(&config, &id)?;
    let task = task.trim().to_string();
    if task.is_empty() {
        return Err("describe the task for the fork".into());
    }
    let key = (parent.id.clone(), task.clone());
    let reuse = {
        let mut map = forks.0.lock().expect("fork memory");
        match map.get_mut(&key) {
            Some(e) if e.in_flight => {
                let child = e
                    .child
                    .as_ref()
                    .map(|c| format!(" in {c}"))
                    .unwrap_or_default();
                return Err(format!("a fork for this task is already running{child}"));
            }
            Some(e) => {
                e.in_flight = true;
                e.child.clone()
            }
            None => {
                map.insert(
                    key.clone(),
                    ForkEntry {
                        child: None,
                        in_flight: true,
                    },
                );
                None
            }
        }
    };
    let (cfg, st, mem, handle) = (
        config.inner().clone(),
        state.inner().clone(),
        forks.inner().clone(),
        app.clone(),
    );
    let job_key = key.clone();
    let result = blocking(move || {
        let reused = reuse.is_some();
        let child = match reuse {
            Some(c) => c,
            None => actions::new_thread(&cfg.amp.bin, cfg.amp.timeout)?,
        };
        // Keep the child before anything else can fail: a retry reuses it.
        mem.0.lock().expect("fork memory").insert(
            job_key.clone(),
            ForkEntry {
                child: Some(child.clone()),
                in_flight: true,
            },
        );
        let link = exclusive_writer(&handle, &cfg, &st, || {
            let mut conn = db::open_writable(&cfg.db_path)?;
            sync::record_link(&mut conn, &parent.id, &child, "fork", "local")
        });
        let turn = actions::agent_turn(
            &cfg.amp.bin,
            &child,
            &actions::fork_prompt(&parent.id, &task),
            actions::existing_dir(parent.cwd.as_deref()),
            cfg.turn_timeout,
        );
        Ok(ForkResult {
            child_id: child,
            link_recorded: link.is_ok(),
            link_error: link.err().map(|e| format!("{e:#}")),
            reused,
            first_turn_ok: turn.is_ok(),
            first_turn_output: turn.as_ref().ok().map(|o| tail(o)),
            first_turn_error: turn.err().map(|e| format!("{e:#}")),
        })
    })
    .await;
    {
        let mut map = forks.0.lock().expect("fork memory");
        match &result {
            // Full success: a later fork with the same task is a new, intended fork.
            Ok(r) if r.link_recorded && r.first_turn_ok => {
                map.remove(&key);
            }
            Ok(r) => {
                map.insert(
                    key,
                    ForkEntry {
                        child: Some(r.child_id.clone()),
                        in_flight: false,
                    },
                );
            }
            // No child was created (or it is unknown): no reuse entry.
            Err(_) => match map.get_mut(&key) {
                Some(e) if e.child.is_some() => e.in_flight = false,
                _ => {
                    map.remove(&key);
                }
            },
        }
    }
    start_sync(app, config.inner().clone(), state.inner().clone());
    result
}

/// One spawn per parent at a time.
#[derive(Default)]
pub struct SpawnMemory(Mutex<HashSet<String>>);

#[derive(Debug, Serialize)]
pub struct SpawnResult {
    /// New threads whose Amp-recorded parent is the spawning thread. Never fabricated.
    pub children: Vec<String>,
    pub first_turn_ok: bool,
    pub first_turn_error: Option<String>,
    pub first_turn_output: Option<String>,
}

/// Spawn from thread: the idle parent gets a turn that asks it to create the child, so
/// Amp records the relation. The idle state is checked fresh from Amp, not the cache.
#[tauri::command]
pub async fn spawn_from<R: Runtime>(
    app: AppHandle<R>,
    config: State<'_, Config>,
    state: State<'_, Arc<SyncState>>,
    spawns: State<'_, Arc<SpawnMemory>>,
    id: String,
    task: String,
) -> Result<SpawnResult, String> {
    let parent = cached_thread(&config, &id)?;
    let task = task.trim().to_string();
    if task.is_empty() {
        return Err("describe the task for the new thread".into());
    }
    if !spawns
        .0
        .lock()
        .expect("spawn memory")
        .insert(parent.id.clone())
    {
        return Err("a spawn from this thread is already running".into());
    }
    let (cfg, st, handle) = (config.inner().clone(), state.inner().clone(), app.clone());
    let parent_id = parent.id.clone();
    let result = blocking(move || {
        let fresh = cfg.amp.details(&parent.id)?;
        if fresh.agent_state.as_deref() != Some("idle") {
            anyhow::bail!(
                "the thread must be idle; Amp reports {}",
                fresh.agent_state.as_deref().unwrap_or("no state")
            );
        }
        let before: HashSet<String> = cfg.amp.list(true)?.into_iter().map(|t| t.id).collect();
        let turn = actions::agent_turn(
            &cfg.amp.bin,
            &parent.id,
            &actions::spawn_prompt(&task),
            actions::existing_dir(parent.cwd.as_deref()),
            cfg.turn_timeout,
        );
        exclusive_writer(&handle, &cfg, &st, || {
            let mut conn = db::open_writable(&cfg.db_path)?;
            sync::sync(&mut conn, &cfg.amp)
        })?;
        let conn = db::open_read_only(&cfg.db_path)?;
        let children = db::list(&conn, None, None)?
            .into_iter()
            .filter(|t| {
                t.parent_id.as_deref() == Some(parent.id.as_str()) && !before.contains(&t.id)
            })
            .map(|t| t.id)
            .collect();
        Ok(SpawnResult {
            children,
            first_turn_ok: turn.is_ok(),
            first_turn_output: turn.as_ref().ok().map(|o| tail(o)),
            first_turn_error: turn.err().map(|e| format!("{e:#}")),
        })
    })
    .await;
    spawns.0.lock().expect("spawn memory").remove(&parent_id);
    let _ = app.emit(
        "sync-finished",
        serde_json::json!({ "ok": true, "message": "spawn synced" }),
    );
    result
}

/// One open request per thread folder at a time (repeat and concurrent requests reuse).
#[derive(Default)]
pub struct TerminalMemory {
    locks: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
}

#[derive(Debug, Serialize)]
pub struct TerminalResult {
    /// terminal | focus | open_worktree | create_worktree
    pub route: &'static str,
    pub workspace_id: Option<String>,
    /// The worktree that herdr shows (for create_worktree: the new managed worktree).
    pub path: Option<String>,
}

fn route(route: &'static str, workspace_id: Option<String>, path: Option<&Path>) -> TerminalResult {
    TerminalResult {
        route,
        workspace_id,
        path: path.map(|p| p.display().to_string()),
    }
}

// ---- Find in Herdr ----

/// The live panes for `id`: the server runs and is compatible, then `agent list`.
fn herdr_panes(cfg: &Config, id: &str) -> anyhow::Result<(PathBuf, Vec<actions::HerdrPane>)> {
    use anyhow::Context;
    let bin = cfg.herdr_bin.clone().context("herdr is not installed")?;
    let session = cfg.herdr_session.as_deref();
    anyhow::ensure!(
        actions::herdr_healthy(&bin, session),
        "the herdr server does not run or is not compatible"
    );
    let panes = actions::herdr_amp_panes(&bin, session, id)?;
    Ok((bin, panes))
}

/// Whether a live local Herdr pane shows exactly this thread now (for the menu). Every
/// failure is "no".
#[tauri::command]
pub async fn herdr_match(config: State<'_, Config>, id: String) -> Result<bool, String> {
    if !actions::valid_thread_id(&id) {
        return Ok(false);
    }
    let cfg = config.inner().clone();
    blocking(move || Ok(herdr_panes(&cfg, &id).is_ok_and(|(_, panes)| !panes.is_empty()))).await
}

#[derive(Serialize)]
pub struct FindResult {
    pub pane_id: String,
}

/// Find in Herdr: checks again at the click, then focuses the matching pane (the focused
/// match first, then the lowest pane ID). It never creates a pane or sends input.
#[tauri::command]
pub async fn find_in_herdr(config: State<'_, Config>, id: String) -> Result<FindResult, String> {
    cached_thread(&config, &id)?;
    let cfg = config.inner().clone();
    blocking(move || {
        let (bin, panes) = herdr_panes(&cfg, &id)?;
        let pane = panes
            .into_iter()
            .next()
            .ok_or_else(|| anyhow::anyhow!("no live Herdr pane shows this thread now"))?;
        actions::herdr_focus_agent(&bin, cfg.herdr_session.as_deref(), &pane.pane_id)?;
        Ok(FindResult {
            pane_id: pane.pane_id,
        })
    })
    .await
}

/// Opens the thread folder.
/// - herdr missing or not healthy, or a folder outside Git: the configured terminal app.
/// - The folder is exactly a registered worktree root: focus its workspace, else open it
///   from the source checkout.
/// - A Git subfolder without an exact worktree: reuse or create the managed worktree
///   `<source parent>/<source name>-uma-worktrees/<thread ID>` on branch `uma/<thread ID>`
///   from the HEAD commit at the thread folder. It contains committed files only; herdr may
///   also open the parent repository workspace. An existing path is never overwritten, and
///   no worktree is ever removed.
/// - herdr list or parse errors fail safely (nothing opens).
#[tauri::command]
pub async fn open_terminal(
    config: State<'_, Config>,
    memory: State<'_, Arc<TerminalMemory>>,
    id: String,
) -> Result<TerminalResult, String> {
    let thread = cached_thread(&config, &id)?;
    let cwd = thread.cwd.ok_or("the thread has no local folder")?;
    let dir = Path::new(&cwd)
        .canonicalize()
        .ok()
        .filter(|p| p.is_dir())
        .ok_or_else(|| format!("the thread folder does not exist: {cwd}"))?;
    let cfg = config.inner().clone();
    let memory = memory.inner().clone();
    let thread_id = thread.id;
    blocking(move || {
        let lock = memory
            .locks
            .lock()
            .expect("terminal locks")
            .entry(dir.clone())
            .or_default()
            .clone();
        let _serial = lock.lock().expect("folder lock");
        let text = dir
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("the thread folder is not valid UTF-8"))?;
        let session = cfg.herdr_session.as_deref();
        let terminal = || -> anyhow::Result<TerminalResult> {
            actions::open_terminal_app(&cfg.open_bin, &cfg.terminal_app, text)?;
            Ok(route("terminal", None, None))
        };
        let Some(bin) = cfg
            .herdr_bin
            .as_deref()
            .filter(|bin| actions::herdr_healthy(bin, session))
        else {
            return terminal();
        };
        if !actions::in_git_checkout(&cfg.git_bin, text)? {
            return terminal();
        }
        let list = actions::herdr_worktrees(bin, session, text)?;
        let source = list
            .source
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("source checkout is not valid UTF-8"))?;
        let show = |entry: &actions::WorktreeEntry| -> anyhow::Result<TerminalResult> {
            let path = entry
                .path
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("worktree path is not valid UTF-8"))?;
            match &entry.open_workspace {
                Some(ws) => {
                    actions::herdr_focus(bin, session, ws)?;
                    Ok(route("focus", Some(ws.clone()), Some(&entry.path)))
                }
                None => {
                    actions::herdr_open_worktree(bin, session, source, path)?;
                    Ok(route("open_worktree", None, Some(&entry.path)))
                }
            }
        };
        if let Some(entry) = list.entries.iter().find(|e| e.path == dir) {
            return show(entry);
        }
        let managed = actions::managed_worktree_path(&list.source, &thread_id)
            .ok_or_else(|| anyhow::anyhow!("cannot derive the managed worktree path"))?;
        if let Some(entry) = list.entries.iter().find(|e| e.path == managed) {
            return show(entry);
        }
        // Never follow links on the create path: a symlinked parent could redirect the
        // worktree into an unrelated checkout, and exists() misses a dangling link.
        let parent = managed
            .parent()
            .ok_or_else(|| anyhow::anyhow!("managed path has no parent"))?;
        if let Ok(meta) = std::fs::symlink_metadata(parent)
            && (meta.file_type().is_symlink() || !meta.is_dir())
        {
            anyhow::bail!(
                "{} is not a plain folder (a symlink or a file); no worktree is created",
                parent.display()
            );
        }
        if std::fs::symlink_metadata(&managed).is_ok() {
            anyhow::bail!(
                "{} already exists and is not a registered worktree; it is not overwritten",
                managed.display()
            );
        }
        let head = actions::git_head(&cfg.git_bin, text)?;
        let target = managed
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("managed path is not valid UTF-8"))?;
        let ws = actions::herdr_create_worktree(
            bin,
            session,
            source,
            &format!("uma/{thread_id}"),
            &head,
            target,
        )?;
        Ok(route("create_worktree", ws, Some(&managed)))
    })
    .await
}
