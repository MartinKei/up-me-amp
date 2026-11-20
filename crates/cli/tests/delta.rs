//! Optional delta sync: `uma sync --watch --delta`, with a fake `amp` and a fake
//! `amp top --stream-jsonl`. Only the lists and the exports decide the stored state; the
//! stream only selects which active threads a routine pass exports.
mod common;

use common::{Fake, db_dump, item};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const IDS: [&str; 3] = ["T-a", "T-b", "T-c"];

fn row(id: &str, working: bool, status: &str, updated: &str) -> Value {
    json!({ "id": id, "title": format!("SECRET-TITLE-{id}"), "project": "/SECRET/project",
            "status": status, "updatedAt": updated, "url": "https://example.invalid/SECRET",
            "working": working, "executorConnected": false })
}

fn frame(rows: Vec<Value>) -> Value {
    json!({ "reconnecting": false, "threads": rows, "updatedAt": "x" })
}

fn idle_frame() -> Value {
    frame(IDS.iter().map(|id| row(id, false, "idle", "1")).collect())
}

fn setup(stream: bool) -> (Fake, TempDir, PathBuf) {
    let fake = Fake::new(500);
    let threads: Vec<Value> = IDS
        .iter()
        .map(|id| item(id, "2026-01-01T00:00:00Z", None))
        .collect();
    fake.set_lists(&threads, &threads);
    for id in IDS {
        fake.set_export(id, "idle", false, None);
    }
    if stream {
        fake.enable_stream();
        fake.push_frame(&idle_frame());
    }
    let tmp = TempDir::new().unwrap();
    let db = tmp.path().join("cache.db");
    (fake, tmp, db)
}

/// One `uma sync --watch --delta` in its own process group; the drop kills the group.
struct Watch {
    child: Child,
    log: PathBuf,
}

impl Watch {
    fn start(fake: &Fake, db: &Path, extra: &[&str]) -> Self {
        let mut args = vec!["--watch", "--delta", "--interval", "1"];
        args.extend_from_slice(extra);
        Self::spawn(fake, db, &args, &[])
    }

    /// `uma sync <args>` with extra environment variables.
    fn spawn(fake: &Fake, db: &Path, args: &[&str], envs: &[(&str, &Path)]) -> Self {
        let log = db.with_extension("log");
        let child = Command::new(env!("CARGO_BIN_EXE_uma"))
            .arg("sync")
            .args(args)
            .envs(envs.iter().map(|(k, v)| (*k, *v)))
            .env("UMA_DB", db)
            .env("UMA_AMP_BIN", &fake.bin)
            .env("UMA_AMP_TIMEOUT_MS", "10000")
            .stdout(Stdio::null())
            .stderr(File::create(&log).unwrap())
            .process_group(0)
            .spawn()
            .unwrap();
        Self { child, log }
    }

    fn log(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// Successful passes in order: (full, exported, events).
    fn records(&self) -> Vec<(bool, usize, usize)> {
        self.log()
            .lines()
            .filter_map(|l| {
                let rest = l.strip_prefix("synced ")?;
                let exported = rest
                    .split("exported ")
                    .nth(1)?
                    .split(',')
                    .next()?
                    .parse()
                    .ok()?;
                let events = rest.split(", ").nth(2)?.split(' ').next()?.parse().ok()?;
                Some((l.contains("(full"), exported, events))
            })
            .collect()
    }

    /// Successful passes in order: (full, exported).
    fn passes(&self) -> Vec<(bool, usize)> {
        self.log()
            .lines()
            .filter_map(|l| {
                let rest = l.strip_prefix("synced ")?;
                let exported: usize = rest
                    .split("exported ")
                    .nth(1)?
                    .split(',')
                    .next()?
                    .parse()
                    .ok()?;
                Some((l.contains("(full"), exported))
            })
            .collect()
    }

    fn wait(&self, what: &str, secs: u64, ok: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < deadline {
            if ok(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("timeout: {what}\nlog:\n{}", self.log());
    }

    /// Waits for `n` more successful passes after the current ones and returns them.
    fn next_passes(&self, n: usize, secs: u64) -> Vec<(bool, usize)> {
        let mark = self.passes().len();
        self.wait(&format!("{n} more passes"), secs, |w| {
            w.passes().len() >= mark + n
        });
        self.passes()[mark..].to_vec()
    }

    /// Waits until a routine (delta) pass exports nothing: the stream baseline is consumed.
    fn steady(&self) {
        self.wait("a routine pass with no export", 20, |w| {
            w.passes().iter().any(|&(full, n)| !full && n == 0)
        });
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let group = format!("-{}", self.child.id());
        let _ = Command::new("kill").args(["-TERM", "--", &group]).status();
        let _ = self.child.wait();
        let _ = Command::new("kill").args(["-KILL", "--", &group]).status();
    }
}

fn state(db: &Path, id: &str) -> String {
    db_dump(db)
        .0
        .into_iter()
        .find(|r| r.starts_with(&format!("{id}|")))
        .unwrap_or_default()
}

fn uma(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_uma"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn delta_flags_need_watch_and_delta() {
    let no_watch = uma(&["sync", "--delta"]);
    assert!(!no_watch.status.success());
    let no_delta = uma(&["sync", "--watch", "--reconcile-interval", "5"]);
    assert!(!no_delta.status.success());
    let zero = uma(&["sync", "--watch", "--delta", "--reconcile-interval", "0"]);
    assert!(!zero.status.success());
    let help = String::from_utf8(uma(&["sync", "--help"]).stdout).unwrap();
    assert!(
        help.contains("--delta") && help.contains("--reconcile-interval"),
        "{help}"
    );
}

#[test]
fn routine_passes_export_only_hinted_new_changed_and_archived_threads() {
    let (fake, _tmp, db) = setup(true);
    let w = Watch::start(&fake, &db, &["--reconcile-interval", "60"]);
    w.wait("first pass", 15, |w| !w.passes().is_empty());
    assert_eq!(w.passes()[0], (true, 3), "the first pass is a full pass");
    w.steady();

    // A changed export without a stream hint is not exported by a routine pass.
    fake.set_export("T-b", "running_tools", false, None);
    fake.clear_calls();
    let passes = w.next_passes(2, 10);
    assert!(
        passes.iter().all(|&(full, n)| !full && n == 0),
        "{passes:?}"
    );
    assert!(fake.exports().is_empty(), "{:?}", fake.exports());
    let calls = fake.calls();
    let lists = |archived: bool| {
        calls
            .iter()
            .filter(|c| {
                c.starts_with("threads_list_") && c.contains("--include-archived") == archived
            })
            .count()
    };
    assert!(
        lists(true) >= 2 && lists(false) >= 2,
        "both lists on each routine pass: {calls:?}"
    );
    assert!(
        state(&db, "T-b").contains("|idle|"),
        "{}",
        state(&db, "T-b")
    );

    // A stream hint exports that thread; the stored state is the exported state.
    fake.clear_calls();
    fake.push_frame(&frame(vec![
        row("T-a", false, "idle", "1"),
        row("T-b", true, "working", "2"),
        row("T-c", false, "idle", "1"),
    ]));
    w.wait("T-b exported", 10, |_| {
        state(&db, "T-b").contains("|running_tools|")
    });
    w.next_passes(1, 5);
    assert_eq!(fake.exports(), vec!["T-b"], "one export for one hint");

    // An absent row, an empty frame, and a malformed row change nothing and export nothing.
    fake.clear_calls();
    fake.push_frame(&frame(vec![
        row("T-a", false, "idle", "1"),
        row("T-c", false, "idle", "1"),
    ]));
    fake.push_frame(&json!({ "reconnecting": false, "threads": [], "updatedAt": "y" }));
    fake.push_frame(&frame(vec![
        row("T-a", false, "idle", "1"),
        json!({ "id": "T-b", "working": "SECRET-YES", "status": ["SECRET"], "updatedAt": 7 }),
        row("T-c", false, "idle", "1"),
    ]));
    let passes = w.next_passes(2, 10);
    assert!(passes.iter().all(|&(full, _)| !full), "{passes:?}");
    assert!(fake.exports().is_empty(), "{:?}", fake.exports());
    assert!(
        state(&db, "T-b").starts_with("T-b|0|running_tools|"),
        "no archive or idle inference: {}",
        state(&db, "T-b")
    );

    // Changed list metadata, a new thread, and an archive transition are exported without a hint.
    fake.set_export("T-d", "idle", false, None);
    let all = vec![
        item("T-a", "2026-01-01T00:00:00Z", None),
        item("T-b", "2026-01-01T00:00:00Z", None),
        item("T-c", "2026-02-02T00:00:00Z", None),
        item("T-d", "2026-01-01T00:00:00Z", None),
    ];
    fake.clear_calls();
    fake.set_lists(&all, &all[1..]);
    w.wait("T-a archived, T-c updated, T-d new", 10, |_| {
        state(&db, "T-a").starts_with("T-a|1|")
            && state(&db, "T-c").ends_with("2026-02-02T00:00:00Z")
            && !state(&db, "T-d").is_empty()
    });
    let mut exported = fake.exports();
    exported.sort();
    exported.dedup();
    assert_eq!(exported, vec!["T-a", "T-c", "T-d"]);
    assert!(
        !w.log().contains("SECRET"),
        "no raw stream text in the log:\n{}",
        w.log()
    );
}

#[test]
fn a_full_pass_runs_again_after_the_reconcile_interval() {
    let (fake, _tmp, db) = setup(true);
    let w = Watch::start(&fake, &db, &["--reconcile-interval", "3"]);
    w.wait("two full passes", 20, |w| {
        w.passes().iter().filter(|p| p.0).count() >= 2
    });
    let passes = w.passes();
    let second = passes.iter().skip(1).position(|p| p.0).unwrap() + 1;
    assert_eq!(
        passes[second],
        (true, 3),
        "a full pass exports every active thread: {passes:?}"
    );
    assert!(
        passes[1..second].iter().all(|p| !p.0),
        "routine passes between: {passes:?}"
    );
}

#[test]
fn failures_keep_hints_and_do_not_reset_the_full_deadline() {
    let (fake, _tmp, db) = setup(true);
    // The first (full) pass fails: the next successful pass is still a full pass.
    fake.fail(&["threads", "export", "T-a"], 1);
    let w = Watch::start(&fake, &db, &["--reconcile-interval", "60"]);
    w.wait("first failure", 10, |w| w.log().contains("sync failed"));
    fake.unfail(&["threads", "export", "T-a"]);
    w.wait("first success", 10, |w| !w.passes().is_empty());
    assert_eq!(w.passes()[0], (true, 3), "{}", w.log());
    w.steady();

    // A routine pass with a hint fails: the hint stays and the next pass exports the thread.
    fake.fail(&["threads", "export", "T-a"], 1);
    fake.set_export("T-a", "running_tools", true, None);
    let failures = w.log().matches("sync failed").count();
    fake.push_frame(&frame(vec![
        row("T-a", true, "working", "2"),
        row("T-b", false, "idle", "1"),
        row("T-c", false, "idle", "1"),
    ]));
    w.wait("a failed routine pass", 10, |w| {
        w.log().matches("sync failed").count() > failures
    });
    fake.unfail(&["threads", "export", "T-a"]);
    w.wait("T-a stored from its export", 10, |_| {
        state(&db, "T-a").contains("|running_tools|1|")
    });
    assert!(
        w.passes().iter().skip(1).all(|p| !p.0),
        "no full pass needed: {:?}",
        w.passes()
    );
}

#[test]
fn without_a_stream_every_pass_is_full_and_the_stream_is_retried_at_watch_cadence() {
    let (fake, _tmp, db) = setup(false);
    let w = Watch::start(&fake, &db, &["--reconcile-interval", "60"]);
    let passes = w.next_passes(3, 15);
    assert!(passes.iter().all(|&p| p == (true, 3)), "{passes:?}");
    let starts = fake.stream_starts();
    assert!(
        (1..=w.passes().len() + 2).contains(&starts),
        "retries at watch cadence, not a busy loop: {starts}"
    );
}

#[test]
fn a_reconnecting_or_dead_stream_falls_back_to_full_passes_and_a_new_baseline_hints_all() {
    let (fake, _tmp, db) = setup(true);
    let w = Watch::start(&fake, &db, &["--reconcile-interval", "60"]);
    w.steady();

    // Reconnecting: full passes until the next authoritative frame.
    fake.push_frame(&json!({ "reconnecting": true, "threads": [], "updatedAt": "r" }));
    w.wait("a full pass after reconnecting", 10, |w| {
        w.passes().last().is_some_and(|p| p.0)
    });
    // The new baseline hints all its threads: a change during the gap is not swallowed.
    fake.set_export("T-c", "awaiting_approval", false, None);
    fake.clear_calls();
    fake.push_frame(&idle_frame());
    w.wait("routine passes again", 10, |w| {
        w.passes().last().is_some_and(|p| !p.0)
    });
    assert!(
        state(&db, "T-c").contains("|awaiting_approval|"),
        "{}",
        state(&db, "T-c")
    );

    // A dead stream: full passes, and the stream restarts at most once for each pass.
    let starts = fake.stream_starts();
    fake.kill_stream();
    let passes = w.next_passes(3, 15);
    assert!(passes.iter().skip(1).all(|p| p.0), "{passes:?}");
    assert!(
        fake.stream_starts() <= starts + passes.len() + 1,
        "{} starts",
        fake.stream_starts()
    );
}

#[test]
fn an_individual_kill_of_the_watch_stops_the_stream_child() {
    let (fake, _tmp, db) = setup(true);
    let w = Watch::start(&fake, &db, &["--reconcile-interval", "60"]);
    w.steady();
    let pattern = format!("{} top --stream-jsonl", fake.bin.display());
    let running = || {
        Command::new("pgrep")
            .args(["-f", &pattern])
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(running(), "the stream child runs");
    // SIGTERM to the uma process only, as `kill <pid>` does: not to its process group.
    let pid = w.child.id().to_string();
    assert!(
        Command::new("kill")
            .args(["-TERM", &pid])
            .status()
            .unwrap()
            .success()
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while running() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!running(), "the amp top child outlived the killed watch");
}

#[test]
fn a_state_only_change_without_a_hint_waits_for_the_next_full_pass() {
    // The list timestamp stays the same and the stream sends no hint: a routine pass cannot
    // see the change; the next full pass repairs the cache.
    let (fake, _tmp, db) = setup(true);
    let w = Watch::start(&fake, &db, &["--reconcile-interval", "8"]);
    w.steady();
    w.next_passes(1, 5); // change the export right after a pass
    let full_before = w.passes().iter().filter(|p| p.0).count();
    fake.set_export("T-b", "awaiting_approval", false, None);
    let routine = w.next_passes(2, 10);
    assert_eq!(
        routine,
        vec![(false, 0), (false, 0)],
        "two routine passes see no change"
    );
    assert!(
        state(&db, "T-b").contains("|idle|"),
        "still idle after the routine passes: {}",
        state(&db, "T-b")
    );
    let mark = w.passes().len();
    w.wait("the next full pass", 15, |w| {
        w.passes().iter().filter(|p| p.0).count() > full_before
    });
    let after = &w.passes()[mark..];
    let first_full = after.iter().position(|p| p.0).unwrap();
    assert!(
        after[..first_full].iter().all(|&p| p == (false, 0)),
        "{after:?}"
    );
    assert_eq!(after[first_full], (true, 3), "{after:?}");
    assert!(
        state(&db, "T-b").contains("|awaiting_approval|"),
        "the full pass repairs the cache: {}",
        state(&db, "T-b")
    );
}

/// One workload, exactly 6 passes: 3 unchanged passes, the pass that records the change of
/// T-b (a new state, with a stream hint in delta mode), and 2 more passes.
/// Returns (exported, events) for each pass.
fn per_pass_exports(delta: bool) -> Vec<(usize, usize)> {
    let (fake, _tmp, db) = setup(delta);
    let args: &[&str] = if delta {
        &[
            "--watch",
            "--delta",
            "--interval",
            "1",
            "--reconcile-interval",
            "600",
        ]
    } else {
        &["--watch", "--interval", "1"]
    };
    let w = Watch::spawn(&fake, &db, args, &[]);
    if delta {
        w.steady();
    } else {
        w.next_passes(1, 10);
    }
    let mark = w.records().len();
    w.next_passes(3, 15);
    // Change right after the third pass: the next pass (1 s later) records it.
    fake.set_export("T-b", "running_tools", false, None);
    if delta {
        fake.push_frame(&frame(vec![
            row("T-a", false, "idle", "1"),
            row("T-b", true, "working", "2"),
            row("T-c", false, "idle", "1"),
        ]));
    }
    w.next_passes(3, 15);
    assert!(state(&db, "T-b").contains("|running_tools|"));
    w.records()[mark..mark + 6]
        .iter()
        .map(|&(_, exported, events)| (exported, events))
        .collect()
}

#[test]
fn the_same_workload_exports_less_in_delta_mode() {
    let plain = per_pass_exports(false);
    let delta = per_pass_exports(true);
    eprintln!("(exports, events) per pass: plain {plain:?}, delta {delta:?}");
    // In both modes the 4th pass records the change (1 event).
    assert_eq!(
        plain,
        vec![(3, 0), (3, 0), (3, 0), (3, 1), (3, 0), (3, 0)],
        "plain polling exports every active thread"
    );
    assert_eq!(
        delta,
        vec![(0, 0), (0, 0), (0, 0), (1, 1), (0, 0), (0, 0)],
        "delta exports only the hinted thread"
    );
}

#[test]
fn a_delta_hook_runs_after_the_commit_and_a_full_pass_does_not_repeat_it() {
    let (fake, tmp, db) = setup(true);
    let hook = tmp.path().join("hook.sh");
    fs::write(
        &hook,
        "#!/bin/sh\nset -eu\nline=$(\"$HOOK_TEST_UMA\" get \"$AMP_THREAD_ID\" | grep -o '\"agent_state\": \"[a-z_]*\"')\nprintf '%s\\n' \"$line\" >> \"$HOOK_TEST_DIR/seen\"\n",
    )
    .unwrap();
    fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    let config = tmp.path().join("hooks.toml");
    fs::write(
        &config,
        format!(
            "[[hook]]\non = \"agent_state:idle->running_tools\"\nrun = {}\n",
            json!(hook)
        ),
    )
    .unwrap();
    let uma_bin = PathBuf::from(env!("CARGO_BIN_EXE_uma"));
    let config_arg = config.to_str().unwrap();
    let w = Watch::spawn(
        &fake,
        &db,
        &[
            "--watch",
            "--delta",
            "--interval",
            "1",
            "--reconcile-interval",
            "8",
            "--hooks",
            config_arg,
        ],
        &[("HOOK_TEST_UMA", &uma_bin), ("HOOK_TEST_DIR", tmp.path())],
    );
    w.steady();
    w.next_passes(1, 5); // change right after a pass, far from the next full pass
    let mark = w.records().len();
    fake.set_export("T-b", "running_tools", false, None);
    fake.push_frame(&frame(vec![
        row("T-a", false, "idle", "1"),
        row("T-b", true, "working", "2"),
        row("T-c", false, "idle", "1"),
    ]));
    let seen = tmp.path().join("seen");
    w.wait("the hook wrote one complete line", 10, |_| {
        fs::read_to_string(&seen).is_ok_and(|s| !s.is_empty() && s.ends_with('\n'))
    });
    // The hook read the committed cache: the new state is already stored.
    assert_eq!(
        fs::read_to_string(&seen).unwrap(),
        "\"agent_state\": \"running_tools\"\n"
    );
    // The pass that committed the change (and so ran the hook) is a delta pass.
    w.wait("the log line of that pass", 5, |w| {
        w.records()[mark..].iter().any(|r| r.2 > 0)
    });
    let committed: Vec<_> = w.records()[mark..]
        .iter()
        .copied()
        .filter(|r| r.2 > 0)
        .collect();
    assert_eq!(committed, vec![(false, 1, 1)], "{:?}", w.records());
    // A later full pass exports T-b again, but the state did not change: no second event.
    let full_before = w.passes().iter().filter(|p| p.0).count();
    w.wait("a later full pass", 15, |w| {
        w.passes().iter().filter(|p| p.0).count() > full_before
    });
    w.next_passes(1, 5);
    let fulls: Vec<_> = w.records()[mark..]
        .iter()
        .copied()
        .filter(|r| r.0)
        .collect();
    assert!(
        !fulls.is_empty()
            && fulls
                .iter()
                .all(|&(_, exported, events)| exported == 3 && events == 0),
        "the full pass exports all and records no new event: {fulls:?}"
    );
    assert_eq!(
        fs::read_to_string(&seen).unwrap().lines().count(),
        1,
        "no duplicate hook"
    );
}
