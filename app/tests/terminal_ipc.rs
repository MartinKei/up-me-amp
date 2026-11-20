//! Phase 4 "Open terminal" at the Tauri IPC boundary: a fake `herdr` (which registers the
//! worktrees it creates), a fake `open`, a fake `amp`, and real Git repositories in temp
//! folders. No real herdr session, no GUI input.
mod common;

use common::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const R: &str = "T-aaaa0001-0000-0000-0000-0000000000a1"; // source checkout root
const L: &str = "T-aaaa0002-0000-0000-0000-0000000000a2"; // linked worktree root
const S: &str = "T-aaaa0003-0000-0000-0000-0000000000a3"; // subfolder of the source checkout
const Q: &str = "T-aaaa0004-0000-0000-0000-0000000000a4"; // subfolder of the linked worktree
const P: &str = "T-aaaa0005-0000-0000-0000-0000000000a5"; // plain folder, not Git
const M: &str = "T-aaaa0006-0000-0000-0000-0000000000a6"; // folder does not exist

struct Fx {
    env: Env,
    src: PathBuf,
    wt: PathBuf,
    plain: PathBuf,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn listed(id: &str, dir: &Path) -> Value {
    json!({ "id": id, "title": format!("Title {id}"), "updated": T1,
            "tree": format!("file://{}", dir.display()), "messageCount": 1 })
}

fn fx() -> Fx {
    let env = Env::new();
    let base = env.dir.path().canonicalize().unwrap();
    let src = base.join("src").join("myrepo");
    std::fs::create_dir_all(src.join("sub")).unwrap();
    std::fs::write(src.join("sub").join("a.txt"), "a").unwrap();
    git(&base.join("src"), &["init", "-q", "myrepo"]);
    git(&src, &["add", "."]);
    git(&src, &["commit", "-q", "-m", "one"]);
    let wt = base.join("src").join("myrepo-wt");
    git(
        &src,
        &["worktree", "add", "-q", "-b", "feat", wt.to_str().unwrap()],
    );
    std::fs::create_dir_all(wt.join("lsub")).unwrap();
    std::fs::write(wt.join("lsub").join("b.txt"), "b").unwrap();
    git(&wt, &["add", "."]);
    git(&wt, &["commit", "-q", "-m", "two"]);
    let plain = base.join("plain");
    std::fs::create_dir_all(&plain).unwrap();

    let items = [
        listed(R, &src),
        listed(L, &wt),
        listed(S, &src.join("sub")),
        listed(Q, &wt.join("lsub")),
        listed(P, &plain),
        listed(M, &base.join("gone")),
    ];
    env.write_lists("", &items, &items);
    for id in [R, L, S, Q, P, M] {
        env.write_export(id, "idle", None);
    }
    env.herdr_fixture(
        "status.json",
        r#"{"status":"running","running":true,"compatible":true}"#,
    );
    let f = Fx {
        env,
        src,
        wt,
        plain,
    };
    f.worktrees(None);
    f
}

impl Fx {
    /// The herdr worktree list for this repository; `open` = the workspace of the source root.
    fn worktrees(&self, open: Option<&str>) {
        let mut main = json!({ "path": self.src.display().to_string(), "branch": "main", "is_prunable": false });
        if let Some(ws) = open {
            main["open_workspace_id"] = json!(ws);
        }
        let body = json!({ "result": {
            "source": { "source_checkout_path": self.src.display().to_string() },
            "worktrees": [ main, { "path": self.wt.display().to_string(), "branch": "feat", "is_prunable": false } ]
        }});
        self.env.herdr_fixture("worktrees.json", &body.to_string());
    }

    fn managed(&self, id: &str) -> PathBuf {
        self.src
            .parent()
            .unwrap()
            .join("myrepo-uma-worktrees")
            .join(id)
    }
}

fn ready(
    config: up_me_amp::commands::Config,
) -> (
    tauri::App<tauri::test::MockRuntime>,
    tauri::WebviewWindow<tauri::test::MockRuntime>,
) {
    let (app, webview) = mock_app(config);
    invoke(&webview, "sync_now", json!({})).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while invoke(&webview, "snapshot", json!({})).unwrap()["threads"]
        .as_array()
        .unwrap()
        .len()
        < 6
    {
        assert!(Instant::now() < deadline, "sync did not finish");
        std::thread::sleep(Duration::from_millis(50));
    }
    (app, webview)
}

fn calls(env: &Env, verb: &str, sub: &str) -> Vec<Vec<String>> {
    env.herdr_argv()
        .into_iter()
        .filter(|a| {
            a.first().map(String::as_str) == Some(verb) && a.get(1).map(String::as_str) == Some(sub)
        })
        .collect()
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn d(p: &Path) -> String {
    p.display().to_string()
}

#[test]
fn without_herdr_the_configured_terminal_opens_the_canonical_folder() {
    let f = fx();
    let mut config = f.env.config();
    config.herdr_bin = None;
    config.terminal_app = "iTerm".into();
    let (_app, webview) = ready(config);
    let r = invoke(&webview, "open_terminal", json!({ "id": S })).unwrap();
    assert_eq!(r["route"], "terminal", "{r}");
    assert_eq!(
        f.env.open_calls(),
        vec![s(&["-a", "iTerm", &d(&f.src.join("sub"))])]
    );
    assert!(f.env.herdr_argv().is_empty());
}

#[test]
fn a_herdr_status_that_is_not_running_or_fails_is_not_a_healthy_session() {
    for (label, status, code) in [
        (
            "not running, exit 0",
            Some(r#"{"status":"not_running","running":false,"compatible":null}"#),
            None,
        ),
        (
            "running but incompatible",
            Some(r#"{"status":"running","running":true,"compatible":false}"#),
            None,
        ),
        ("status command fails", None, Some("1")),
        ("not JSON", Some("garbage"), None),
    ] {
        let f = fx();
        if let Some(body) = status {
            f.env.herdr_fixture("status.json", body);
        }
        if let Some(c) = code {
            f.env.herdr_fixture("status.code", c);
        }
        let (_app, webview) = ready(f.env.config());
        let r = invoke(&webview, "open_terminal", json!({ "id": R })).unwrap();
        assert_eq!(r["route"], "terminal", "{label}: {r}");
        assert_eq!(
            f.env.open_calls(),
            vec![s(&["-a", "Terminal", &d(&f.src)])],
            "{label}"
        );
        let other: Vec<_> = f
            .env
            .herdr_argv()
            .into_iter()
            .filter(|a| a.first().map(String::as_str) != Some("status"))
            .collect();
        assert!(
            other.is_empty(),
            "{label}: only the status was asked: {other:?}"
        );
    }
}

#[test]
fn a_registered_root_with_a_workspace_is_focused() {
    let f = fx();
    f.worktrees(Some("w1"));
    let (_app, webview) = ready(f.env.config());
    let r = invoke(&webview, "open_terminal", json!({ "id": R })).unwrap();
    assert_eq!(r["route"], "focus", "{r}");
    assert_eq!(r["workspace_id"], "w1");
    assert_eq!(
        calls(&f.env, "workspace", "focus"),
        vec![s(&["workspace", "focus", "w1"])]
    );
    assert!(calls(&f.env, "worktree", "open").is_empty());
    assert!(calls(&f.env, "worktree", "create").is_empty());
}

#[test]
fn a_registered_linked_root_opens_from_the_source_checkout() {
    let f = fx();
    let (_app, webview) = ready(f.env.config());
    let r = invoke(&webview, "open_terminal", json!({ "id": L })).unwrap();
    assert_eq!(r["route"], "open_worktree", "{r}");
    assert_eq!(
        calls(&f.env, "worktree", "open"),
        vec![s(&[
            "worktree",
            "open",
            "--cwd",
            &d(&f.src),
            "--path",
            &d(&f.wt),
            "--focus"
        ])],
        "--cwd is the source checkout, never the linked worktree"
    );
    assert!(calls(&f.env, "worktree", "create").is_empty());
}

#[test]
fn a_git_subfolder_creates_the_managed_worktree_from_the_thread_head() {
    let f = fx();
    let (_app, webview) = ready(f.env.config());
    let head = git(&f.src.join("sub"), &["rev-parse", "HEAD"]);
    let r = invoke(&webview, "open_terminal", json!({ "id": S })).unwrap();
    assert_eq!(r["route"], "create_worktree", "{r}");
    let managed = f.managed(S);
    assert_eq!(r["path"], d(&managed));
    assert_eq!(
        calls(&f.env, "worktree", "create"),
        vec![s(&[
            "worktree",
            "create",
            "--cwd",
            &d(&f.src),
            "--branch",
            &format!("uma/{S}"),
            "--base",
            &head,
            "--path",
            &d(&managed),
            "--focus",
        ])]
    );
}

#[test]
fn a_subfolder_of_a_linked_worktree_uses_that_checkouts_head_and_the_source_checkout() {
    let f = fx();
    let (_app, webview) = ready(f.env.config());
    let linked_head = git(&f.wt.join("lsub"), &["rev-parse", "HEAD"]);
    assert_ne!(
        linked_head,
        git(&f.src, &["rev-parse", "HEAD"]),
        "fixture: different commits"
    );
    let r = invoke(&webview, "open_terminal", json!({ "id": Q })).unwrap();
    assert_eq!(r["route"], "create_worktree", "{r}");
    let call = &calls(&f.env, "worktree", "create")[0];
    let arg = |flag: &str| call[call.iter().position(|a| a == flag).unwrap() + 1].clone();
    assert_eq!(arg("--cwd"), d(&f.src));
    assert_eq!(arg("--base"), linked_head);
    assert_eq!(arg("--path"), d(&f.managed(Q)));
}

#[test]
fn a_repeat_reuses_the_managed_worktree() {
    let f = fx();
    let (_app, webview) = ready(f.env.config());
    let first = invoke(&webview, "open_terminal", json!({ "id": S })).unwrap();
    assert_eq!(first["route"], "create_worktree", "{first}");
    let again = invoke(&webview, "open_terminal", json!({ "id": S })).unwrap();
    assert_eq!(again["route"], "focus", "{again}");
    assert_eq!(again["workspace_id"], "wnew1");
    assert_eq!(calls(&f.env, "worktree", "create").len(), 1);
}

#[test]
fn concurrent_requests_create_one_managed_worktree() {
    let f = fx();
    f.env.herdr_fixture("create.sleep", "1");
    let (_app, webview) = ready(f.env.config());
    let (a, b) = (webview.clone(), webview.clone());
    let ta = std::thread::spawn(move || invoke(&a, "open_terminal", json!({ "id": S })).unwrap());
    let tb = std::thread::spawn(move || invoke(&b, "open_terminal", json!({ "id": S })).unwrap());
    let mut routes = vec![
        ta.join().unwrap()["route"].clone(),
        tb.join().unwrap()["route"].clone(),
    ];
    routes.sort_by_key(|r| r.to_string());
    assert_eq!(routes, vec![json!("create_worktree"), json!("focus")]);
    assert_eq!(
        calls(&f.env, "worktree", "create").len(),
        1,
        "exactly one worktree"
    );
}

#[test]
fn an_existing_unregistered_managed_path_is_never_overwritten() {
    let f = fx();
    let managed = f.managed(S);
    std::fs::create_dir_all(&managed).unwrap();
    std::fs::write(managed.join("keep.txt"), "keep").unwrap();
    let (_app, webview) = ready(f.env.config());
    let err = invoke(&webview, "open_terminal", json!({ "id": S })).unwrap_err();
    assert!(err.as_str().unwrap().contains("already exists"), "{err}");
    assert!(calls(&f.env, "worktree", "create").is_empty());
    assert_eq!(
        std::fs::read_to_string(managed.join("keep.txt")).unwrap(),
        "keep"
    );
}

#[test]
fn a_plain_folder_uses_the_configured_terminal_without_any_workspace() {
    let f = fx();
    let (_app, webview) = ready(f.env.config());
    let r = invoke(&webview, "open_terminal", json!({ "id": P })).unwrap();
    assert_eq!(r["route"], "terminal", "{r}");
    assert_eq!(
        f.env.open_calls(),
        vec![s(&["-a", "Terminal", &d(&f.plain)])]
    );
    let other: Vec<_> = f
        .env
        .herdr_argv()
        .into_iter()
        .filter(|a| a.first().map(String::as_str) != Some("status"))
        .collect();
    assert!(
        other.is_empty(),
        "no herdr workspace or worktree call: {other:?}"
    );
}

#[test]
fn herdr_list_or_parse_errors_in_a_git_repo_fail_safely() {
    for (label, setup) in [
        ("list fails", "code"),
        ("list is not JSON", "garbage"),
        ("list has no source checkout", "nosource"),
    ] {
        let f = fx();
        match setup {
            "code" => f.env.herdr_fixture("worktrees.code", "1"),
            "garbage" => f.env.herdr_fixture("worktrees.json", "garbage"),
            _ => f
                .env
                .herdr_fixture("worktrees.json", r#"{"result":{"worktrees":[]}}"#),
        }
        let (_app, webview) = ready(f.env.config());
        assert!(
            invoke(&webview, "open_terminal", json!({ "id": S })).is_err(),
            "{label}"
        );
        assert!(calls(&f.env, "worktree", "create").is_empty(), "{label}");
        assert!(calls(&f.env, "worktree", "open").is_empty(), "{label}");
        assert!(
            f.env.open_calls().is_empty(),
            "{label}: no fallback to a terminal"
        );
    }
}

#[test]
fn a_missing_folder_or_bad_id_opens_nothing() {
    let f = fx();
    let (_app, webview) = ready(f.env.config());
    let err = invoke(&webview, "open_terminal", json!({ "id": M })).unwrap_err();
    assert!(err.as_str().unwrap().contains("does not exist"), "{err}");
    assert!(
        invoke(
            &webview,
            "open_terminal",
            json!({ "id": "T-aa;open -a Calculator" })
        )
        .is_err()
    );
    assert!(f.env.herdr_argv().is_empty());
    assert!(f.env.open_calls().is_empty());
}

#[test]
fn a_symlinked_managed_parent_into_an_unrelated_checkout_fails_safely() {
    let f = fx();
    // An unrelated checkout, and the managed parent as a symlink into it.
    let unrelated = f.src.parent().unwrap().parent().unwrap().join("unrelated");
    std::fs::create_dir_all(unrelated.join("inner")).unwrap();
    git(&unrelated, &["init", "-q"]);
    let parent = f.src.parent().unwrap().join("myrepo-uma-worktrees");
    std::os::unix::fs::symlink(unrelated.join("inner"), &parent).unwrap();
    let (_app, webview) = ready(f.env.config());
    let err = invoke(&webview, "open_terminal", json!({ "id": S })).unwrap_err();
    assert!(
        err.as_str().unwrap().contains("not a plain folder"),
        "{err}"
    );
    assert!(calls(&f.env, "worktree", "create").is_empty());
    assert_eq!(
        std::fs::read_dir(unrelated.join("inner")).unwrap().count(),
        0,
        "the unrelated checkout is unchanged"
    );
    assert!(
        std::fs::symlink_metadata(&parent)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link is kept"
    );
}

#[test]
fn a_dangling_symlink_at_the_managed_path_is_never_replaced() {
    let f = fx();
    let managed = f.managed(S);
    std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(f.src.parent().unwrap().join("nowhere"), &managed).unwrap();
    assert!(
        !managed.exists(),
        "fixture: exists() does not see a dangling link"
    );
    let (_app, webview) = ready(f.env.config());
    let err = invoke(&webview, "open_terminal", json!({ "id": S })).unwrap_err();
    assert!(err.as_str().unwrap().contains("already exists"), "{err}");
    assert!(calls(&f.env, "worktree", "create").is_empty());
    assert!(
        std::fs::symlink_metadata(&managed)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the link is kept"
    );
}
