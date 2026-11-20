mod common;

use common::{Fake, item};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Fixture {
    fake: Fake,
    dir: TempDir,
    db: PathBuf,
    config: PathBuf,
}

impl Fixture {
    fn new(tree: Option<&str>) -> Self {
        let fake = Fake::new(500);
        let threads = [
            item("T-a", "2026-01-01T00:00:00Z", tree),
            item("T-b", "2026-01-01T00:00:00Z", None),
        ];
        fake.set_lists(&threads, &threads);
        for id in ["T-a", "T-b"] {
            fake.set_export(id, "running_tools", false, None);
        }
        let dir = TempDir::new().unwrap();
        let db = dir.path().join("test.db");
        let config = dir.path().join("hooks.toml");
        Self {
            fake,
            dir,
            db,
            config,
        }
    }

    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    fn run(&self, args: &[&str], hooks: bool) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_uma"));
        cmd.args(args)
            .env("UMA_DB", &self.db)
            .env("UMA_AMP_BIN", &self.fake.bin)
            .env("UMA_AMP_TIMEOUT_MS", "10000")
            .env("HOOK_TEST_DIR", self.dir.path())
            .env("HOOK_TEST_UMA", env!("CARGO_BIN_EXE_uma"));
        if hooks {
            cmd.arg("--hooks").arg(&self.config);
        }
        cmd.output().unwrap()
    }

    fn update(&self, state: &str) {
        self.fake.set_export("T-a", state, true, None);
    }

    fn read_json(&self, name: &str) -> Value {
        serde_json::from_slice(&fs::read(self.dir.path().join(name)).unwrap()).unwrap()
    }
}

fn str_path(path: &Path) -> String {
    json!(path).to_string()
}

fn success(out: Output) {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn hook_notifies_herdr_after_commit_and_keeps_thread_data_literal() {
    let fixture = Fixture::new(Some("/work/$(touch injected)"));
    let herdr = fixture.script(
        "herdr",
        r#"
cd "$HOOK_TEST_DIR"
printf '%s\n' "$@" > args
printf '%s\n' "$AMP_THREAD_ID" "$AMP_FIELD" "$AMP_OLD" "$AMP_NEW" "$AMP_CWD" > env
cat > thread.json
"$HOOK_TEST_UMA" get "$AMP_THREAD_ID" > committed.json
printf 'called\n' >> calls
"#,
    );
    fs::write(
        &fixture.config,
        format!(
            r#"
[[hook]]
on = "agent_state:running_tools->idle"
run = {}
args = ["agent", "prompt", "test-agent", "A thread is idle"]

[[hook]]
on = "waiting_on_input:false->false"
run = {}
"#,
            str_path(&herdr),
            str_path(&herdr)
        ),
    )
    .unwrap();
    success(fixture.run(&["sync"], true));
    assert!(!fixture.dir.path().join("calls").exists());
    fixture.update("idle");
    success(fixture.run(&["sync"], false));
    assert!(!fixture.dir.path().join("calls").exists());
    fixture.update("running_tools");
    success(fixture.run(&["sync"], true));
    fixture.update("idle");
    success(fixture.run(&["sync"], true));
    success(fixture.run(&["sync"], true));
    let read = |name| fs::read_to_string(fixture.dir.path().join(name)).unwrap();
    assert_eq!(read("calls"), "called\n");
    assert_eq!(
        read("args"),
        "agent\nprompt\ntest-agent\nA thread is idle\n"
    );
    assert_eq!(
        read("env"),
        "T-a\nagent_state\nrunning_tools\nidle\n/work/$(touch injected)\n"
    );
    assert!(!fixture.dir.path().join("injected").exists());
    let payload = fixture.read_json("thread.json");
    assert_eq!(payload["agent_state"], "idle");
    assert_eq!(payload["cwd"], "/work/$(touch injected)");
    assert_eq!(payload, fixture.read_json("committed.json"));
}

#[test]
fn rolled_back_events_do_not_run_hooks() {
    let fixture = Fixture::new(None);
    let hook = fixture.script("hook", "touch \"$HOOK_TEST_DIR/called\"");
    fs::write(
        &fixture.config,
        format!(
            "[[hook]]\non = \"agent_state:running_tools->idle\"\nrun = {}\n",
            str_path(&hook)
        ),
    )
    .unwrap();
    success(fixture.run(&["sync"], true));
    fixture.update("idle");
    fixture.fake.fail(&["threads", "export", "T-b"], 1);
    assert!(!fixture.run(&["sync"], true).status.success());
    assert!(!fixture.dir.path().join("called").exists());
    fixture.fake.unfail(&["threads", "export", "T-b"]);
    success(fixture.run(&["sync"], true));
    assert!(fixture.dir.path().join("called").exists());
}

#[test]
fn hook_timeout_and_error_do_not_stop_sync_or_later_hooks() {
    let fixture = Fixture::new(None);
    let slow = fixture.script("slow", "sleep 30\ntouch \"$HOOK_TEST_DIR/too-late\"");
    let fail = fixture.script("fail", "exit 7");
    let last = fixture.script("last", "touch \"$HOOK_TEST_DIR/last-called\"");
    let config = [&slow, &fail, &last]
        .map(|path| {
            format!(
                "[[hook]]\non = \"agent_state:running_tools->idle\"\nrun = {}\ntimeout_ms = 500\n",
                str_path(path),
            )
        })
        .join("\n");
    fs::write(&fixture.config, config).unwrap();
    success(fixture.run(&["sync"], true));
    fixture.update("idle");
    let start = Instant::now();
    let sync = fixture.run(&["sync"], true);
    let log = String::from_utf8_lossy(&sync.stderr);
    assert!(log.contains("timed out"), "{log}");
    assert!(log.contains("exit status: 7"), "{log}");
    success(sync);
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(!fixture.dir.path().join("too-late").exists());
    assert!(fixture.dir.path().join("last-called").exists());
    let got = fixture.run(&["get", "T-a"], false);
    assert!(got.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&got.stdout).unwrap()["agent_state"],
        "idle"
    );
}
