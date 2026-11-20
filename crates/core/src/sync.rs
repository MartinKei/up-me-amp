//! Polling sync from the `amp` CLI into SQLite. This is not a real-time stream:
//! a change is visible only after the next poll.
use crate::amp::{Amp, Details};
use crate::db::{self, Thread};
use anyhow::{Result, bail};
use rusqlite::{Connection, TransactionBehavior};
use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub total: usize,
    pub exported: usize,
    pub events: usize,
}

pub struct Event {
    pub thread: Thread,
    pub field: &'static str,
    pub old: Option<String>,
    pub new: Option<String>,
}

fn now_ms() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
        .to_string()
}

/// Which threads a pass exports. Both kinds read both lists; only the lists and the exports
/// decide the stored values.
#[derive(Clone, Copy)]
pub enum Pass<'a> {
    /// Every active thread (the default sync).
    Full,
    /// Only new threads, changed list metadata, archive transitions, never-read creators,
    /// and the hinted thread IDs (delta sync).
    Routine { hints: &'a HashSet<String> },
}

/// One sync pass. On any error, the transaction rolls back and the database stays unchanged.
pub fn sync(conn: &mut Connection, amp: &Amp) -> Result<Report> {
    run(conn, amp, Pass::Full, None)
}

/// One pass of the given kind; `on_event` runs for each change only after the commit.
pub fn sync_pass(
    conn: &mut Connection,
    amp: &Amp,
    pass: Pass,
    on_event: Option<&mut dyn FnMut(&Event)>,
) -> Result<Report> {
    run(conn, amp, pass, on_event)
}

/// Call `on_event` for each change only after the transaction commits.
pub fn sync_with_events(
    conn: &mut Connection,
    amp: &Amp,
    mut on_event: impl FnMut(&Event),
) -> Result<Report> {
    run(conn, amp, Pass::Full, Some(&mut on_event))
}

fn run(
    conn: &mut Connection,
    amp: &Amp,
    pass: Pass,
    on_event: Option<&mut dyn FnMut(&Event)>,
) -> Result<Report> {
    let mut events = Vec::new();
    // IMMEDIATE takes the write lock before the data collection, so two passes
    // cannot interleave and commit stale observations. WAL readers stay available.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let all = amp.list(true)?;
    let active: HashSet<String> = amp.list(false)?.into_iter().map(|t| t.id).collect();
    let all_ids: HashSet<&str> = all.iter().map(|t| t.id.as_str()).collect();
    if let Some(id) = active.iter().find(|id| !all_ids.contains(id.as_str())) {
        bail!(
            "active thread {id} is missing from the list with --include-archived; no changes written"
        );
    }

    let now = now_ms();
    let mut report = Report {
        total: all.len(),
        ..Default::default()
    };
    for item in all {
        let archived = !active.contains(&item.id);
        let old = db::get(&tx, &item.id)?;
        // `updated` is not a state revision: export every active thread on each pass.
        // Export an archived thread only on first sight, changed `updated`, archive
        // transition, or a creator that was never read (a row from an older cache).
        let cwd = item.tree.as_deref().and_then(crate::amp::tree_to_cwd);
        let export = match (&old, pass) {
            (None, _) => true,
            (Some(o), Pass::Full) => {
                !archived || o.updated_at != item.updated || !o.archived || !o.creator_checked
            }
            (Some(o), Pass::Routine { hints }) => {
                o.archived != archived
                    || !o.creator_checked
                    || o.updated_at != item.updated
                    || o.title != item.title.as_deref().unwrap_or_default()
                    || o.message_count != item.message_count
                    || o.cwd != cwd
                    || hints.contains(&item.id)
            }
        };
        let details = match (&old, export) {
            (_, true) => {
                report.exported += 1;
                amp.details(&item.id)?
            }
            (Some(o), false) => Details {
                agent_state: o.agent_state.clone(),
                waiting_on_input: o.waiting_on_input,
                status_text: o.status_text.clone(),
                parent_id: o.parent_id.clone(),
                creator_user_id: o.creator_user_id.clone(),
            },
            (None, false) => unreachable!(),
        };
        let new = Thread {
            cwd,
            id: item.id,
            // No title yet: store an empty title; the UI shows the thread ID instead.
            title: item.title.unwrap_or_default(),
            archived,
            agent_state: details.agent_state,
            waiting_on_input: details.waiting_on_input,
            status_text: details.status_text,
            parent_id: details.parent_id,
            message_count: item.message_count,
            updated_at: item.updated,
            creator_user_id: details.creator_user_id,
            creator_checked: true,
        };
        if let Some(o) = &old {
            let changes = [
                (
                    "agent_state",
                    o.agent_state.clone(),
                    new.agent_state.clone(),
                ),
                (
                    "archived",
                    Some(o.archived.to_string()),
                    Some(new.archived.to_string()),
                ),
                (
                    "waiting_on_input",
                    Some(o.waiting_on_input.to_string()),
                    Some(new.waiting_on_input.to_string()),
                ),
            ];
            for (field, a, b) in changes {
                if a != b {
                    db::add_event(&tx, &new.id, field, a.as_deref(), b.as_deref(), &now)?;
                    report.events += 1;
                    if on_event.is_some() {
                        events.push(Event {
                            thread: new.clone(),
                            field,
                            old: a,
                            new: b,
                        });
                    }
                }
            }
        }
        db::upsert(&tx, &new, &now)?;
    }
    // Rows that Amp did not return stay unchanged. The sync never deletes rows.
    tx.commit()?;
    if let Some(dispatch) = on_event {
        for event in &events {
            dispatch(event);
        }
    }
    Ok(report)
}

/// Records one local link through the sync writer: the same IMMEDIATE transaction
/// lock as a sync pass, so it never interleaves with one. A repeated link is ignored.
/// Returns true when the link is new.
pub fn record_link(
    conn: &mut Connection,
    from_id: &str,
    to_id: &str,
    kind: &str,
    source: &str,
) -> Result<bool> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let inserted = tx.execute(
        "INSERT OR IGNORE INTO links (from_id, to_id, kind, source, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![from_id, to_id, kind, source, now_ms()],
    )?;
    tx.commit()?;
    Ok(inserted == 1)
}
