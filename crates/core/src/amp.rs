use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const PAGE_SIZE: usize = 500;
pub const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListItem {
    pub id: String,
    /// Amp lists a fresh thread with `"title": null` (or no title) until it generates one.
    /// A wrong type is still an error.
    pub title: Option<String>,
    pub updated: String,
    pub tree: Option<String>,
    pub message_count: i64,
}

#[derive(Debug, Default, PartialEq)]
pub struct Details {
    pub agent_state: Option<String>,
    pub waiting_on_input: bool,
    pub status_text: Option<String>,
    pub parent_id: Option<String>,
    pub creator_user_id: Option<String>,
}

/// The known fields of `amp threads export`. All other fields are ignored.
#[derive(Debug, Deserialize)]
struct Export {
    meta: Option<ExportMeta>,
    messages: Option<Vec<ExportMessage>>,
    /// The Amp user who created the thread (the owner for the Mine/All filter).
    #[serde(rename = "creatorUserID")]
    creator_user_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportMeta {
    last_known_agent_state: Option<AgentState>,
    status_message: Option<StatusMessage>,
}

#[derive(Debug, Deserialize)]
struct AgentState {
    state: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusMessage {
    text: Option<String>,
    waiting_on_input: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct ExportMessage {
    meta: Option<MessageMeta>,
}

#[derive(Debug, Deserialize)]
struct MessageMeta {
    #[serde(rename = "fromExecutorThreadID")]
    from_executor_thread_id: Option<String>,
}

/// serde accepts a JSON array for a struct. This check rejects that for every known container.
fn check_shape(v: &Value) -> Result<()> {
    fn object_or_null(v: Option<&Value>, what: &str) -> Result<()> {
        match v {
            None | Some(Value::Null) | Some(Value::Object(_)) => Ok(()),
            Some(_) => bail!("export field {what} is not an object"),
        }
    }
    if !v.is_object() {
        bail!("export is not a JSON object");
    }
    let meta = v.get("meta");
    object_or_null(meta, "meta")?;
    if let Some(meta) = meta.filter(|m| m.is_object()) {
        object_or_null(meta.get("lastKnownAgentState"), "meta.lastKnownAgentState")?;
        object_or_null(meta.get("statusMessage"), "meta.statusMessage")?;
    }
    match v.get("messages") {
        None | Some(Value::Null) => {}
        Some(Value::Array(messages)) => {
            for (i, m) in messages.iter().enumerate() {
                if !m.is_object() {
                    bail!("export field messages[{i}] is not an object");
                }
                object_or_null(m.get("meta"), &format!("messages[{i}].meta"))?;
            }
        }
        Some(_) => bail!("export field messages is not an array"),
    }
    Ok(())
}

/// Parses the output of `amp threads export`. Wrong types of known fields are errors.
pub fn parse_details(raw: &[u8]) -> Result<Details> {
    let v: Value = serde_json::from_slice(raw)?;
    check_shape(&v)?;
    let e: Export = serde_json::from_value(v)?;
    let meta = e.meta;
    let (agent, status) = match meta {
        Some(m) => (m.last_known_agent_state, m.status_message),
        None => (None, None),
    };
    let parent_id = e
        .messages
        .and_then(|m| m.into_iter().next())
        .and_then(|m| m.meta)
        .and_then(|m| m.from_executor_thread_id);
    Ok(Details {
        agent_state: agent.and_then(|a| a.state),
        waiting_on_input: status
            .as_ref()
            .and_then(|s| s.waiting_on_input)
            .unwrap_or(false),
        status_text: status.and_then(|s| s.text),
        parent_id,
        creator_user_id: e.creator_user_id,
    })
}

fn read_all(mut r: impl Read + Send + 'static) -> JoinHandle<std::io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut b = Vec::new();
        r.read_to_end(&mut b)?;
        Ok(b)
    })
}

fn join(h: JoinHandle<std::io::Result<Vec<u8>>>, what: &str) -> Result<Vec<u8>> {
    h.join()
        .map_err(|_| anyhow!("{what} reader panicked"))?
        .with_context(|| format!("cannot read {what} of amp"))
}

/// How to call the `amp` CLI. Tests replace `bin` with a fake script.
#[derive(Debug, Clone)]
pub struct Amp {
    pub bin: PathBuf,
    pub timeout: Duration,
    pub page_size: usize,
}

impl Amp {
    /// `UMA_AMP_BIN` and `UMA_AMP_TIMEOUT_MS` override the defaults (for tests).
    pub fn from_env() -> Result<Self> {
        let bin =
            std::env::var_os("UMA_AMP_BIN").map_or_else(|| PathBuf::from("amp"), PathBuf::from);
        let timeout = match std::env::var("UMA_AMP_TIMEOUT_MS") {
            Ok(v) => match v.parse::<u64>() {
                Ok(ms) if ms > 0 => Duration::from_millis(ms),
                _ => bail!("UMA_AMP_TIMEOUT_MS must be a positive integer"),
            },
            Err(_) => TIMEOUT,
        };
        Ok(Self {
            bin,
            timeout,
            page_size: PAGE_SIZE,
        })
    }

    /// Runs one `amp` call. The deadline applies until the child has exited AND both
    /// pipe readers have finished. On the deadline, the call kills the process group
    /// and returns without a join on the readers.
    fn run(&self, args: &[&str]) -> Result<Vec<u8>> {
        let mut child = Command::new(&self.bin)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .with_context(|| format!("cannot start {}", self.bin.display()))?;
        let pgid = child.id() as i32;
        let out_reader = read_all(child.stdout.take().expect("piped stdout"));
        let err_reader = read_all(child.stderr.take().expect("piped stderr"));
        let deadline = Instant::now() + self.timeout;
        let mut status: Option<ExitStatus> = None;
        loop {
            if status.is_none() {
                status = child.try_wait()?;
            }
            if status.is_some() && out_reader.is_finished() && err_reader.is_finished() {
                break;
            }
            if Instant::now() >= deadline {
                // The group can outlive its leader: a descendant can hold a pipe open.
                unsafe { libc::kill(-pgid, libc::SIGKILL) };
                if status.is_none() {
                    let _ = child.wait();
                }
                bail!("amp {} timed out after {:?}", args.join(" "), self.timeout);
            }
            thread::sleep(Duration::from_millis(10));
        }
        let status = status.expect("exit status is cached");
        let stdout = join(out_reader, "stdout")?;
        let stderr = join(err_reader, "stderr")?;
        if !status.success() {
            bail!(
                "amp {} failed ({status}): {}",
                args.join(" "),
                String::from_utf8_lossy(&stderr).trim()
            );
        }
        Ok(stdout)
    }

    /// Reads all pages until a page is shorter than `page_size`. Removes duplicate IDs.
    pub fn list(&self, include_archived: bool) -> Result<Vec<ListItem>> {
        let limit = self.page_size.to_string();
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        let mut offset = 0usize;
        loop {
            let off = offset.to_string();
            let mut args = vec![
                "threads", "list", "--json", "--limit", &limit, "--offset", &off,
            ];
            if include_archived {
                args.push("--include-archived");
            }
            let page: Vec<ListItem> = serde_json::from_slice(&self.run(&args)?)
                .with_context(|| format!("invalid JSON from amp {}", args.join(" ")))?;
            let len = page.len();
            let mut new = 0;
            for item in page {
                if seen.insert(item.id.clone()) {
                    items.push(item);
                    new += 1;
                }
            }
            if len < self.page_size {
                return Ok(items);
            }
            if new == 0 {
                bail!("amp {} returned a repeated full page", args.join(" "));
            }
            offset += len;
        }
    }

    pub fn details(&self, id: &str) -> Result<Details> {
        let raw = self.run(&["threads", "export", id])?;
        parse_details(&raw).with_context(|| format!("invalid JSON from amp threads export {id}"))
    }
}

/// Accepts a local `file://` URI or a plain absolute path. Returns `None` for all other values.
/// The authority must be empty (`file:///…`) or `localhost` (`file://localhost/…`).
/// The check runs on the raw URI, before percent decoding.
pub fn tree_to_cwd(tree: &str) -> Option<String> {
    let path = if let Some(rest) = tree.strip_prefix("file://") {
        let raw_path = if rest.starts_with('/') {
            rest
        } else if rest.starts_with("localhost/") {
            &rest["localhost".len()..]
        } else {
            return None;
        };
        percent_encoding::percent_decode_str(raw_path)
            .decode_utf8()
            .ok()?
            .into_owned()
    } else {
        tree.to_owned()
    };
    if path.starts_with('/') && !path.contains('\0') {
        Some(path)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{Details, parse_details, tree_to_cwd};

    #[test]
    fn tree_values() {
        assert_eq!(
            tree_to_cwd("file:///Users/a/repo"),
            Some("/Users/a/repo".into())
        );
        assert_eq!(
            tree_to_cwd("file:///Users/a/my%20repo"),
            Some("/Users/a/my repo".into())
        );
        assert_eq!(tree_to_cwd("file://localhost/tmp/x"), Some("/tmp/x".into()));
        assert_eq!(tree_to_cwd("/plain/abs"), Some("/plain/abs".into()));
        assert_eq!(tree_to_cwd("file://otherhost/tmp/x"), None);
        assert_eq!(tree_to_cwd("file://localhost%2Ftmp"), None);
        assert_eq!(tree_to_cwd("file://%2Ftmp"), None);
        assert_eq!(tree_to_cwd("file://localhost"), None);
        assert_eq!(tree_to_cwd("file:///bad%FF"), None);
        assert_eq!(tree_to_cwd("file:///a%00b"), None);
        assert_eq!(tree_to_cwd("https://github.com/o/r"), None);
        assert_eq!(tree_to_cwd("relative/path"), None);
        assert_eq!(tree_to_cwd(""), None);
    }

    #[test]
    fn export_valid_shapes() {
        let full = br#"{"meta":{"lastKnownAgentState":{"state":"idle"},
            "statusMessage":{"text":"t","waitingOnInput":true},"other":1},
            "messages":[{"meta":{"fromExecutorThreadID":"T-p"}},{"meta":null}],"x":[],
            "creatorUserID":"user_1"}"#;
        assert_eq!(
            parse_details(full).unwrap(),
            Details {
                agent_state: Some("idle".into()),
                waiting_on_input: true,
                status_text: Some("t".into()),
                parent_id: Some("T-p".into()),
                creator_user_id: Some("user_1".into()),
            }
        );
        assert_eq!(parse_details(b"{}").unwrap(), Details::default());
        assert_eq!(
            parse_details(br#"{"meta":null,"messages":[]}"#).unwrap(),
            Details::default()
        );
    }

    #[test]
    fn export_wrong_shapes_are_errors() {
        let bad: &[&[u8]] = &[
            b"[]",
            b"\"x\"",
            b"null",
            br#"{"meta":[]}"#,
            br#"{"meta":"idle"}"#,
            br#"{"meta":{"lastKnownAgentState":["idle"]}}"#,
            br#"{"meta":{"lastKnownAgentState":{"state":5}}}"#,
            br#"{"meta":{"statusMessage":["t",true]}}"#,
            br#"{"meta":{"statusMessage":{"waitingOnInput":"yes"}}}"#,
            br#"{"meta":{"statusMessage":{"text":1}}}"#,
            br#"{"messages":{}}"#,
            br#"{"messages":[1]}"#,
            br#"{"messages":[{"meta":["T-p"]}]}"#,
            br#"{"messages":[{"meta":{"fromExecutorThreadID":7}}]}"#,
            br#"{"creatorUserID":42}"#,
            br#"{"creatorUserID":["user_1"]}"#,
        ];
        for raw in bad {
            assert!(
                parse_details(raw).is_err(),
                "accepted {}",
                String::from_utf8_lossy(raw)
            );
        }
    }
}
