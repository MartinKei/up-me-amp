#![allow(dead_code)]
//! Fake `amp` and fake `open` programs, and a mock Tauri app with the real commands.
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{App, WebviewWindow};
use tempfile::TempDir;
use uma_core::amp::Amp;
use up_me_amp::commands::{self, Config};

pub const A: &str = "T-aaaa0001-0000-0000-0000-000000000001";
pub const B: &str = "T-bbbb0002-0000-0000-0000-000000000002";
pub const Z: &str = "T-ffff0003-0000-0000-0000-000000000003";
pub const T1: &str = "2026-01-01T00:00:00.000Z";

pub struct Env {
    pub dir: TempDir,
    pub amp: PathBuf,
    pub open: PathBuf,
    pub db: PathBuf,
    pub herdr: PathBuf,
}

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

impl Env {
    pub fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let d = dir.path().display().to_string();
        let amp = dir.path().join("amp");
        // Each call: log the argv, serve the fixture named by the args, then run an
        // optional `.then` script that changes the fixtures (archive state).
        script(
            &amp,
            &format!(
                r#"d='{d}'
# `threads continue <id> -x <prompt>`: key by the ID only (a prompt can contain '/').
if [ "$1" = threads ] && [ "$2" = continue ]; then key="threads_continue_$3_"; else key=$(printf '%s_' "$@"); fi
printf '%s\n' "$key" >> "$d/amp-calls.log"
( IFS=$(printf '\037'); printf '%s\n' "$*" ) >> "$d/amp-argv.log"
if [ -f "$d/$key.sleep" ]; then sleep "$(cat "$d/$key.sleep")"; fi
if [ -f "$d/$key.code" ]; then echo "fake failure" >&2; exit "$(cat "$d/$key.code")"; fi
if [ -f "$d/$key.out" ]; then cat "$d/$key.out"; else echo "no fixture: $key" >&2; exit 3; fi
if [ -f "$d/$key.then" ]; then sh "$d/$key.then"; fi
"#
            ),
        );
        let open = dir.path().join("open");
        // One argv per call: arguments separated by a unit separator, one call per line.
        script(
            &open,
            &format!(
                "d='{d}'\n( IFS=$(printf '\\037'); printf '%s\\n' \"$*\" ) >> \"$d/open-calls.log\"\n"
            ),
        );
        let herdr = dir.path().join("herdr");
        // Fake herdr: argv log (unit-separated), fixtures by subcommand. `worktree create`
        // registers the new worktree (open in a new workspace) in worktrees.json, like herdr;
        // it can be slowed (create.sleep) so that concurrent requests overlap.
        script(
            &herdr,
            &format!(
                r#"d='{d}'
( IFS=$(printf '\037'); printf '%s\n' "$*" ) >> "$d/herdr-argv.log"
if [ "$1" = --session ]; then shift 2; fi
case "$1 $2" in
  "status server") [ -f "$d/status.code" ] && exit "$(cat "$d/status.code")"; cat "$d/status.json" ;;
  "worktree list") [ -f "$d/worktrees.code" ] && {{ echo '{{"error":{{"code":"x","message":"fake list failure"}}}}'; exit "$(cat "$d/worktrees.code")"; }}; cat "$d/worktrees.json" ;;
  "worktree open") echo '{{"result":{{"type":"worktree_opened"}}}}' ;;
  "workspace focus") echo '{{"result":{{"type":"ok"}}}}' ;;
  "agent list") [ -f "$d/agents.code" ] && exit "$(cat "$d/agents.code")"; cat "$d/agents.json" ;;
  "agent focus") [ -f "$d/focus.code" ] && {{ echo '{{"error":{{"code":"agent_not_found","message":"fake"}}}}'; exit "$(cat "$d/focus.code")"; }}; echo '{{"result":{{"type":"ok"}}}}' ;;
  "worktree create")
    [ -f "$d/create.sleep" ] && sleep "$(cat "$d/create.sleep")"
    path=""; prev=""; for a in "$@"; do [ "$prev" = --path ] && path="$a"; prev="$a"; done
    n=$(( $(cat "$d/created" 2>/dev/null || echo 0) + 1 )); echo "$n" > "$d/created"
    mkdir -p "$path"
    node -e 'const fs=require("fs");const f=process.argv[1];const j=JSON.parse(fs.readFileSync(f,"utf8"));j.result.worktrees.push({{path:process.argv[2],branch:"new",is_prunable:false,open_workspace_id:process.argv[3]}});fs.writeFileSync(f,JSON.stringify(j))' "$d/worktrees.json" "$path" "wnew$n"
    echo '{{"result":{{"type":"worktree_created","workspace":{{"workspace_id":"wnew'"$n"'"}}}}}}' ;;
  *) echo "fake herdr: unexpected $*" >&2; exit 3 ;;
esac
"#
            ),
        );
        let db = dir.path().join("cache.db");
        Self {
            dir,
            amp,
            open,
            db,
            herdr,
        }
    }

    pub fn config(&self) -> Config {
        Config {
            db_path: self.db.clone(),
            amp: Amp {
                bin: self.amp.clone(),
                timeout: Duration::from_secs(10),
                page_size: 500,
            },
            open_bin: self.open.clone(),
            turn_timeout: Duration::from_secs(5),
            herdr_bin: Some(self.herdr.clone()),
            git_bin: "/usr/bin/git".into(),
            herdr_session: None,
            terminal_app: "Terminal".into(),
        }
    }

    pub fn herdr_argv(&self) -> Vec<Vec<String>> {
        fs::read_to_string(self.dir.path().join("herdr-argv.log"))
            .unwrap_or_default()
            .lines()
            .map(|l| l.split('\u{1f}').map(String::from).collect())
            .collect()
    }

    pub fn herdr_fixture(&self, name: &str, body: &str) {
        fs::write(self.dir.path().join(name), body).unwrap();
    }

    pub fn herdr_remove(&self, name: &str) {
        let _ = fs::remove_file(self.dir.path().join(name));
    }

    fn list_key(include_archived: bool) -> String {
        let mut k = "threads_list_--json_--limit_500_--offset_0_".to_string();
        if include_archived {
            k.push_str("--include-archived_");
        }
        k
    }

    /// Writes both list fixtures into files with the given suffix ("" = live).
    pub fn write_lists(&self, suffix: &str, all: &[Value], active: &[Value]) {
        for (inc, items) in [(true, all), (false, active)] {
            let path = self
                .dir
                .path()
                .join(format!("{}.out{suffix}", Self::list_key(inc)));
            fs::write(path, serde_json::to_vec(items).unwrap()).unwrap();
        }
    }

    /// An export with a creator (`creatorUserID`), as `amp threads export` prints it.
    pub fn write_export_by(&self, id: &str, state: &str, parent: Option<&str>, creator: Value) {
        let body = json!({
            "creatorUserID": creator,
            "meta": { "lastKnownAgentState": { "state": state } },
            "messages": [ { "meta": { "fromExecutorThreadID": parent } } ]
        });
        fs::write(
            self.dir.path().join(format!("threads_export_{id}_.out")),
            body.to_string(),
        )
        .unwrap();
    }

    pub fn write_export(&self, id: &str, state: &str, parent: Option<&str>) {
        let body = json!({
            "meta": { "lastKnownAgentState": { "state": state } },
            "messages": [ { "meta": { "fromExecutorThreadID": parent } } ]
        });
        fs::write(
            self.dir.path().join(format!("threads_export_{id}_.out")),
            body.to_string(),
        )
        .unwrap();
    }

    /// `amp <args>` prints nothing and then copies the fixture set `suffix` to live.
    pub fn on_call_switch_lists(&self, args: &[&str], suffix: &str) {
        let key: String = args.iter().map(|a| format!("{a}_")).collect();
        let d = self.dir.path().display();
        fs::write(self.dir.path().join(format!("{key}.out")), "").unwrap();
        let mut then = String::new();
        for inc in [true, false] {
            let k = Self::list_key(inc);
            then.push_str(&format!("cp '{d}/{k}.out{suffix}' '{d}/{k}.out'\n"));
        }
        fs::write(self.dir.path().join(format!("{key}.then")), then).unwrap();
    }

    fn key(args: &[&str]) -> String {
        if args.len() >= 3 && args[0] == "threads" && args[1] == "continue" {
            return format!("threads_continue_{}_", args[2]);
        }
        args.iter().map(|a| format!("{a}_")).collect()
    }

    pub fn set_out(&self, args: &[&str], body: &str) {
        fs::write(
            self.dir.path().join(format!("{}.out", Self::key(args))),
            body,
        )
        .unwrap();
    }

    pub fn set_code(&self, args: &[&str], code: Option<i32>) {
        let path = self.dir.path().join(format!("{}.code", Self::key(args)));
        match code {
            Some(c) => fs::write(path, c.to_string()).unwrap(),
            None => {
                let _ = fs::remove_file(path);
            }
        }
    }

    pub fn set_sleep(&self, args: &[&str], secs: u32) {
        fs::write(
            self.dir.path().join(format!("{}.sleep", Self::key(args))),
            secs.to_string(),
        )
        .unwrap();
    }

    /// Full argv of every `amp` call, in call order.
    pub fn amp_argv(&self) -> Vec<Vec<String>> {
        fs::read_to_string(self.dir.path().join("amp-argv.log"))
            .unwrap_or_default()
            .lines()
            .map(|l| l.split('\u{1f}').map(String::from).collect())
            .collect()
    }

    pub fn amp_calls(&self) -> Vec<String> {
        fs::read_to_string(self.dir.path().join("amp-calls.log"))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    pub fn open_calls(&self) -> Vec<Vec<String>> {
        fs::read_to_string(self.dir.path().join("open-calls.log"))
            .unwrap_or_default()
            .lines()
            .map(|l| l.split('\u{1f}').map(String::from).collect())
            .collect()
    }
}

pub fn item(id: &str) -> Value {
    json!({ "id": id, "title": format!("Title {id}"), "updated": T1, "tree": "file:///work/repo", "messageCount": 1 })
}

pub fn mock_app(config: Config) -> (App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let app = commands::register(mock_builder(), config)
        .build(mock_context(noop_assets()))
        .expect("mock app");
    let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("mock webview");
    (app, webview)
}

pub fn invoke(
    webview: &WebviewWindow<MockRuntime>,
    cmd: &str,
    body: Value,
) -> Result<Value, Value> {
    tauri::test::get_ipc_response(
        webview,
        tauri::webview::InvokeRequest {
            cmd: cmd.into(),
            callback: tauri::ipc::CallbackFn(0),
            error: tauri::ipc::CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            body: body.into(),
            headers: Default::default(),
            invoke_key: tauri::test::INVOKE_KEY.to_string(),
        },
    )
    .map(|b| b.deserialize::<Value>().unwrap())
}
