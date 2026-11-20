//! LIVE "Open terminal" against a real but ISOLATED headless herdr session and a disposable
//! Git repository, through the real IPC command. Driven by tests/terminal-live.sh (which
//! starts and deletes the session). The session name must start with "uma-iso-", so the
//! operator's session is never used. `open` is a logging fake: no terminal window opens.
mod common;

use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use uma_core::{amp::Amp, db};
use up_me_amp::commands::Config;

fn herdr(session: &str, args: &[&str]) -> Value {
    let out = Command::new("herdr")
        .args(["--session", session])
        .args(args)
        .output()
        .expect("herdr");
    serde_json::from_slice(&out.stdout).unwrap_or(Value::Null)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn workspace_count(session: &str) -> usize {
    herdr(session, &["workspace", "list"])["result"]["workspaces"]
        .as_array()
        .map_or(0, Vec::len)
}

fn thread(id: &str, cwd: &Path) -> db::Thread {
    db::Thread {
        id: id.into(),
        title: format!("Title {id}"),
        cwd: Some(cwd.display().to_string()),
        archived: false,
        agent_state: Some("idle".into()),
        waiting_on_input: false,
        status_text: None,
        parent_id: None,
        message_count: 1,
        updated_at: "2026-01-01T00:00:00.000Z".into(),
        creator_user_id: None,
        creator_checked: true,
    }
}

fn which(bin: &str) -> Option<PathBuf> {
    let out = Command::new("/usr/bin/which").arg(bin).output().ok()?;
    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!p.is_empty()).then(|| PathBuf::from(p))
}

#[test]
#[ignore = "live: isolated herdr session; run through tests/terminal-live.sh"]
fn live_open_terminal_in_an_isolated_herdr_session() {
    let session = std::env::var("UMA_LIVE_HERDR_SESSION").expect("UMA_LIVE_HERDR_SESSION");
    assert!(
        session.starts_with("uma-iso-"),
        "only an isolated uma-iso-* session is allowed"
    );
    let status = herdr(&session, &["status", "server", "--json"]);
    assert!(
        status["running"] == true && status["compatible"] == true,
        "isolated session not healthy"
    );
    let base = PathBuf::from(std::env::var("UMA_LIVE_HERDR_DIR").expect("UMA_LIVE_HERDR_DIR"))
        .canonicalize()
        .unwrap();
    let src = base.join("src").join("myrepo");
    let (sub, plain) = (src.join("sub"), base.join("plain"));
    assert!(
        sub.is_dir() && plain.is_dir(),
        "the harness must create src/myrepo/sub and plain"
    );

    let tmp = tempfile::tempdir().unwrap();
    let open_log = tmp.path().join("open.log");
    let open_fake = tmp.path().join("open");
    std::fs::write(
        &open_fake,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n",
            open_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&open_fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let db_path = tmp.path().join("cache.db");
    let conn = db::open_writable(&db_path).unwrap();
    let (tr, ts, tp) = (
        "T-0000000a-0000-0000-0000-00000000000a",
        "T-0000000b-0000-0000-0000-00000000000b",
        "T-0000000c-0000-0000-0000-00000000000c",
    );
    db::upsert(&conn, &thread(tr, &src), "0").unwrap();
    db::upsert(&conn, &thread(ts, &sub), "0").unwrap();
    db::upsert(&conn, &thread(tp, &plain), "0").unwrap();
    drop(conn);
    let config = Config {
        db_path,
        amp: Amp {
            bin: "/usr/bin/false".into(),
            timeout: Duration::from_secs(5),
            page_size: 500,
        },
        open_bin: open_fake,
        turn_timeout: Duration::from_secs(5),
        herdr_bin: which("herdr"),
        git_bin: which("git").unwrap_or_else(|| "/usr/bin/git".into()),
        herdr_session: Some(session.clone()),
        terminal_app: "Terminal".into(),
    };
    let (_app, webview) = common::mock_app(config);
    let open = |id: &str| {
        common::invoke(&webview, "open_terminal", json!({ "id": id }))
            .unwrap_or_else(|e| panic!("open_terminal {id}: {e}"))
    };
    let before = workspace_count(&session);
    let head = git(&sub, &["rev-parse", "HEAD"]);

    let r = open(tr);
    eprintln!(
        "source root, 1st: route={} workspace={}",
        r["route"], r["workspace_id"]
    );
    assert!(
        r["route"] == "open_worktree" || r["route"] == "focus",
        "{r}"
    );
    let r = open(tr);
    eprintln!(
        "source root, 2nd: route={} workspace={}",
        r["route"], r["workspace_id"]
    );
    assert_eq!(r["route"], "focus");

    let r = open(ts);
    eprintln!(
        "git subfolder, 1st: route={} path={}",
        r["route"], r["path"]
    );
    assert_eq!(r["route"], "create_worktree");
    let managed = src.parent().unwrap().join("myrepo-uma-worktrees").join(ts);
    assert_eq!(r["path"], managed.display().to_string());
    let list = git(&src, &["worktree", "list", "--porcelain"]);
    let registered = list.contains(&format!("worktree {}", managed.display()));
    let branch = list.contains(&format!("branch refs/heads/uma/{ts}"));
    let managed_head = git(&managed, &["rev-parse", "HEAD"]);
    eprintln!(
        "managed worktree registered: {registered}; branch uma/<thread ID>: {branch}; HEAD equals the thread HEAD: {}",
        managed_head == head
    );
    assert!(registered && branch && managed_head == head);
    let r2 = open(ts);
    eprintln!(
        "git subfolder, 2nd: route={} workspace={}",
        r2["route"], r2["workspace_id"]
    );
    assert_eq!(r2["route"], "focus", "the managed worktree is reused");
    let worktrees = git(&src, &["worktree", "list", "--porcelain"])
        .matches("worktree ")
        .count();
    eprintln!("git worktrees now: {worktrees} (source + managed)");
    assert_eq!(worktrees, 2, "exactly one managed worktree");

    let r = open(tp);
    eprintln!("plain folder: route={}", r["route"]);
    assert_eq!(r["route"], "terminal");
    let logged = std::fs::read_to_string(&open_log).unwrap_or_default();
    assert_eq!(logged.trim(), format!("-a Terminal {}", plain.display()));
    let after = workspace_count(&session);
    eprintln!("workspaces in the isolated session: before={before} after={after}");
}
