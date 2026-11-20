mod common;

use common::{Fake, item};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const T1: &str = "2026-01-01T00:00:00.000Z";

fn uma(db: &std::path::Path, fake: &Fake) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_uma"));
    c.env("UMA_DB", db)
        .env("UMA_AMP_BIN", &fake.bin)
        .env("UMA_AMP_TIMEOUT_MS", "10000");
    c
}

fn fixture() -> (Fake, TempDir, std::path::PathBuf) {
    let fake = Fake::new(500);
    fake.set_lists(
        &[
            item("T-a", T1, Some("file:///work/a")),
            item("T-b", T1, None),
            item("T-z", T1, None),
        ],
        &[item("T-a", T1, None), item("T-b", T1, None)],
    );
    fake.set_export("T-a", "idle", true, Some("T-root"));
    fake.set_export("T-b", "running_tools", false, None);
    fake.set_export("T-z", "idle", false, None);
    let tmp = TempDir::new().unwrap();
    let db = tmp.path().join("sub").join("t.db");
    (fake, tmp, db)
}

fn ids(out: &std::process::Output) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    v.as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn read_commands_do_not_create_the_database() {
    let (fake, tmp, db) = fixture();
    for args in [vec!["ls"], vec!["get", "T-a"]] {
        let out = uma(&db, &fake).args(&args).output().unwrap();
        assert!(!out.status.success());
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("run `uma sync`"), "{err}");
    }
    assert!(!tmp.path().join("sub").exists());
}

#[test]
fn query_filters_and_get() {
    let (fake, _tmp, db) = fixture();
    assert!(uma(&db, &fake).arg("sync").status().unwrap().success());
    let run = |args: &[&str]| uma(&db, &fake).args(args).output().unwrap();
    let mut active = ids(&run(&["ls", "--json"]));
    active.sort();
    assert_eq!(active, vec!["T-a", "T-b"]);
    assert_eq!(ids(&run(&["ls", "--json", "--archived"])), vec!["T-z"]);
    assert_eq!(ids(&run(&["ls", "--json", "--all"])).len(), 3);
    assert_eq!(
        ids(&run(&["ls", "--json", "--state", "running_tools"])),
        vec!["T-b"]
    );
    let get: serde_json::Value = serde_json::from_slice(&run(&["get", "T-a"]).stdout).unwrap();
    assert_eq!(get["parent_id"], "T-root");
    assert_eq!(get["cwd"], "/work/a");
    assert_eq!(get["waiting_on_input"], true);
    assert!(!run(&["get", "T-missing"]).status.success());
}

#[test]
fn invalid_flags_are_rejected() {
    let (fake, _tmp, db) = fixture();
    for args in [
        vec!["ls", "--archived", "--all"],
        vec!["sync", "--interval", "0"],
    ] {
        let out = uma(&db, &fake).args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn one_shot_sync_failure_exits_nonzero() {
    let (fake, _tmp, db) = fixture();
    fake.fail(&["threads", "export", "T-a"], 1);
    let out = uma(&db, &fake).arg("sync").output().unwrap();
    assert!(!out.status.success());
}

#[test]
fn readers_work_while_a_sync_holds_the_write_lock() {
    let (fake, _tmp, db) = fixture();
    assert!(uma(&db, &fake).arg("sync").status().unwrap().success());
    let mut conn = rusqlite::Connection::open(&db).unwrap();
    let _tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    let out = uma(&db, &fake)
        .args(["ls", "--json", "--all"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(ids(&out).len(), 3);
}

#[test]
fn watch_logs_failure_and_recovers() {
    let (fake, _tmp, db) = fixture();
    fake.fail(&["threads", "export", "T-a"], 1);
    let err_log = db.with_extension("stderr");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let mut child = uma(&db, &fake)
        .args(["sync", "--watch", "--interval", "1"])
        .stderr(Stdio::from(std::fs::File::create(&err_log).unwrap()))
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut recovered = false;
    let mut saw_failure = false;
    while Instant::now() < deadline {
        let log = std::fs::read_to_string(&err_log).unwrap_or_default();
        if !saw_failure && log.contains("sync failed, retry in 1s") {
            saw_failure = true;
            fake.unfail(&["threads", "export", "T-a"]);
        }
        if saw_failure && log.contains("synced 3 threads") {
            recovered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        saw_failure && recovered,
        "{}",
        std::fs::read_to_string(&err_log).unwrap_or_default()
    );
}
