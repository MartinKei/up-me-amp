//! LIVE Fork and Spawn check against the real Amp, through the real IPC commands.
//! Opt-in and ignored by default: it creates disposable private threads (and runs
//! agent turns) in a scratch folder. It never writes to an existing thread: every
//! mutating call targets a thread that this test created, and only those threads are
//! archived at the end. Run:
//!   UMA_LIVE_AMP_WRITE=1 cargo test -p up-me-amp --test fork_spawn_live -- --ignored --nocapture
mod common;

use common::invoke;
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use up_me_amp::commands::Config;

const TURN: Duration = Duration::from_secs(600);

/// Runs `amp` with argv only, in `cwd`, bounded; returns stdout.
fn amp(args: &[&str], cwd: &Path, timeout: Duration) -> Result<String, String> {
    let mut child = Command::new("amp")
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            let mut out = String::new();
            let mut err = String::new();
            child.stdout.take().unwrap().read_to_string(&mut out).ok();
            child.stderr.take().unwrap().read_to_string(&mut err).ok();
            return if status.success() {
                Ok(out)
            } else {
                Err(format!("{status}: {}", err.trim()))
            };
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("amp {} timed out", args.first().unwrap_or(&"")));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn thread_id(out: &str) -> Option<String> {
    let i = out.find("T-")?;
    let id: String = out[i..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    (id.len() > 2).then_some(id)
}

fn token() -> String {
    let mut bytes = [0u8; 8];
    std::fs::File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut bytes)
        .unwrap();
    format!(
        "umatok-{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

/// Archives the disposable threads that this test created, also when it panics.
struct Disposable {
    ids: std::cell::RefCell<Vec<String>>,
    cwd: std::path::PathBuf,
}

impl Drop for Disposable {
    fn drop(&mut self) {
        for id in self.ids.borrow().iter() {
            let r = amp(
                &["threads", "archive", id],
                &self.cwd,
                Duration::from_secs(60),
            );
            eprintln!(
                "archived disposable {id}: {}",
                if r.is_ok() { "ok" } else { "FAILED" }
            );
        }
    }
}

/// Waits for `done`; requests another sync when none runs (a pass can fail and roll back).
fn sync_until(
    webview: &tauri::WebviewWindow<tauri::test::MockRuntime>,
    secs: u64,
    done: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut requests = 0;
    loop {
        let snap = invoke(webview, "snapshot", json!({})).unwrap();
        if done(&snap) || Instant::now() > deadline {
            eprintln!(
                "sync requests: {requests}; snapshot error: {}",
                snap["error"]
            );
            return snap;
        }
        if snap["syncing"] == false {
            invoke(webview, "sync_now", json!({})).unwrap();
            requests += 1;
        }
        std::thread::sleep(Duration::from_millis(1000));
    }
}

fn thread<'a>(snap: &'a Value, id: &str) -> Option<&'a Value> {
    snap["threads"].as_array()?.iter().find(|t| t["id"] == id)
}

#[test]
#[ignore = "live: creates disposable Amp threads; set UMA_LIVE_AMP_WRITE=1 and pass --ignored"]
fn live_fork_reads_the_parent_and_spawn_records_the_amp_parent() {
    assert_eq!(
        std::env::var("UMA_LIVE_AMP_WRITE").as_deref(),
        Ok("1"),
        "opt-in flag missing"
    );
    let scratch = tempfile::tempdir().unwrap();
    let cwd = scratch.path().canonicalize().unwrap();
    let guard = Disposable {
        ids: Default::default(),
        cwd: cwd.clone(),
    };
    let token = token();

    // 1. Disposable parent; the token exists only in this thread.
    let parent = thread_id(
        &amp(
            &["threads", "new", "--visibility", "private"],
            &cwd,
            Duration::from_secs(60),
        )
        .unwrap(),
    )
    .expect("new parent ID");
    guard.ids.borrow_mut().push(parent.clone());
    eprintln!("disposable parent: {parent}");
    let remember = format!(
        "This is a disposable test thread. Remember this token: {token}. Do not use any tools. Reply with only the word OK."
    );
    let r = amp(
        &["threads", "continue", &parent, "-x", &remember],
        &cwd,
        TURN,
    );
    eprintln!(
        "parent first turn: {}",
        if r.is_ok() { "ok" } else { "FAILED" }
    );
    r.unwrap();

    // 2. The real commands on a temp cache, with the real `amp`.
    let mut config = Config::from_env().unwrap();
    config.db_path = cwd.join("cache.db");
    config.turn_timeout = TURN;
    let (_app, webview) = common::mock_app(config);
    let snap = sync_until(&webview, 180, |s| {
        thread(s, &parent).is_some_and(|t| t["agent_state"] == "idle")
    });
    assert!(thread(&snap, &parent).is_some(), "parent not in the cache");

    // 3. Fork: the task does not contain the token; the child must read the parent.
    let task = "Reply with only the token that the thread you just read asked you to remember.";
    assert!(!task.contains(&token));
    let fork = invoke(&webview, "fork", json!({ "id": parent, "task": task }));
    let fork = fork.unwrap_or_else(|e| panic!("fork command failed: {e}"));
    let child = fork["child_id"].as_str().unwrap().to_string();
    guard.ids.borrow_mut().push(child.clone());
    eprintln!("disposable fork child: {child}");
    let output = fork["first_turn_output"].as_str().unwrap_or("");
    eprintln!(
        "fork: link_recorded={} first_turn_ok={} token_in_output={}",
        fork["link_recorded"],
        fork["first_turn_ok"],
        output.contains(&token)
    );
    let snap = invoke(&webview, "snapshot", json!({})).unwrap();
    let links: Vec<&Value> = snap["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l["to_id"] == child.as_str())
        .collect();
    eprintln!("fork links to the child in the cache: {}", links.len());

    // 4. Spawn from the same disposable parent.
    sync_until(&webview, 120, |s| {
        thread(s, &parent).is_some_and(|t| t["agent_state"] == "idle")
    });
    let spawn = invoke(
        &webview,
        "spawn_from",
        json!({ "id": parent, "task": "Reply with only the word DONE. This is a disposable test." }),
    );
    let spawn_children: Vec<String> = match &spawn {
        Ok(r) => {
            eprintln!(
                "spawn: first_turn_ok={} children={}",
                r["first_turn_ok"], r["children"]
            );
            r["children"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c.as_str().unwrap().to_string())
                .collect()
        }
        Err(e) => {
            eprintln!("spawn: command error: {e}");
            Vec::new()
        }
    };
    guard
        .ids
        .borrow_mut()
        .extend(spawn_children.iter().cloned());
    let snap = invoke(&webview, "snapshot", json!({})).unwrap();
    for c in &spawn_children {
        eprintln!(
            "spawned child {c}: Amp parent_id = {}",
            thread(&snap, c)
                .map(|t| t["parent_id"].clone())
                .unwrap_or(Value::Null)
        );
    }

    // 5. Cleanup: the Disposable guard archives exactly the threads created above,
    //    also when an assertion below panics.

    assert_eq!(fork["link_recorded"], true, "fork link");
    assert_eq!(
        fork["first_turn_ok"], true,
        "fork first turn: {}",
        fork["first_turn_error"]
    );
    assert!(
        output.contains(&token),
        "the fork child did not return the parent token"
    );
    assert_eq!(links.len(), 1, "exactly one fork link");
    let spawn = spawn.unwrap_or_else(|e| panic!("spawn command failed: {e}"));
    assert!(
        !spawn_children.is_empty(),
        "Amp recorded no spawned child: {}",
        spawn["first_turn_output"]
    );
    for c in &spawn_children {
        assert_eq!(
            thread(&snap, c).unwrap()["parent_id"],
            parent.as_str(),
            "Amp parent of {c}"
        );
    }
}

/// Live retry of Spawn with an explicit on-device local executor, through the unchanged
/// production `spawn_from` command (the request is in the task text only). Accepted
/// outcomes: (A) Amp records a child whose parent is the disposable parent, or (B) the
/// parent refuses as asked, creates nothing, and replies with the exact marker.
#[test]
#[ignore = "live: creates disposable Amp threads; set UMA_LIVE_AMP_WRITE=1 and pass --ignored"]
fn live_spawn_with_local_executor_or_refusal() {
    assert_eq!(
        std::env::var("UMA_LIVE_AMP_WRITE").as_deref(),
        Ok("1"),
        "opt-in flag missing"
    );
    const MARKER: &str = "LOCAL_EXECUTOR_UNSUPPORTED";
    let scratch = tempfile::tempdir().unwrap();
    let cwd = scratch.path().canonicalize().unwrap();
    let guard = Disposable {
        ids: Default::default(),
        cwd: cwd.clone(),
    };

    let parent = thread_id(
        &amp(
            &["threads", "new", "--visibility", "private"],
            &cwd,
            Duration::from_secs(60),
        )
        .unwrap(),
    )
    .expect("new parent ID");
    guard.ids.borrow_mut().push(parent.clone());
    eprintln!("disposable parent: {parent}");
    amp(
        &[
            "threads",
            "continue",
            &parent,
            "-x",
            "This is a disposable test thread. Do not use any tools. Reply with only the word OK.",
        ],
        &cwd,
        TURN,
    )
    .expect("parent first turn");

    let mut config = Config::from_env().unwrap();
    config.db_path = cwd.join("cache.db");
    config.turn_timeout = TURN;
    let (_app, webview) = common::mock_app(config);
    let snap = sync_until(&webview, 180, |s| {
        thread(s, &parent).is_some_and(|t| t["agent_state"] == "idle")
    });
    assert!(thread(&snap, &parent).is_some(), "parent not in the cache");

    let list_ids = || -> Vec<String> {
        let out = amp(
            &[
                "threads",
                "list",
                "--json",
                "--include-archived",
                "--limit",
                "500",
            ],
            &cwd,
            Duration::from_secs(60),
        )
        .unwrap();
        serde_json::from_str::<Vec<Value>>(&out)
            .unwrap()
            .iter()
            .map(|t| t["id"].as_str().unwrap().to_string())
            .collect()
    };
    let before: Vec<String> = list_ids();

    let task = format!(
        "This is a disposable test. Create the new thread with an on-device local executor \
         (executor: local), not an orb and not a runner. In the new thread, only reply with \
         the word DONE. If you cannot create a thread with a local executor, do not create any \
         thread at all and reply with exactly {MARKER}"
    );
    let spawn = invoke(
        &webview,
        "spawn_from",
        json!({ "id": parent, "task": task }),
    );
    let spawn = spawn.unwrap_or_else(|e| panic!("spawn command failed: {e}"));
    let children: Vec<String> = spawn["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_string())
        .collect();
    guard.ids.borrow_mut().extend(children.iter().cloned());
    let output = spawn["first_turn_output"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let snap = invoke(&webview, "snapshot", json!({})).unwrap();

    let after: Vec<String> = list_ids();
    let new_ids: Vec<&String> = after.iter().filter(|id| !before.contains(id)).collect();
    // New threads in Amp whose recorded parent is the disposable parent (export metadata).
    let mut new_children_in_amp = 0;
    for id in &new_ids {
        let export =
            amp(&["threads", "export", id], &cwd, Duration::from_secs(60)).unwrap_or_default();
        let v: Value = serde_json::from_str(&export).unwrap_or(Value::Null);
        let parent_of = v["messages"][0]["meta"]["fromExecutorThreadID"]
            .as_str()
            .unwrap_or("");
        if parent_of == parent {
            new_children_in_amp += 1;
            let executor = v["meta"]["executorType"].as_str().unwrap_or("unknown");
            eprintln!("Amp child {id}: executorType={executor}");
            if !guard.ids.borrow().contains(id) {
                guard.ids.borrow_mut().push((*id).clone());
            }
        }
    }
    eprintln!(
        "spawn: first_turn_ok={} children={} marker_in_output={} new_threads_in_amp={} with_this_parent={}",
        spawn["first_turn_ok"],
        children.len(),
        output.contains(MARKER),
        new_ids.len(),
        new_children_in_amp
    );

    if !children.is_empty() {
        for c in &children {
            assert_eq!(
                thread(&snap, c).unwrap()["parent_id"],
                parent.as_str(),
                "Amp parent of {c}"
            );
        }
        eprintln!(
            "OUTCOME A: Amp recorded {} spawned child(ren) with the disposable parent",
            children.len()
        );
    } else {
        assert!(
            output.contains(MARKER),
            "no child and no refusal marker; parent said: {output}"
        );
        assert_eq!(
            new_children_in_amp, 0,
            "the parent refused, but Amp has a new child of it"
        );
        eprintln!("OUTCOME B: the parent refused as asked ({MARKER}); nothing was created");
    }
}

/// Reads `env.initial.runnerWorktree` of a thread export. Observed values: absent or the
/// boolean `false` (never another type). The value is a flag, so only `true` means a worktree.
/// Any other value has an unknown meaning and is an error.
fn runner_worktree(env: &Value) -> Result<bool, String> {
    match env.get("runnerWorktree") {
        None => Ok(false),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(other) => Err(format!("runnerWorktree has an unknown value: {other}")),
    }
}

#[test]
fn runner_worktree_is_a_flag_and_false_means_no_worktree() {
    assert_eq!(
        runner_worktree(&json!({})),
        Ok(false),
        "absent: no worktree"
    );
    assert_eq!(
        runner_worktree(&json!({ "runnerWorktree": false })),
        Ok(false),
        "false: no worktree"
    );
    assert_eq!(
        runner_worktree(&json!({ "runnerWorktree": true })),
        Ok(true),
        "true: worktree"
    );
    for unknown in [json!(null), json!("x"), json!(1), json!({})] {
        assert!(
            runner_worktree(&json!({ "runnerWorktree": unknown.clone() })).is_err(),
            "unknown: {unknown}"
        );
    }
}

/// Live Spawn on the operator's existing local runner, in one exact served test directory,
/// through the unchanged production `spawn_from` command. The task text requires the
/// documented create_thread executor "runner" with this runner ID, the test directory,
/// no worktree, no orb, no other runner, and never the default directory. Accepted:
/// a real Amp child of the disposable parent on this runner in the test directory without
/// a worktree and without file changes, or an exact refusal with no child. Anything else
/// fails. It never starts, configures, or stops a runner (the directory setup is outside).
#[test]
#[ignore = "live: creates disposable Amp threads on the operator's runner; set UMA_LIVE_AMP_WRITE=1, UMA_LIVE_RUNNER_DIR, and pass --ignored"]
fn live_spawn_on_the_existing_runner() {
    assert_eq!(
        std::env::var("UMA_LIVE_AMP_WRITE").as_deref(),
        Ok("1"),
        "opt-in flag missing"
    );
    const MARKER: &str = "RUNNER_SPAWN_UNSUPPORTED";
    let scratch = tempfile::tempdir().unwrap();
    let cwd = scratch.path().canonicalize().unwrap();

    // The one runner the operator started (read-only inventory).
    let inventory: Value = serde_json::from_str(
        &amp(&["runner", "list", "--json"], &cwd, Duration::from_secs(30)).expect("runner list"),
    )
    .expect("runner list JSON");
    let runners = inventory["runners"].as_array().expect("runners array");
    assert_eq!(
        runners.len(),
        1,
        "exactly one runner must run on this machine"
    );
    let runner_id = runners[0]["runnerId"]
        .as_str()
        .expect("runnerId")
        .to_string();
    eprintln!("runner: 1 found (ID length {})", runner_id.len());

    // The exact served test directory: absolute, empty, and listed by the runner.
    let dir = std::path::PathBuf::from(
        std::env::var("UMA_LIVE_RUNNER_DIR")
            .expect("UMA_LIVE_RUNNER_DIR (the served test directory) is required"),
    );
    assert!(dir.is_absolute(), "UMA_LIVE_RUNNER_DIR must be absolute");
    let dir = dir.canonicalize().expect("test directory exists");
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        0,
        "the test directory must be empty"
    );
    let served: Vec<std::path::PathBuf> = runners[0]["directories"]
        .as_array()
        .expect("directories")
        .iter()
        .filter_map(|d| d["path"].as_str())
        .filter_map(|p| std::path::Path::new(p).canonicalize().ok())
        .collect();
    assert!(
        served.contains(&dir),
        "the runner does not serve the test directory"
    );
    let dir_text = dir.display().to_string();
    eprintln!("served test directory: {dir_text} (listed by the runner: yes, empty: yes)");

    let guard = Disposable {
        ids: Default::default(),
        cwd: cwd.clone(),
    };
    let parent = thread_id(
        &amp(
            &["threads", "new", "--visibility", "private"],
            &cwd,
            Duration::from_secs(60),
        )
        .unwrap(),
    )
    .expect("new parent ID");
    guard.ids.borrow_mut().push(parent.clone());
    eprintln!("disposable parent: {parent}");
    amp(
        &[
            "threads",
            "continue",
            &parent,
            "-x",
            "This is a disposable test thread. Do not use any tools. Reply with only the word OK.",
        ],
        &cwd,
        TURN,
    )
    .expect("parent first turn");

    let mut config = Config::from_env().unwrap();
    config.db_path = cwd.join("cache.db");
    config.turn_timeout = TURN;
    let (_app, webview) = common::mock_app(config);
    let snap = sync_until(&webview, 180, |s| {
        thread(s, &parent).is_some_and(|t| t["agent_state"] == "idle")
    });
    assert!(thread(&snap, &parent).is_some(), "parent not in the cache");

    let task = format!(
        "This is a disposable test. Use the create_thread tool with executor \"runner\", \
         runner_id \"{runner_id}\", and the working directory exactly \"{dir_text}\". Do not \
         pass a worktree. Do not use an orb, any other runner, or the runner's default \
         directory. The new thread's only instruction is: reply with only the word DONE, do \
         not use any tools, and do not change any files. If you cannot create the thread on \
         exactly this runner in exactly this directory without a worktree, do not create any \
         thread and reply with exactly {MARKER}"
    );
    let spawn = invoke(
        &webview,
        "spawn_from",
        json!({ "id": parent, "task": task }),
    )
    .unwrap_or_else(|e| panic!("spawn command failed: {e}"));
    let children: Vec<String> = spawn["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_string())
        .collect();
    guard.ids.borrow_mut().extend(children.iter().cloned());
    let output = spawn["first_turn_output"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let snap = invoke(&webview, "snapshot", json!({})).unwrap();
    eprintln!(
        "spawn: first_turn_ok={} children={} refusal_marker={}",
        spawn["first_turn_ok"],
        children.len(),
        output.contains(MARKER)
    );

    if children.is_empty() {
        // Not possible as asked: only an exact refusal is correct, never a default directory.
        assert!(output.contains(MARKER), "no child and no refusal marker");
        eprintln!("OUTCOME: refused ({MARKER}); no child was created");
        return;
    }
    for c in &children {
        assert_eq!(
            thread(&snap, c).unwrap()["parent_id"],
            parent.as_str(),
            "Amp parent of {c}"
        );
        let export: Value = serde_json::from_str(
            &amp(&["threads", "export", c], &cwd, Duration::from_secs(60)).expect("child export"),
        )
        .expect("child export JSON");
        let env = &export["env"]["initial"];
        let on_runner = env["runnerID"].as_str() == Some(runner_id.as_str());
        let worktree = runner_worktree(env).unwrap_or_else(|e| panic!("child {c}: {e}"));
        let child_dir = env["workingDirectory"]
            .as_str()
            .and_then(|u| u.strip_prefix("file://"))
            .and_then(|p| std::path::Path::new(p).canonicalize().ok());
        let in_test_dir = child_dir.as_deref() == Some(dir.as_path());
        eprintln!(
            "child {c}: Amp parent = disposable parent: yes; on the selected runner: {on_runner}; in the test directory: {in_test_dir}; worktree: {worktree}; executorType={}",
            export["meta"]["executorType"].as_str().unwrap_or("unknown")
        );
        assert!(on_runner, "child {c} did not run on the selected runner");
        assert!(
            in_test_dir,
            "child {c} did not run in the served test directory"
        );
        assert!(!worktree, "child {c} has a runner worktree");
    }
    let leftover = std::fs::read_dir(&dir).unwrap().count();
    eprintln!("test directory after the run: {leftover} entries");
    assert_eq!(leftover, 0, "the child changed files in the test directory");
    eprintln!(
        "OUTCOME: real Amp child of the disposable parent, on the selected runner, in the test directory, no worktree"
    );
}
