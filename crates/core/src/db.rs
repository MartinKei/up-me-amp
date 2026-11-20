use anyhow::{Result, bail};
use rusqlite::{Connection, OpenFlags, Row};
use serde::Serialize;
use std::path::{Path, PathBuf};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS threads (
  id               TEXT PRIMARY KEY,
  title            TEXT NOT NULL,
  cwd              TEXT,
  archived         INTEGER NOT NULL DEFAULT 0,
  agent_state      TEXT,
  waiting_on_input INTEGER NOT NULL DEFAULT 0,
  status_text      TEXT,
  parent_id        TEXT,
  message_count    INTEGER NOT NULL DEFAULT 0,
  updated_at       TEXT NOT NULL,
  synced_at        TEXT NOT NULL,
  creator_user_id  TEXT,
  creator_checked  INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS links (
  from_id    TEXT NOT NULL,
  to_id      TEXT NOT NULL,
  kind       TEXT NOT NULL,
  source     TEXT NOT NULL,
  created_at TEXT NOT NULL,
  PRIMARY KEY (from_id, to_id, kind)
);
CREATE TABLE IF NOT EXISTS events (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  thread_id TEXT NOT NULL,
  field     TEXT NOT NULL,
  old       TEXT,
  new       TEXT,
  at        TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS events_at ON events (at);
";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Thread {
    pub id: String,
    pub title: String,
    pub cwd: Option<String>,
    pub archived: bool,
    pub agent_state: Option<String>,
    pub waiting_on_input: bool,
    pub status_text: Option<String>,
    pub parent_id: Option<String>,
    pub message_count: i64,
    pub updated_at: String,
    /// The Amp user who created the thread (`creatorUserID` from the export).
    pub creator_user_id: Option<String>,
    /// False only for a row from a cache before the creator column: its creator was
    /// never read. Internal to the sync, not shown to readers.
    #[serde(skip)]
    pub creator_checked: bool,
}

/// `UMA_DB` overrides the default path.
pub fn db_path() -> Result<PathBuf> {
    if let Ok(p) = std::env::var("UMA_DB") {
        return Ok(PathBuf::from(p));
    }
    let Ok(home) = std::env::var("HOME") else {
        bail!("HOME is not set")
    };
    Ok(PathBuf::from(home).join("Library/Application Support/up-me-amp/up-me-amp.db"))
}

/// Writer connection for `uma sync`. Creates the directory, the file, and the schema.
pub fn open_writable(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.execute_batch(SCHEMA)?;
    migrate(&conn)?;
    Ok(conn)
}

/// Adds columns that a cache from an earlier version does not have yet. Old rows get
/// `creator_checked = 0`, so the next sync exports them once to read their creator.
fn migrate(conn: &Connection) -> Result<()> {
    for (column, ddl) in [
        (
            "creator_user_id",
            "ALTER TABLE threads ADD COLUMN creator_user_id TEXT",
        ),
        (
            "creator_checked",
            "ALTER TABLE threads ADD COLUMN creator_checked INTEGER NOT NULL DEFAULT 0",
        ),
    ] {
        let present: bool = conn.query_row(
            "SELECT count(*) > 0 FROM pragma_table_info('threads') WHERE name = ?1",
            [column],
            |r| r.get(0),
        )?;
        if !present {
            conn.execute_batch(ddl)?;
        }
    }
    Ok(())
}

/// Reader connection for `uma ls` and `uma get`. Never creates a file or the schema.
pub fn open_read_only(path: &Path) -> Result<Connection> {
    if !path.is_file() {
        bail!("no database at {}: run `uma sync` first", path.display());
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(conn)
}

fn from_row(r: &Row) -> rusqlite::Result<Thread> {
    Ok(Thread {
        id: r.get("id")?,
        title: r.get("title")?,
        cwd: r.get("cwd")?,
        archived: r.get("archived")?,
        agent_state: r.get("agent_state")?,
        waiting_on_input: r.get("waiting_on_input")?,
        status_text: r.get("status_text")?,
        parent_id: r.get("parent_id")?,
        message_count: r.get("message_count")?,
        updated_at: r.get("updated_at")?,
        // A reader can open a cache from an earlier version before the writer migrated it.
        creator_user_id: r.get("creator_user_id").unwrap_or(None),
        creator_checked: r.get("creator_checked").unwrap_or(false),
    })
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<Thread>> {
    let mut st = conn.prepare("SELECT * FROM threads WHERE id = ?1")?;
    let mut rows = st.query_map([id], from_row)?;
    Ok(rows.next().transpose()?)
}

pub fn list(conn: &Connection, archived: Option<bool>, state: Option<&str>) -> Result<Vec<Thread>> {
    let mut st = conn.prepare(
        "SELECT * FROM threads
         WHERE (?1 IS NULL OR archived = ?1) AND (?2 IS NULL OR agent_state = ?2)
         ORDER BY updated_at DESC, id",
    )?;
    let rows = st.query_map(rusqlite::params![archived, state], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn upsert(conn: &Connection, t: &Thread, now: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO threads (id, title, cwd, archived, agent_state, waiting_on_input,
                              status_text, parent_id, message_count, updated_at, synced_at,
                              creator_user_id, creator_checked)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 1)
         ON CONFLICT (id) DO UPDATE SET
           title = excluded.title, cwd = excluded.cwd, archived = excluded.archived,
           agent_state = excluded.agent_state, waiting_on_input = excluded.waiting_on_input,
           status_text = excluded.status_text, parent_id = excluded.parent_id,
           message_count = excluded.message_count, updated_at = excluded.updated_at,
           synced_at = excluded.synced_at, creator_user_id = excluded.creator_user_id,
           creator_checked = 1",
        rusqlite::params![
            t.id,
            t.title,
            t.cwd,
            t.archived,
            t.agent_state,
            t.waiting_on_input,
            t.status_text,
            t.parent_id,
            t.message_count,
            t.updated_at,
            now,
            t.creator_user_id
        ],
    )?;
    Ok(())
}

pub fn add_event(
    conn: &Connection,
    id: &str,
    field: &str,
    old: Option<&str>,
    new: Option<&str>,
    now: &str,
) -> Result<()> {
    conn.execute(
        "INSERT INTO events (thread_id, field, old, new, at) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![id, field, old, new, now],
    )?;
    Ok(())
}
