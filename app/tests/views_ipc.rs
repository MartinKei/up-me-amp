//! Phase 3 views and actions at the Tauri IPC boundary (mock runtime, real commands),
//! with a fake `amp`, a fake `open`, and a temp SQLite cache. No real thread changes.
mod common;

use common::*;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn ids(snap: &Value, archived: bool) -> Vec<String> {
    let mut v: Vec<String> = snap["threads"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["archived"] == archived)
        .map(|t| t["id"].as_str().unwrap().to_string())
        .collect();
    v.sort();
    v
}

/// Active A (root), active B (child of A through Amp), archived Z.
fn seeded() -> Env {
    let env = Env::new();
    env.write_lists("", &[item(A), item(B), item(Z)], &[item(A), item(B)]);
    env.write_export(A, "idle", None);
    env.write_export(B, "running_tools", Some(A));
    env.write_export(Z, "idle", None);
    env
}

fn wait_snapshot(
    webview: &tauri::WebviewWindow<tauri::test::MockRuntime>,
    done: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let snap = invoke(webview, "snapshot", json!({})).unwrap();
        if done(&snap) || Instant::now() > deadline {
            return snap;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn snapshot_without_database_reports_error_and_creates_nothing() {
    let env = Env::new();
    let (_app, webview) = mock_app(env.config());
    let snap = invoke(&webview, "snapshot", json!({})).unwrap();
    assert!(
        snap["error"]
            .as_str()
            .unwrap()
            .contains("run `uma sync` first"),
        "{snap}"
    );
    assert_eq!(snap["threads"], json!([]));
    assert!(!env.db.exists());
}

#[test]
fn sync_fills_tree_and_archive_contents_with_parent_links() {
    let env = seeded();
    let (_app, webview) = mock_app(env.config());
    invoke(&webview, "sync_now", json!({})).unwrap();
    let snap = wait_snapshot(&webview, |s| {
        s["threads"].as_array().is_some_and(|t| t.len() == 3)
    });
    assert_eq!(snap["error"], Value::Null, "{snap}");
    assert_eq!(ids(&snap, false), vec![A, B], "tree = active threads");
    assert_eq!(ids(&snap, true), vec![Z], "archive = archived threads");
    let b = snap["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == B)
        .unwrap();
    assert_eq!(b["parent_id"], A);
    assert_eq!(b["agent_state"], "running_tools");
    assert_eq!(b["cwd"], "/work/repo");
    assert_eq!(snap["links"], json!([]));
}

#[test]
fn archive_and_unarchive_refresh_the_snapshot() {
    let env = seeded();
    // After `amp threads archive B`, Amp lists B as archived; after unarchive, active again.
    env.write_lists(".archived", &[item(A), item(B), item(Z)], &[item(A)]);
    env.write_lists(
        ".restored",
        &[item(A), item(B), item(Z)],
        &[item(A), item(B)],
    );
    env.on_call_switch_lists(&["threads", "archive", B], ".archived");
    env.on_call_switch_lists(&["threads", "archive", "--unarchive", B], ".restored");
    let (_app, webview) = mock_app(env.config());
    invoke(&webview, "sync_now", json!({})).unwrap();
    wait_snapshot(&webview, |s| {
        s["threads"].as_array().is_some_and(|t| t.len() == 3)
    });

    invoke(
        &webview,
        "set_archived",
        json!({ "id": B, "archived": true }),
    )
    .unwrap();
    let snap = wait_snapshot(&webview, |s| ids(s, true).contains(&B.to_string()));
    assert_eq!(ids(&snap, true), vec![B, Z], "{snap}");
    assert_eq!(ids(&snap, false), vec![A]);

    invoke(
        &webview,
        "set_archived",
        json!({ "id": B, "archived": false }),
    )
    .unwrap();
    let snap = wait_snapshot(&webview, |s| ids(s, false).contains(&B.to_string()));
    assert_eq!(ids(&snap, false), vec![A, B], "{snap}");
    assert_eq!(ids(&snap, true), vec![Z]);

    let mutations: Vec<String> = env
        .amp_calls()
        .into_iter()
        // Reads: list, export, and the read-only current-user lookup.
        .filter(|c| {
            !c.starts_with("threads_list_")
                && !c.starts_with("threads_export_")
                && !c.starts_with("account_list_")
        })
        .collect();
    assert_eq!(
        mutations,
        vec![
            format!("threads_archive_{B}_"),
            format!("threads_archive_--unarchive_{B}_")
        ]
    );
    assert!(env.open_calls().is_empty());
}

#[test]
fn open_in_amp_passes_the_exact_thread_url_cold_and_warm() {
    let env = seeded();
    let expected = vec![
        "-a".to_string(),
        "Amp".to_string(),
        format!("https://ampcode.com/threads/{A}"),
    ];
    {
        // Cold: a new app instance, first command.
        let (_app, webview) = mock_app(env.config());
        invoke(&webview, "sync_now", json!({})).unwrap();
        wait_snapshot(&webview, |s| {
            s["threads"].as_array().is_some_and(|t| t.len() == 3)
        });
        invoke(&webview, "open_in_amp", json!({ "id": A })).unwrap();
        assert_eq!(env.open_calls(), vec![expected.clone()]);
        // Warm: the same instance again.
        invoke(&webview, "open_in_amp", json!({ "id": A })).unwrap();
        assert_eq!(env.open_calls(), vec![expected.clone(), expected.clone()]);
    }
    // Cold again: a second app instance on the same cache.
    let (_app, webview) = mock_app(env.config());
    invoke(&webview, "open_in_amp", json!({ "id": A })).unwrap();
    assert_eq!(env.open_calls().len(), 3);
    assert_eq!(env.open_calls()[2], expected);

    // Invalid and unknown IDs never reach `open`.
    assert!(
        invoke(
            &webview,
            "open_in_amp",
            json!({ "id": "T-aa;open -a Calculator" })
        )
        .is_err()
    );
    assert!(invoke(&webview, "open_in_amp", json!({ "id": "T-cccc0009" })).is_err());
    assert_eq!(env.open_calls().len(), 3);
}
