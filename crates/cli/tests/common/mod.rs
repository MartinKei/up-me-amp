#![allow(dead_code)]
//! A fake `amp` CLI. Each call reads a fixture file with the name of its arguments.
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::TempDir;
use uma_core::amp::Amp;

pub struct Fake {
    pub dir: TempDir,
    pub bin: PathBuf,
    pub page_size: usize,
}

pub fn key(args: &[&str]) -> String {
    args.iter().map(|a| format!("{a}_")).collect()
}

pub fn item(id: &str, updated: &str, tree: Option<&str>) -> Value {
    json!({ "id": id, "title": format!("Title {id}"), "updated": updated, "tree": tree, "messageCount": 1 })
}

impl Fake {
    pub fn new(page_size: usize) -> Self {
        let dir = TempDir::new().unwrap();
        let bin = dir.path().join("amp");
        let script = format!(
            r#"#!/bin/sh
d='{}'
key=$(printf '%s_' "$@")
printf '%s\n' "$key" >> "$d/calls.log"
if [ -f "$d/$key.sleep" ]; then sleep "$(cat "$d/$key.sleep")"; fi
if [ -f "$d/$key.bg" ]; then sleep "$(cat "$d/$key.bg")" & echo $! > "$d/bg.pid"; fi
if [ -f "$d/$key.code" ]; then echo "fake failure" >&2; exit "$(cat "$d/$key.code")"; fi
if [ -f "$d/$key.stream" ]; then
  # A long-lived stream: print frame-0, frame-1, ... as the test writes them; stop on stream.exit.
  i=0
  while [ ! -f "$d/stream.exit" ]; do
    if [ -f "$d/frame-$i" ]; then cat "$d/frame-$i"; echo; i=$((i+1)); else sleep 0.05; fi
  done
  exit 0
fi
if [ -f "$d/$key.out" ]; then cat "$d/$key.out"; exit 0; fi
echo "fake amp: no fixture for $key" >&2
exit 3
"#,
            dir.path().display()
        );
        fs::write(&bin, script).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            dir,
            bin,
            page_size,
        }
    }

    pub fn amp(&self) -> Amp {
        Amp {
            bin: self.bin.clone(),
            timeout: Duration::from_secs(10),
            page_size: self.page_size,
        }
    }

    fn path(&self, args: &[&str], ext: &str) -> PathBuf {
        self.dir.path().join(format!("{}.{ext}", key(args)))
    }

    pub fn list_args(&self, offset: usize, include_archived: bool) -> Vec<String> {
        let mut a: Vec<String> = ["threads", "list", "--json", "--limit"]
            .map(String::from)
            .to_vec();
        a.push(self.page_size.to_string());
        a.push("--offset".into());
        a.push(offset.to_string());
        if include_archived {
            a.push("--include-archived".into());
        }
        a
    }

    /// Writes all pages, including the final short (possibly empty) page.
    pub fn set_list(&self, include_archived: bool, items: &[Value]) {
        let mut offset = 0;
        loop {
            let end = (offset + self.page_size).min(items.len());
            let page = &items[offset..end];
            let args = self.list_args(offset, include_archived);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            fs::write(self.path(&args, "out"), serde_json::to_vec(page).unwrap()).unwrap();
            if page.len() < self.page_size {
                return;
            }
            offset = end;
        }
    }

    pub fn set_lists(&self, all: &[Value], active: &[Value]) {
        self.set_list(true, all);
        self.set_list(false, active);
    }

    pub fn set_raw(&self, args: &[&str], body: &str) {
        fs::write(self.path(args, "out"), body).unwrap();
    }

    pub fn set_export(&self, id: &str, state: &str, waiting: bool, parent: Option<&str>) {
        let body = json!({
            "meta": {
                "lastKnownAgentState": { "state": state },
                "statusMessage": { "text": "status", "waitingOnInput": waiting }
            },
            "messages": [ { "meta": { "fromExecutorThreadID": parent } } ]
        });
        self.set_raw(&["threads", "export", id], &body.to_string());
    }

    pub fn fail(&self, args: &[&str], code: i32) {
        fs::write(self.path(args, "code"), code.to_string()).unwrap();
    }

    pub fn unfail(&self, args: &[&str]) {
        let _ = fs::remove_file(self.path(args, "code"));
    }

    pub fn sleep(&self, args: &[&str], secs: u32) {
        fs::write(self.path(args, "sleep"), secs.to_string()).unwrap();
    }

    /// Starts a background `sleep` in the same process group. It keeps stdout open after the script exits.
    pub fn background_holder(&self, args: &[&str], secs: u32) {
        fs::write(self.path(args, "bg"), secs.to_string()).unwrap();
    }

    pub fn bg_pid(&self) -> Option<i32> {
        fs::read_to_string(self.dir.path().join("bg.pid"))
            .ok()?
            .trim()
            .parse()
            .ok()
    }

    /// Makes `amp top --stream-jsonl` a long-lived stream of the frames from `push_frame`.
    pub fn enable_stream(&self) {
        fs::write(self.path(&["top", "--stream-jsonl"], "stream"), "").unwrap();
    }

    /// Writes the next stream frame (atomically, so the stream never reads half a frame).
    pub fn push_frame(&self, frame: &Value) {
        let n = (0..)
            .find(|i| !self.dir.path().join(format!("frame-{i}")).exists())
            .unwrap();
        let tmp = self.dir.path().join("frame.tmp");
        fs::write(&tmp, frame.to_string()).unwrap();
        fs::rename(&tmp, self.dir.path().join(format!("frame-{n}"))).unwrap();
    }

    /// Ends every running and later `amp top` stream at once.
    pub fn kill_stream(&self) {
        fs::write(self.dir.path().join("stream.exit"), "").unwrap();
    }

    pub fn stream_starts(&self) -> usize {
        self.calls()
            .iter()
            .filter(|c| c.as_str() == "top_--stream-jsonl_")
            .count()
    }

    pub fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.dir.path().join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    pub fn clear_calls(&self) {
        let _ = fs::remove_file(self.dir.path().join("calls.log"));
    }

    pub fn exports(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter_map(|c| {
                c.strip_prefix("threads_export_")
                    .map(|s| s.trim_end_matches('_').to_string())
            })
            .collect()
    }
}

pub fn db_dump(path: &Path) -> (Vec<String>, i64) {
    let c = rusqlite::Connection::open(path).unwrap();
    let rows: Vec<String> = c
        .prepare("SELECT id||'|'||archived||'|'||ifnull(agent_state,'')||'|'||waiting_on_input||'|'||updated_at FROM threads ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let events: i64 = c
        .query_row("SELECT count(*) FROM events", [], |r| r.get(0))
        .unwrap();
    (rows, events)
}
