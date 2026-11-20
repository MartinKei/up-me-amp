//! Mine/All ownership data at the IPC boundary: the current Amp user from
//! `amp account list --json`, and each thread's creator from `amp threads export`.
//! Fake `amp`, temp SQLite cache. No guessing from paths, visibility, or messages.
mod common;

use common::*;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn wait(webview: &tauri::WebviewWindow<tauri::test::MockRuntime>, n: usize) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let snap = invoke(webview, "snapshot", json!({})).unwrap();
        if snap["threads"].as_array().is_some_and(|t| t.len() == n) || Instant::now() > deadline {
            return snap;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn creator(snap: &Value, id: &str) -> Value {
    snap["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .unwrap()["creator_user_id"]
        .clone()
}

fn accounts(env: &Env, body: Value) {
    env.set_out(&["account", "list", "--json"], &body.to_string());
}

fn seeded() -> Env {
    let env = Env::new();
    env.write_lists("", &[item(A), item(B), item(Z)], &[item(A), item(B)]);
    env.write_export_by(A, "idle", None, json!("u-me"));
    env.write_export_by(B, "idle", Some(A), json!("u-other"));
    env.write_export_by(Z, "idle", None, json!("u-me"));
    env
}

#[test]
fn snapshot_reports_the_current_user_and_each_thread_creator() {
    let env = seeded();
    accounts(
        &env,
        json!({ "accounts": [
            { "userID": "u-other", "email": "x@example.invalid", "active": false },
            { "userID": "u-me", "email": "y@example.invalid", "active": true }
        ]}),
    );
    let (_app, webview) = mock_app(env.config());
    invoke(&webview, "sync_now", json!({})).unwrap();
    let snap = wait(&webview, 3);
    assert_eq!(snap["me"], "u-me", "{snap}");
    assert_eq!(creator(&snap, A), "u-me");
    assert_eq!(creator(&snap, B), "u-other");
    assert_eq!(creator(&snap, Z), "u-me");
    assert!(
        !snap.to_string().contains("example.invalid"),
        "no email leaves the backend"
    );
}

#[test]
fn the_current_user_is_unknown_unless_exactly_one_account_is_active() {
    for (label, body, fail) in [
        ("command fails", json!({}), true),
        (
            "no active account",
            json!({ "accounts": [{ "userID": "u-me", "email": "e", "active": false }] }),
            false,
        ),
        (
            "two active accounts",
            json!({ "accounts": [{ "userID": "u-1", "active": true }, { "userID": "u-2", "active": true }] }),
            false,
        ),
        ("wrong shape", json!({ "accounts": "u-me" }), false),
    ] {
        let env = seeded();
        accounts(&env, body);
        if fail {
            env.set_code(&["account", "list", "--json"], Some(1));
        }
        let (_app, webview) = mock_app(env.config());
        invoke(&webview, "sync_now", json!({})).unwrap();
        let snap = wait(&webview, 3);
        assert_eq!(snap["me"], Value::Null, "{label}: {snap}");
        assert_eq!(snap["error"], Value::Null, "{label}");
    }
}

#[test]
fn a_phase_1_cache_without_the_creator_column_is_migrated_and_filled() {
    let env = seeded();
    accounts(
        &env,
        json!({ "accounts": [{ "userID": "u-me", "active": true }] }),
    );
    // The phase 1 schema, with an archived row Z that the sync would not export again.
    let conn = rusqlite::Connection::open(&env.db).unwrap();
    conn.execute_batch(&format!(
        "CREATE TABLE threads (id TEXT PRIMARY KEY, title TEXT NOT NULL, cwd TEXT,
           archived INTEGER NOT NULL DEFAULT 0, agent_state TEXT,
           waiting_on_input INTEGER NOT NULL DEFAULT 0, status_text TEXT, parent_id TEXT,
           message_count INTEGER NOT NULL DEFAULT 0, updated_at TEXT NOT NULL, synced_at TEXT NOT NULL);
         INSERT INTO threads (id, title, archived, agent_state, updated_at, synced_at)
           VALUES ('{Z}', 'Title {Z}', 1, 'idle', '{T1}', '0');"
    ))
    .unwrap();
    drop(conn);
    let (_app, webview) = mock_app(env.config());
    // A reader on the old file works before any migration.
    let before = invoke(&webview, "snapshot", json!({})).unwrap();
    assert_eq!(before["error"], Value::Null, "{before}");
    assert_eq!(creator(&before, Z), Value::Null);
    invoke(&webview, "sync_now", json!({})).unwrap();
    let snap = wait(&webview, 3);
    assert_eq!(
        creator(&snap, Z),
        "u-me",
        "archived row re-exported once to fill the creator"
    );
    assert!(env.amp_calls().contains(&format!("threads_export_{Z}_")));
}

#[test]
fn a_wrong_creator_type_is_an_error_and_writes_nothing() {
    let env = seeded();
    accounts(
        &env,
        json!({ "accounts": [{ "userID": "u-me", "active": true }] }),
    );
    env.write_export_by(B, "idle", Some(A), json!(42));
    let (_app, webview) = mock_app(env.config());
    invoke(&webview, "sync_now", json!({})).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    let snap = invoke(&webview, "snapshot", json!({})).unwrap();
    assert_eq!(snap["threads"], json!([]), "the pass rolled back: {snap}");
}
