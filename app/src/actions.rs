//! Thread actions (phase 3: Open in Amp, archive, unarchive). Every external program
//! runs without a shell: thread data goes only into argument vectors.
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
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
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
