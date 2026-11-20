//! Phase 4 Fork and Spawn from thread at the Tauri IPC boundary (mock runtime, real
//! commands), with a fake `amp` and a temp SQLite cache. No real Amp threads.
mod common;

use common::*;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const NEW: &str = "T-cccc0004-0000-0000-0000-00000000000c";
const SPAWNED: &str = "T-dddd0005-0000-0000-0000-00000000000d";

fn ready() -> (
    Env,
    tauri::App<tauri::test::MockRuntime>,
    tauri::WebviewWindow<tauri::test::MockRuntime>,
) {
    let env = Env::new();
    env.write_lists("", &[item(A), item(B), item(Z)], &[item(A), item(B)]);
    env.write_export(A, "idle", None);
    env.write_export(B, "running_tools", Some(A));
    env.write_export(Z, "idle", None);
    let (app, webview) = mock_app(env.config());
    invoke(&webview, "sync_now", json!({})).unwrap();
    wait(&webview, |s| {
        s["threads"].as_array().is_some_and(|t| t.len() == 3)
    });
    (env, app, webview)
}

fn wait(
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

fn calls_of(env: &Env, verb: &str) -> Vec<Vec<String>> {
    env.amp_argv()
        .into_iter()
        .filter(|a| a.get(1).map(String::as_str) == Some(verb))
        .collect()
}

fn fork_links(webview: &tauri::WebviewWindow<tauri::test::MockRuntime>) -> Vec<Value> {
    invoke(webview, "snapshot", json!({})).unwrap()["links"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn fork_creates_child_records_one_link_and_runs_the_first_turn() {
    let (env, _app, webview) = ready();
    env.set_out(
        &["threads", "new"],
        &format!("https://ampcode.com/threads/{NEW}\n"),
    );
    env.set_out(&["threads", "continue", NEW], "first turn done\n");
    let task = r#"Summarize $(touch PWNED); "quoted" `x`"#;
    let r = invoke(&webview, "fork", json!({ "id": A, "task": task })).unwrap();
    assert_eq!(r["child_id"], NEW, "{r}");
    assert_eq!(r["link_recorded"], true);
    assert_eq!(r["reused"], false);
    assert_eq!(r["first_turn_ok"], true);
    assert!(
        r["first_turn_output"]
            .as_str()
            .unwrap()
            .contains("first turn done")
    );

    // argv only: the prompt is one argument with the exact parent URL and task.
    assert_eq!(
        calls_of(&env, "new"),
        vec![vec!["threads".to_string(), "new".into()]]
    );
    let prompt = format!(
        "Continue the work from https://ampcode.com/threads/{A}. Read that thread first. Then: {task}"
    );
    assert_eq!(
        calls_of(&env, "continue"),
        vec![vec![
            "threads".to_string(),
            "continue".into(),
            NEW.into(),
            "-x".into(),
            prompt
        ]]
    );
    assert!(!env.dir.path().join("PWNED").exists());
    assert!(!std::path::Path::new("PWNED").exists());

    let links = fork_links(&webview);
    assert_eq!(
        links,
        vec![json!({ "from_id": A, "to_id": NEW, "kind": "fork", "source": "local" })]
    );
}

#[test]
fn fork_keeps_child_and_link_when_the_first_turn_fails_and_a_retry_reuses_the_child() {
    let (env, _app, webview) = ready();
    env.set_out(
        &["threads", "new"],
        &format!("https://ampcode.com/threads/{NEW}\n"),
    );
    env.set_out(&["threads", "continue", NEW], "second try done\n");
    env.set_code(&["threads", "continue", NEW], Some(1));
    let r = invoke(&webview, "fork", json!({ "id": A, "task": "task one" })).unwrap();
    assert_eq!(r["child_id"], NEW, "{r}");
    assert_eq!(r["link_recorded"], true);
    assert_eq!(r["first_turn_ok"], false);
    assert!(
        r["first_turn_error"].as_str().unwrap().contains("failed"),
        "{r}"
    );
    assert_eq!(fork_links(&webview).len(), 1);

    // The same fork again: no new thread; the first turn runs again in the same child.
    env.set_code(&["threads", "continue", NEW], None);
    let r = invoke(&webview, "fork", json!({ "id": A, "task": "task one" })).unwrap();
    assert_eq!(r["child_id"], NEW, "{r}");
    assert_eq!(r["reused"], true);
    assert_eq!(r["first_turn_ok"], true);
    assert_eq!(calls_of(&env, "new").len(), 1, "no duplicate thread");
    assert_eq!(calls_of(&env, "continue").len(), 2);
    assert_eq!(fork_links(&webview).len(), 1, "no duplicate link");
}

#[test]
fn fork_first_turn_is_bounded() {
    let env = Env::new();
    env.write_lists("", &[item(A)], &[item(A)]);
    env.write_export(A, "idle", None);
    let mut config = env.config();
    config.turn_timeout = Duration::from_millis(800);
    let (_app, webview) = mock_app(config);
    invoke(&webview, "sync_now", json!({})).unwrap();
    wait(&webview, |s| {
        s["threads"].as_array().is_some_and(|t| t.len() == 1)
    });
    env.set_out(
        &["threads", "new"],
        &format!("https://ampcode.com/threads/{NEW}\n"),
    );
    env.set_out(&["threads", "continue", NEW], "never\n");
    env.set_sleep(&["threads", "continue", NEW], 30);
    let start = Instant::now();
    let r = invoke(&webview, "fork", json!({ "id": A, "task": "slow" })).unwrap();
    assert!(start.elapsed() < Duration::from_secs(10));
    assert_eq!(r["child_id"], NEW);
    assert_eq!(r["link_recorded"], true);
    assert_eq!(r["first_turn_ok"], false);
    assert!(
        r["first_turn_error"]
            .as_str()
            .unwrap()
            .contains("timed out"),
        "{r}"
    );
}

#[test]
fn fork_rejects_bad_input_and_a_missing_new_id_without_a_link() {
    let (env, _app, webview) = ready();
    for body in [
        json!({ "id": "T-aa;rm -rf /", "task": "x" }),
        json!({ "id": "T-eeee0009", "task": "x" }),
        json!({ "id": A, "task": "   " }),
    ] {
        assert!(invoke(&webview, "fork", body.clone()).is_err(), "{body}");
    }
    assert!(calls_of(&env, "new").is_empty());
    env.set_out(&["threads", "new"], "no id here\n");
    assert!(invoke(&webview, "fork", json!({ "id": A, "task": "x" })).is_err());
    assert!(calls_of(&env, "continue").is_empty());
    assert!(fork_links(&webview).is_empty());
}

#[test]
fn spawn_requires_a_freshly_checked_idle_parent() {
    let (env, _app, webview) = ready();
    // The cache says idle; Amp now says running_tools.
    env.write_export(A, "running_tools", None);
    let err = invoke(&webview, "spawn_from", json!({ "id": A, "task": "x" })).unwrap_err();
    assert!(err.as_str().unwrap().contains("idle"), "{err}");
    assert!(calls_of(&env, "continue").is_empty());
}

#[test]
fn spawn_invokes_the_parent_then_reports_the_amp_recorded_child() {
    let (env, _app, webview) = ready();
    // After the parent's turn, Amp lists a new thread whose parent is A.
    env.write_lists(
        ".spawned",
        &[item(A), item(B), item(Z), item(SPAWNED)],
        &[item(A), item(B), item(SPAWNED)],
    );
    env.write_export(SPAWNED, "idle", Some(A));
    env.on_call_switch_lists(&["threads", "continue", A], ".spawned");
    env.set_out(&["threads", "continue", A], "created a thread\n");
    let task = "write the README";
    let r = invoke(&webview, "spawn_from", json!({ "id": A, "task": task })).unwrap();
    assert_eq!(r["children"], json!([SPAWNED]), "{r}");
    let prompt =
        format!("Create a new thread for this task: {task}. Give it the relevant context.");
    assert_eq!(
        calls_of(&env, "continue"),
        vec![vec![
            "threads".to_string(),
            "continue".into(),
            A.into(),
            "-x".into(),
            prompt
        ]]
    );
    let snap = invoke(&webview, "snapshot", json!({})).unwrap();
    let child = snap["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == SPAWNED)
        .unwrap()
        .clone();
    assert_eq!(child["parent_id"], A, "parent from Amp metadata");
    assert!(
        snap["links"].as_array().unwrap().is_empty(),
        "spawn never writes a link"
    );
}

#[test]
fn spawn_reports_no_child_when_amp_records_none() {
    let (env, _app, webview) = ready();
    env.set_out(&["threads", "continue", A], "I cannot create threads\n");
    let r = invoke(&webview, "spawn_from", json!({ "id": A, "task": "x" })).unwrap();
    assert_eq!(r["children"], json!([]), "{r}");
    assert!(r["first_turn_output"].as_str().unwrap().contains("cannot"));
    assert!(fork_links(&webview).is_empty());
}
