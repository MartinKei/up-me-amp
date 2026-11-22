//! "Find in Herdr" at the Tauri IPC boundary with a fake `herdr`: the menu item appears only
//! for a live local Herdr pane whose Amp agent reports exactly this thread (opt-in Amp plugin
//! token `amp_thread`), and the click revalidates, then focuses that pane. Never creates a
//! terminal, never sends keys or prompts, never reads pane text.
mod common;

use common::*;
use serde_json::{Value, json};

const A: &str = "T-aaaa0001-0000-0000-0000-0000000000a1";
const B: &str = "T-bbbb0002-0000-0000-0000-0000000000b2";
const RUNNING: &str = r#"{"running":true,"compatible":true}"#;

fn agent(pane: &str, agent: &str, thread: Option<&str>, focused: bool) -> Value {
    let tokens = thread
        .map(|t| json!({ "amp_thread": t }))
        .unwrap_or(Value::Null);
    json!({ "pane_id": pane, "agent": agent, "tokens": tokens, "focused": focused,
            "terminal_id": "t", "workspace_id": "w1", "tab_id": "w1:t1",
            "agent_status": "idle", "revision": 1 })
}

fn agents(env: &Env, list: Vec<Value>) {
    env.herdr_fixture(
        "agents.json",
        &json!({ "id": "cli:agent:list", "result": { "type": "agent_list", "agents": list } })
            .to_string(),
    );
}

fn setup() -> Env {
    let env = Env::new();
    env.write_lists("", &[item(A), item(B)], &[item(A), item(B)]);
    for id in [A, B] {
        env.write_export(id, "idle", None);
    }
    env.herdr_fixture("status.json", RUNNING);
    env
}

fn sync_and_app(
    env: &Env,
) -> (
    tauri::App<tauri::test::MockRuntime>,
    tauri::WebviewWindow<tauri::test::MockRuntime>,
) {
    let mut conn = uma_core::db::open_writable(&env.db).unwrap();
    uma_core::sync::sync(&mut conn, &env.config().amp).unwrap();
    mock_app(env.config())
}

/// Changes the fake herdr state for one no-match case.
type Prepare = Box<dyn Fn(&Env)>;

fn matched(w: &tauri::WebviewWindow<tauri::test::MockRuntime>, id: &str) -> Value {
    invoke(w, "herdr_match", json!({ "id": id })).unwrap()
}

/// Every herdr call, without a `--session` prefix.
fn calls(env: &Env) -> Vec<String> {
    env.herdr_argv().into_iter().map(|a| a.join(" ")).collect()
}

fn read_only(env: &Env) {
    for c in calls(env) {
        assert!(
            c == "status server --json" || c == "agent list" || c.starts_with("agent focus "),
            "unexpected herdr call: {c}"
        );
    }
}

#[test]
fn the_item_shows_only_for_a_live_amp_pane_that_reports_exactly_this_thread() {
    let env = setup();
    agents(
        &env,
        vec![
            agent("w1:p1", "amp", Some(A), false),
            agent("w1:p2", "pi", Some(B), false),
        ],
    );
    let (_app, w) = sync_and_app(&env);
    assert_eq!(matched(&w, A), json!(true));
    // B's token is on a pane whose agent is not Amp: no match.
    assert_eq!(matched(&w, B), json!(false));
    read_only(&env);
    assert!(
        !calls(&env).iter().any(|c| c.starts_with("agent focus")),
        "a match check never focuses"
    );
}

#[test]
fn no_item_without_a_verified_match() {
    let env = setup();
    let (_app, w) = sync_and_app(&env);
    let cases: Vec<(&str, Prepare)> = vec![
        ("no agents", Box::new(|e| agents(e, vec![]))),
        (
            "wrong thread",
            Box::new(|e| agents(e, vec![agent("w1:p1", "amp", Some(B), true)])),
        ),
        (
            "amp pane without a token",
            Box::new(|e| agents(e, vec![agent("w1:p1", "amp", None, true)])),
        ),
        (
            "a prefix is not a match",
            Box::new(|e| agents(e, vec![agent("w1:p1", "amp", Some(&A[..20]), true)])),
        ),
        (
            "no workspace terminal (terminal_id missing)",
            Box::new(|e| {
                let mut a = agent("w1:p1", "amp", Some(A), true);
                a.as_object_mut().unwrap().remove("terminal_id");
                agents(e, vec![a]);
            }),
        ),
        (
            "no workspace terminal (terminal_id empty)",
            Box::new(|e| {
                let mut a = agent("w1:p1", "amp", Some(A), true);
                a["terminal_id"] = json!("");
                agents(e, vec![a]);
            }),
        ),
        (
            "server not running",
            Box::new(|e| {
                agents(e, vec![agent("w1:p1", "amp", Some(A), true)]);
                e.herdr_fixture("status.json", r#"{"running":false,"compatible":true}"#);
            }),
        ),
        (
            "server incompatible",
            Box::new(|e| e.herdr_fixture("status.json", r#"{"running":true,"compatible":false}"#)),
        ),
        (
            "status fails",
            Box::new(|e| {
                e.herdr_fixture("status.json", RUNNING);
                e.herdr_fixture("status.code", "1");
            }),
        ),
        (
            "agent list fails",
            Box::new(|e| {
                e.herdr_remove("status.code");
                e.herdr_fixture("agents.code", "1");
            }),
        ),
        (
            "agent list is not JSON",
            Box::new(|e| {
                e.herdr_remove("agents.code");
                e.herdr_fixture("agents.json", "not json");
            }),
        ),
    ];
    for (name, prepare) in cases {
        prepare(&env);
        assert_eq!(matched(&w, A), json!(false), "{name}");
    }
    read_only(&env);
    assert!(!calls(&env).iter().any(|c| c.starts_with("agent focus")));

    // No herdr installed: no match, no call.
    let mut config = env.config();
    config.herdr_bin = None;
    let (_app2, w2) = mock_app(config);
    assert_eq!(matched(&w2, A), json!(false));
}

#[test]
fn the_click_revalidates_and_focuses_the_exact_pane() {
    let env = setup();
    // Two panes show A: the focused one wins; otherwise the lowest pane ID.
    agents(
        &env,
        vec![
            agent("w2:p9", "amp", Some(A), false),
            agent("w1:p3", "amp", Some(A), true),
            agent("w1:p1", "amp", Some(B), false),
        ],
    );
    let (_app, w) = sync_and_app(&env);
    let out = invoke(&w, "find_in_herdr", json!({ "id": A })).unwrap();
    assert_eq!(out["pane_id"], "w1:p3", "{out}");
    agents(
        &env,
        vec![
            agent("w2:p9", "amp", Some(A), false),
            agent("w1:p7", "amp", Some(A), false),
        ],
    );
    let out = invoke(&w, "find_in_herdr", json!({ "id": A })).unwrap();
    assert_eq!(out["pane_id"], "w1:p7", "{out}");
    let focus: Vec<String> = calls(&env)
        .into_iter()
        .filter(|c| c.starts_with("agent focus"))
        .collect();
    assert_eq!(focus, vec!["agent focus w1:p3", "agent focus w1:p7"]);
    read_only(&env);
}

#[test]
fn a_closed_or_changed_pane_at_click_time_focuses_nothing() {
    let env = setup();
    agents(&env, vec![agent("w1:p1", "amp", Some(A), true)]);
    let (_app, w) = sync_and_app(&env);
    assert_eq!(matched(&w, A), json!(true));
    // The pane now shows another thread.
    agents(&env, vec![agent("w1:p1", "amp", Some(B), true)]);
    let err = invoke(&w, "find_in_herdr", json!({ "id": A })).unwrap_err();
    assert!(
        err.as_str().unwrap().contains("no live Herdr pane"),
        "{err}"
    );
    // The pane is gone.
    agents(&env, vec![]);
    assert!(invoke(&w, "find_in_herdr", json!({ "id": A })).is_err());
    // The server stopped.
    agents(&env, vec![agent("w1:p1", "amp", Some(A), true)]);
    env.herdr_fixture("status.json", r#"{"running":false,"compatible":true}"#);
    assert!(invoke(&w, "find_in_herdr", json!({ "id": A })).is_err());
    assert!(
        !calls(&env).iter().any(|c| c.starts_with("agent focus")),
        "{:?}",
        calls(&env)
    );
    // The pane closes between the check and the focus: the focus error is reported.
    env.herdr_fixture("status.json", RUNNING);
    env.herdr_fixture("focus.code", "1");
    let err = invoke(&w, "find_in_herdr", json!({ "id": A })).unwrap_err();
    assert!(err.as_str().unwrap().contains("agent focus"), "{err}");
    // An unknown thread ID is refused before any herdr call.
    let before = calls(&env).len();
    assert!(invoke(&w, "find_in_herdr", json!({ "id": "T-unknown" })).is_err());
    assert_eq!(calls(&env).len(), before);
    read_only(&env);
}
