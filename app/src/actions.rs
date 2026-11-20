//! Thread actions: Open in Amp, archive, unarchive (phase 3); Fork and Spawn from
//! thread (phase 4). Every external program runs without a shell: thread data and
//! user text go only into argument vectors.
use anyhow::{Context, Result, bail};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Amp thread IDs have the form `T-<hex and dashes>`.
pub fn valid_thread_id(id: &str) -> bool {
    match id.strip_prefix("T-") {
        Some(rest) => {
            !rest.is_empty()
                && rest.len() <= 64
                && rest.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        }
        None => false,
    }
}

pub fn thread_url(id: &str) -> String {
    format!("https://ampcode.com/threads/{id}")
}

/// Finds a program. A GUI app gets a minimal PATH from launchd, so the search also
/// covers the usual user and Homebrew folders.
pub fn find_bin(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.push(home.join(".local/bin"));
    }
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    dirs.into_iter()
        .map(|d| d.join(name))
        .find(|p| is_executable(p))
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Runs a program with a timeout and returns stdout. On the deadline, the call kills
/// the process group and does not wait for the pipe readers.
pub fn run(bin: &Path, args: &[&str], timeout: Duration) -> Result<String> {
    run_in(bin, args, None, timeout)
}

/// Like `run`, in the working folder `cwd` when it is given.
pub fn run_in(bin: &Path, args: &[&str], cwd: Option<&Path>, timeout: Duration) -> Result<String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("cannot start {}", bin.display()))?;
    let pgid = child.id() as i32;
    let read = |mut r: Box<dyn Read + Send>| {
        thread::spawn(move || {
            let mut b = Vec::new();
            r.read_to_end(&mut b).map(|_| b)
        })
    };
    let out = read(Box::new(child.stdout.take().expect("piped stdout")));
    let err = read(Box::new(child.stderr.take().expect("piped stderr")));
    let deadline = Instant::now() + timeout;
    let mut status = None;
    loop {
        if status.is_none() {
            status = child.try_wait()?;
        }
        if status.is_some() && out.is_finished() && err.is_finished() {
            break;
        }
        if Instant::now() >= deadline {
            unsafe { libc::kill(-pgid, libc::SIGKILL) };
            if status.is_none() {
                let _ = child.wait();
            }
            bail!("{} timed out after {timeout:?}", bin.display());
        }
        thread::sleep(Duration::from_millis(10));
    }
    let status = status.expect("cached exit status");
    let stdout = out.join().expect("stdout reader")?;
    let stderr = err.join().expect("stderr reader")?;
    if !status.success() {
        bail!(
            "{} failed ({status}): {}",
            bin.display(),
            String::from_utf8_lossy(&stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

/// `open -a Amp <exact thread URL>`: opens the thread in the Amp desktop app.
pub fn open_in_amp(open_bin: &Path, id: &str) -> Result<()> {
    run(
        open_bin,
        &["-a", "Amp", &thread_url(id)],
        Duration::from_secs(10),
    )?;
    Ok(())
}

pub fn set_archived(amp_bin: &Path, id: &str, archived: bool, timeout: Duration) -> Result<()> {
    let mut args = vec!["threads", "archive"];
    if !archived {
        args.push("--unarchive");
    }
    args.push(id);
    run(amp_bin, &args, timeout)?;
    Ok(())
}

/// The thread folder, if it still exists. Agent turns run there.
pub fn existing_dir(cwd: Option<&str>) -> Option<&Path> {
    cwd.map(Path::new).filter(|p| p.is_dir())
}

/// Finds the first valid thread ID in the output of `amp threads new`.
pub fn parse_new_thread_id(output: &str) -> Option<String> {
    output.match_indices("T-").find_map(|(i, _)| {
        let id: String = output[i..]
            .chars()
            .enumerate()
            .take_while(|(n, c)| *n < 2 || c.is_ascii_hexdigit() || *c == '-')
            .map(|(_, c)| c)
            .collect();
        let id = id.trim_end_matches('-').to_string();
        valid_thread_id(&id).then_some(id)
    })
}

pub fn fork_prompt(parent: &str, task: &str) -> String {
    format!(
        "Continue the work from {}. Read that thread first. Then: {task}",
        thread_url(parent)
    )
}

pub fn spawn_prompt(task: &str) -> String {
    format!("Create a new thread for this task: {task}. Give it the relevant context.")
}

/// `amp threads new`: creates an empty thread and returns its ID.
pub fn new_thread(amp: &Path, timeout: Duration) -> Result<String> {
    let out = run(amp, &["threads", "new"], timeout)?;
    parse_new_thread_id(&out).context("`amp threads new` printed no thread ID")
}

/// One bounded agent turn: `amp threads continue <id> -x <prompt>`. Returns the
/// printed output (the last assistant message).
pub fn agent_turn(
    amp: &Path,
    id: &str,
    prompt: &str,
    cwd: Option<&Path>,
    timeout: Duration,
) -> Result<String> {
    run_in(
        amp,
        &["threads", "continue", id, "-x", prompt],
        cwd,
        timeout,
    )
}

/// The current Amp user from `amp account list --json`: the `userID` of the one active
/// account. Anything else (no active account, several, a wrong shape) is unknown.
pub fn parse_current_user(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let active: Vec<&serde_json::Value> = v["accounts"]
        .as_array()?
        .iter()
        .filter(|a| a["active"] == true)
        .collect();
    match active.as_slice() {
        [one] => one["userID"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(String::from),
        _ => None,
    }
}

pub fn current_user(amp: &Path, timeout: Duration) -> Option<String> {
    run(amp, &["account", "list", "--json"], timeout)
        .ok()
        .and_then(|out| parse_current_user(&out))
}

// ---- Open terminal (herdr or the configured terminal app) ----

const HERDR_TIMEOUT: Duration = Duration::from_secs(10);

fn herdr(bin: &Path, session: Option<&str>, args: &[&str]) -> Result<String> {
    let mut full: Vec<&str> = Vec::new();
    if let Some(s) = session {
        full.extend(["--session", s]);
    }
    full.extend_from_slice(args);
    run(bin, &full, HERDR_TIMEOUT)
}

/// Healthy only when `herdr status server --json` reports `running: true` and
/// `compatible: true`. The command exits 0 also for a session that does not run.
pub fn herdr_healthy(bin: &Path, session: Option<&str>) -> bool {
    herdr(bin, session, &["status", "server", "--json"])
        .ok()
        .and_then(|out| serde_json::from_str::<serde_json::Value>(&out).ok())
        .is_some_and(|v| v["running"] == true && v["compatible"] == true)
}

/// Whether `cwd` is inside a Git checkout. Not a repository -> Ok(false); any other git
/// failure is an error (fail safely).
pub fn in_git_checkout(git: &Path, cwd: &str) -> Result<bool> {
    match run(
        git,
        &["-C", cwd, "rev-parse", "--is-inside-work-tree"],
        HERDR_TIMEOUT,
    ) {
        Ok(out) => Ok(out.trim() == "true"),
        Err(e) if format!("{e:#}").contains("not a git repository") => Ok(false),
        Err(e) => Err(e),
    }
}

/// The commit checked out at `cwd` (full hex object name).
pub fn git_head(git: &Path, cwd: &str) -> Result<String> {
    let head = run(git, &["-C", cwd, "rev-parse", "HEAD"], HERDR_TIMEOUT)?
        .trim()
        .to_string();
    if head.len() >= 40 && head.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(head)
    } else {
        bail!("git rev-parse HEAD printed no commit")
    }
}

pub struct WorktreeEntry {
    pub path: PathBuf,
    pub open_workspace: Option<String>,
}

/// `herdr worktree list --cwd <cwd>`: the source checkout and the registered worktrees.
/// Any command or parse error, or a missing source checkout, is an error.
pub struct Worktrees {
    pub source: PathBuf,
    pub entries: Vec<WorktreeEntry>,
}

fn canonical_or_raw(p: &str) -> PathBuf {
    Path::new(p)
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(p))
}

pub fn herdr_worktrees(bin: &Path, session: Option<&str>, cwd: &str) -> Result<Worktrees> {
    let out = herdr(bin, session, &["worktree", "list", "--cwd", cwd])?;
    let v: serde_json::Value =
        serde_json::from_str(&out).context("herdr worktree list printed no JSON")?;
    let source = v["result"]["source"]["source_checkout_path"]
        .as_str()
        .context("herdr worktree list has no source checkout")?;
    let list = v["result"]["worktrees"]
        .as_array()
        .context("herdr worktree list has no worktrees")?;
    let entries = list
        .iter()
        .filter(|w| w["is_prunable"] != true)
        .filter_map(|w| {
            Some(WorktreeEntry {
                path: canonical_or_raw(w["path"].as_str()?),
                open_workspace: w["open_workspace_id"].as_str().map(String::from),
            })
        })
        .collect();
    Ok(Worktrees {
        source: canonical_or_raw(source),
        entries,
    })
}

pub fn herdr_focus(bin: &Path, session: Option<&str>, workspace: &str) -> Result<()> {
    herdr(bin, session, &["workspace", "focus", workspace]).map(|_| ())
}

/// Opens a registered worktree. herdr starts worktree actions from the source checkout,
/// so `--cwd` is the source checkout, never the linked worktree.
pub fn herdr_open_worktree(
    bin: &Path,
    session: Option<&str>,
    source: &str,
    path: &str,
) -> Result<()> {
    herdr(
        bin,
        session,
        &[
            "worktree", "open", "--cwd", source, "--path", path, "--focus",
        ],
    )
    .map(|_| ())
}

/// Creates a new Git worktree at `path` on a new `branch` from `base`. Returns the new
/// workspace ID when herdr prints it.
pub fn herdr_create_worktree(
    bin: &Path,
    session: Option<&str>,
    source: &str,
    branch: &str,
    base: &str,
    path: &str,
) -> Result<Option<String>> {
    let out = herdr(
        bin,
        session,
        &[
            "worktree", "create", "--cwd", source, "--branch", branch, "--base", base, "--path",
            path, "--focus",
        ],
    )?;
    let v: serde_json::Value = serde_json::from_str(&out).unwrap_or(serde_json::Value::Null);
    Ok(v["result"]["workspace"]["workspace_id"]
        .as_str()
        .map(String::from))
}

/// The managed worktree for a thread: beside the source checkout, never inside it.
pub fn managed_worktree_path(source: &Path, thread: &str) -> Option<PathBuf> {
    let name = source.file_name()?.to_str()?;
    Some(
        source
            .parent()?
            .join(format!("{name}-uma-worktrees"))
            .join(thread),
    )
}

/// `open -a <terminal app> <folder>`.
pub fn open_terminal_app(open_bin: &Path, app: &str, cwd: &str) -> Result<()> {
    run(open_bin, &["-a", app, cwd], HERDR_TIMEOUT).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_ids() {
        assert!(valid_thread_id("T-00000000-0000-0000-0000-0000000000f1"));
        assert!(valid_thread_id("T-00000000-0000-0000-0000-0000000000f2"));
        for bad in [
            "",
            "T-",
            "t-abc",
            "T-xyz",
            "T-ab;rm -rf /",
            "T-ab cd",
            "T-ab/../x",
        ] {
            assert!(!valid_thread_id(bad), "{bad}");
        }
        assert!(!valid_thread_id(&format!("T-{}", "a".repeat(65))));
    }

    #[test]
    fn new_thread_id_from_output() {
        let out = "Created https://ampcode.com/threads/T-00000000-0000-0000-0000-0000000000f1\n";
        assert_eq!(
            parse_new_thread_id(out).as_deref(),
            Some("T-00000000-0000-0000-0000-0000000000f1")
        );
        assert_eq!(parse_new_thread_id("T-zz no id here"), None);
        assert_eq!(parse_new_thread_id(""), None);
    }

    #[test]
    fn run_returns_stdout_and_errors() {
        let sh = Path::new("/bin/sh");
        let t = Duration::from_secs(10);
        assert_eq!(run(sh, &["-c", "echo hi"], t).unwrap(), "hi\n");
        assert!(run(sh, &["-c", "exit 3"], t).is_err());
        let start = Instant::now();
        let err = run(sh, &["-c", "sleep 30 & echo x"], Duration::from_millis(300))
            .unwrap_err()
            .to_string();
        assert!(err.contains("timed out"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
