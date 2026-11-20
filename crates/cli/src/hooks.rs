use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::fs;
use std::io::{Seek, SeekFrom};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use uma_core::sync::Event;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hooks {
    #[serde(default)]
    hook: Vec<Hook>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hook {
    on: String,
    run: PathBuf,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default = "default_timeout")]
    timeout_ms: u64,
}

fn default_timeout() -> u64 {
    10_000
}

impl Hooks {
    pub fn load(path: &Path) -> Result<Self> {
        let source = fs::read_to_string(path)
            .with_context(|| format!("cannot read hook config {}", path.display()))?;
        let hooks: Self = toml::from_str(&source).context("invalid hook config")?;
        for (i, hook) in hooks.hook.iter().enumerate() {
            let n = i + 1;
            if hook.selector().is_none_or(|(field, _, _)| {
                !matches!(field, "agent_state" | "archived" | "waiting_on_input")
            }) {
                bail!("hook {n}: expected `on = \"field:old->new\"`");
            }
            if !hook.run.is_absolute() {
                bail!("hook {n}: `run` must be an absolute executable path");
            }
            if !(1..=300_000).contains(&hook.timeout_ms) {
                bail!("hook {n}: `timeout_ms` must be between 1 and 300000");
            }
        }
        Ok(hooks)
    }

    pub fn dispatch(&self, event: &Event) {
        for (i, hook) in self.hook.iter().enumerate() {
            if hook.selector() == Some((event.field, value(&event.old), value(&event.new)))
                && let Err(error) = hook.execute(event)
            {
                eprintln!("hook {} failed: {error}", i + 1);
            }
        }
    }
}

fn value(s: &Option<String>) -> &str {
    s.as_deref().unwrap_or_default()
}

impl Hook {
    fn selector(&self) -> Option<(&str, &str, &str)> {
        let (field, transition) = self.on.split_once(':')?;
        let (old, new) = transition.split_once("->")?;
        Some((field, old, new))
    }

    fn execute(&self, event: &Event) -> Result<()> {
        // A file avoids a blocked write when the hook does not read stdin.
        let mut input = tempfile::tempfile().context("cannot open hook input")?;
        serde_json::to_writer(&mut input, &event.thread).context("cannot write hook input")?;
        input
            .seek(SeekFrom::Start(0))
            .context("cannot rewind hook input")?;
        let mut child = Command::new(&self.run)
            .args(&self.args)
            .env("AMP_THREAD_ID", &event.thread.id)
            .env("AMP_FIELD", event.field)
            .env("AMP_OLD", value(&event.old))
            .env("AMP_NEW", value(&event.new))
            .env("AMP_CWD", value(&event.thread.cwd))
            .stdin(Stdio::from(input))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .context("cannot start hook process")?;
        let start = Instant::now();
        let timeout = Duration::from_millis(self.timeout_ms);
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => bail!("{status}"),
                Ok(None) if start.elapsed() < timeout => {
                    thread::sleep(
                        Duration::from_millis(10).min(timeout.saturating_sub(start.elapsed())),
                    );
                }
                result => {
                    // The child owns a separate process group. Stop its descendants too.
                    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
                    let _ = child.wait();
                    result.context("cannot wait for hook process")?;
                    bail!("timed out after {} ms", self.timeout_ms);
                }
            }
        }
    }
}
