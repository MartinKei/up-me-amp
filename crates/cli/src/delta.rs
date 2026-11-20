//! Delta sync hints from `amp top --stream-jsonl` (EXPERIMENTAL output schema).
//!
//! The stream is never a source of stored values: it only names active threads that a
//! routine pass exports. A thread that is absent from a frame is not archived or idle, and
//! empty, reconnecting, or malformed frames and rows change nothing. The reader prints
//! nothing from the stream and discards its stderr.
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Bounds of the reader state.
const MAX_SIGNATURES: usize = 4096;
const MAX_HINTS: usize = 1024;
const MAX_LINE: usize = 1 << 20;
const MAX_FIELD: usize = 256;

type Signature = (bool, String, String);

/// What the main loop needs from the stream. `seq` values let a pass remove only the hints
/// that it saw, so a hint that comes during a pass stays for the next pass.
#[derive(Default)]
pub struct Hints {
    /// An authoritative frame came after the last (re)start or reconnect.
    ready: bool,
    /// The next authoritative frame hints every thread in it (after a start or a gap).
    baseline: bool,
    signatures: HashMap<String, Signature>,
    pending: HashMap<String, u64>,
    seq: u64,
    /// A hint overflow: the next pass must be a full pass (the seq of the overflow).
    overflow: Option<u64>,
}

/// The hints that one pass takes.
pub struct Taken {
    pub ids: std::collections::HashSet<String>,
    entries: Vec<(String, u64)>,
    seq: u64,
}

impl Hints {
    fn new() -> Self {
        Self {
            baseline: true,
            ..Default::default()
        }
    }

    /// True when a routine pass may rely on the stream.
    pub fn usable(&self) -> bool {
        self.ready && self.overflow.is_none()
    }

    /// The stream stopped or reconnects: full passes until the next authoritative frame,
    /// which then hints all its threads.
    pub fn interrupted(&mut self) {
        self.ready = false;
        self.baseline = true;
    }

    fn hint(&mut self, id: &str) {
        self.seq += 1;
        if self.pending.len() >= MAX_HINTS && !self.pending.contains_key(id) {
            self.pending.clear();
            self.overflow = Some(self.seq);
            return;
        }
        self.pending.insert(id.to_string(), self.seq);
    }

    /// Applies one stream line. Only an authoritative frame changes anything: an explicit
    /// `reconnecting: false` and at least one valid row.
    pub fn apply(&mut self, line: &[u8]) {
        let Ok(Value::Object(frame)) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        if frame.get("reconnecting") == Some(&Value::Bool(true)) {
            self.interrupted();
            return;
        }
        if frame.get("reconnecting") != Some(&Value::Bool(false)) {
            return;
        }
        let Some(Value::Array(rows)) = frame.get("threads") else {
            return;
        };
        // Malformed rows give no hint and no change. A frame without a valid row (also an
        // incompatible stream) does not make the stream usable and keeps the baseline.
        let valid: Vec<(String, Signature)> = rows.iter().filter_map(signature).collect();
        if valid.is_empty() {
            return;
        }
        let baseline = std::mem::take(&mut self.baseline);
        self.ready = true;
        for (id, signature) in valid {
            if !baseline && self.signatures.get(&id) == Some(&signature) {
                continue;
            }
            self.hint(&id);
            if self.signatures.len() >= MAX_SIGNATURES && !self.signatures.contains_key(&id) {
                // Bounded memory: forget all; the next frame is a new baseline.
                self.signatures.clear();
                self.baseline = true;
            }
            self.signatures.insert(id, signature);
        }
    }

    pub fn take(&self) -> Taken {
        let entries: Vec<(String, u64)> =
            self.pending.iter().map(|(k, v)| (k.clone(), *v)).collect();
        Taken {
            ids: entries.iter().map(|(k, _)| k.clone()).collect(),
            entries,
            seq: self.seq,
        }
    }

    /// After a successful pass: drop the hints that the pass saw (unless they changed since),
    /// and after a full pass also an overflow that the pass covered.
    pub fn consume(&mut self, taken: &Taken, full: bool) {
        for (id, seq) in &taken.entries {
            if self.pending.get(id) == Some(seq) {
                self.pending.remove(id);
            }
        }
        if full && self.overflow.is_some_and(|at| at <= taken.seq) {
            self.overflow = None;
        }
    }
}

/// The hint signature of a row: working, status, updatedAt. None for a malformed row.
fn signature(row: &Value) -> Option<(String, Signature)> {
    let id = row.get("id")?.as_str()?;
    let valid_id = id.len() <= 64
        && id.starts_with("T-")
        && id[2..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !valid_id {
        return None;
    }
    let working = row.get("working")?.as_bool()?;
    let status = row.get("status")?.as_str()?;
    let updated = row.get("updatedAt")?.as_str()?;
    if status.len() > MAX_FIELD || updated.len() > MAX_FIELD {
        return None;
    }
    Some((
        id.to_string(),
        (working, status.to_string(), updated.to_string()),
    ))
}

/// Reads one line of at most MAX_LINE bytes. A longer line is read to its end and dropped.
/// Ok(None) at the end of the stream.
fn read_line(reader: &mut impl BufRead) -> std::io::Result<Option<Option<Vec<u8>>>> {
    let mut line = Vec::new();
    let n = reader
        .by_ref()
        .take(MAX_LINE as u64 + 1)
        .read_until(b'\n', &mut line)?;
    if n == 0 {
        return Ok(None);
    }
    if line.last() == Some(&b'\n') {
        return Ok(Some(Some(line)));
    }
    if line.len() <= MAX_LINE {
        return Ok(Some(Some(line))); // the last line without a newline
    }
    let mut rest = Vec::new();
    loop {
        rest.clear();
        let n = reader
            .by_ref()
            .take(MAX_LINE as u64)
            .read_until(b'\n', &mut rest)?;
        if n == 0 || rest.last() == Some(&b'\n') {
            return Ok(Some(None));
        }
    }
}

/// The running stream child. One lock owns it: spawn and publish, and kill, wait, and
/// clear happen under it. The signal watcher keeps it until the process exits, so no new
/// child can start between the kill and the exit, and a reaped PID is never signaled.
static CHILD: Mutex<Option<Child>> = Mutex::new(None);
static SIGNAL_PIPE: AtomicI32 = AtomicI32::new(-1);

fn child_slot() -> std::sync::MutexGuard<'static, Option<Child>> {
    CHILD.lock().unwrap_or_else(|e| e.into_inner())
}

extern "C" fn on_stop_signal(signal: libc::c_int) {
    let fd = SIGNAL_PIPE.load(Ordering::Relaxed);
    if fd >= 0 {
        let byte = signal as u8;
        // Async-signal-safe: one nonblocking write to a pipe (a full pipe drops the byte;
        // an earlier byte already wakes the watcher).
        unsafe { libc::write(fd, (&byte as *const u8).cast(), 1) };
    }
}

/// The self-pipe of the signal watcher: close-on-exec on both ends (no Amp child inherits
/// them) and a nonblocking write end (the handler never blocks).
fn signal_pipe() -> Option<[libc::c_int; 2]> {
    let mut fds = [0; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return None;
    }
    for fd in fds {
        unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    let flags = unsafe { libc::fcntl(fds[1], libc::F_GETFL) };
    unsafe { libc::fcntl(fds[1], libc::F_SETFL, flags | libc::O_NONBLOCK) };
    Some(fds)
}

/// A `kill <uma pid>` (SIGTERM, SIGINT, SIGHUP) must not leave the stream child behind:
/// the watcher takes the child lock, kills the child (SIGKILL: an auxiliary read-only
/// process), reaps it, and exits like the default action of the signal while it still
/// holds the lock. SIGKILL to uma itself cannot be handled.
fn stop_child_on_signals() {
    let Some(fds) = signal_pipe() else {
        return;
    };
    SIGNAL_PIPE.store(fds[1], Ordering::Relaxed);
    let handler: extern "C" fn(libc::c_int) = on_stop_signal;
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        unsafe { libc::signal(signal, handler as libc::sighandler_t) };
    }
    std::thread::spawn(move || {
        let mut byte = 0u8;
        if unsafe { libc::read(fds[0], (&mut byte as *mut u8).cast(), 1) } == 1 {
            let mut slot = child_slot();
            if let Some(child) = slot.as_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
            std::process::exit(128 + i32::from(byte));
        }
    });
}

/// A long-lived `amp top --stream-jsonl` in a background thread. When the stream ends or
/// cannot start, the reader waits `retry` and starts it again; meanwhile `usable` is false.
pub struct TopStream {
    pub hints: Arc<Mutex<Hints>>,
}

impl TopStream {
    pub fn start(amp: PathBuf, retry: Duration) -> Self {
        let hints = Arc::new(Mutex::new(Hints::new()));
        let shared = Arc::clone(&hints);
        // The pipe exists (close-on-exec) before the first Amp spawn.
        stop_child_on_signals();
        std::thread::spawn(move || {
            loop {
                // Spawn and publish under the lock.
                let stdout = {
                    let mut slot = child_slot();
                    Command::new(&amp)
                        .args(["top", "--stream-jsonl"])
                        .stdin(Stdio::null())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null())
                        .spawn()
                        .ok()
                        .and_then(|mut child| {
                            let stdout = child.stdout.take();
                            *slot = Some(child);
                            stdout
                        })
                };
                if let Some(stdout) = stdout {
                    read_stream(stdout, &shared);
                }
                // Kill, wait, and clear under the same lock.
                if let Some(mut child) = child_slot().take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                shared.lock().unwrap().interrupted();
                std::thread::sleep(retry);
            }
        });
        Self { hints }
    }
}

/// Reads the stream until it ends.
fn read_stream(stdout: impl Read, hints: &Mutex<Hints>) {
    let mut reader = BufReader::new(stdout);
    while let Ok(Some(line)) = read_line(&mut reader) {
        if let Some(line) = line {
            hints.lock().unwrap().apply(&line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(id: &str, working: bool, status: &str, updated: &str) -> Value {
        json!({ "id": id, "working": working, "status": status, "updatedAt": updated, "title": "x" })
    }

    fn apply(h: &mut Hints, frame: Value) {
        h.apply(frame.to_string().as_bytes());
    }

    fn frame(rows: Vec<Value>) -> Value {
        json!({ "reconnecting": false, "threads": rows, "updatedAt": "x" })
    }

    fn pending(h: &Hints) -> Vec<String> {
        let mut v: Vec<String> = h.pending.keys().cloned().collect();
        v.sort();
        v
    }

    #[test]
    fn the_first_authoritative_frame_hints_all_then_only_changes_hint() {
        let mut h = Hints::new();
        assert!(!h.usable());
        apply(
            &mut h,
            json!({ "reconnecting": false, "threads": [], "updatedAt": "x" }),
        );
        assert!(!h.usable(), "an empty frame is not authoritative");
        apply(
            &mut h,
            frame(vec![
                row("T-a", false, "idle", "1"),
                row("T-b", false, "idle", "1"),
            ]),
        );
        assert!(h.usable());
        assert_eq!(pending(&h), ["T-a", "T-b"], "the baseline hints all");
        let taken = h.take();
        h.consume(&taken, false);
        apply(
            &mut h,
            frame(vec![
                row("T-a", false, "idle", "1"),
                row("T-b", true, "working", "1"),
            ]),
        );
        assert_eq!(pending(&h), ["T-b"]);
    }

    #[test]
    fn absent_empty_reconnecting_and_malformed_change_nothing() {
        let mut h = Hints::new();
        apply(
            &mut h,
            frame(vec![
                row("T-a", false, "idle", "1"),
                row("T-b", false, "idle", "1"),
            ]),
        );
        let taken = h.take();
        h.consume(&taken, false);
        apply(&mut h, frame(vec![row("T-a", false, "idle", "1")])); // T-b absent
        apply(
            &mut h,
            frame(vec![
                json!({ "id": "T-a", "working": "yes", "status": ["x"], "updatedAt": 1 }),
            ]),
        );
        apply(
            &mut h,
            frame(vec![
                row("../etc", true, "idle", "1"),
                row("T-a", false, &"x".repeat(300), "1"),
            ]),
        );
        h.apply(b"not json");
        assert!(pending(&h).is_empty());
        assert!(h.usable());
        apply(
            &mut h,
            json!({ "reconnecting": true, "threads": [], "updatedAt": "x" }),
        );
        assert!(!h.usable(), "reconnecting: full passes");
        apply(&mut h, frame(vec![row("T-a", false, "idle", "1")]));
        assert_eq!(
            pending(&h),
            ["T-a"],
            "after a gap the new baseline hints all"
        );
    }

    #[test]
    fn a_frame_without_a_valid_row_or_without_reconnecting_false_is_not_authoritative() {
        let mut h = Hints::new();
        // An incompatible stream (no valid row) must not stop the full passes.
        apply(
            &mut h,
            frame(vec![
                json!({ "id": "T-a", "working": "yes", "status": "idle", "updatedAt": "1" }),
                json!({ "id": 7 }),
            ]),
        );
        assert!(!h.usable(), "no valid row: not usable");
        assert!(pending(&h).is_empty());
        // Without an explicit `reconnecting: false`, a frame is not authoritative.
        apply(
            &mut h,
            json!({ "threads": [row("T-a", false, "idle", "1")], "updatedAt": "x" }),
        );
        assert!(!h.usable(), "reconnecting key missing: not usable");
        // The baseline is still pending: the first valid frame hints all its rows.
        apply(&mut h, frame(vec![row("T-a", false, "idle", "1")]));
        assert!(h.usable());
        assert_eq!(pending(&h), ["T-a"]);
    }

    #[test]
    fn a_hint_during_a_pass_stays_and_overflow_forces_a_full_pass() {
        let mut h = Hints::new();
        apply(&mut h, frame(vec![row("T-a", false, "idle", "1")]));
        let taken = h.take();
        apply(&mut h, frame(vec![row("T-a", true, "working", "2")]));
        h.consume(&taken, false);
        assert_eq!(pending(&h), ["T-a"], "the newer hint stays");

        let mut h = Hints::new();
        let rows: Vec<Value> = (0..MAX_HINTS + 5)
            .map(|i| row(&format!("T-{i}"), false, "idle", "1"))
            .collect();
        apply(&mut h, frame(rows));
        assert!(!h.usable(), "a hint overflow needs a full pass");
        assert!(h.pending.len() <= MAX_HINTS);
        let taken = h.take();
        h.consume(&taken, false);
        assert!(!h.usable(), "a routine pass does not clear the overflow");
        h.consume(&taken, true);
        assert!(
            h.usable(),
            "a full pass that started after the overflow clears it"
        );
    }

    #[test]
    fn the_signature_map_is_bounded() {
        let mut h = Hints::new();
        for chunk in 0..5 {
            let rows: Vec<Value> = (0..1000)
                .map(|i| row(&format!("T-{chunk}-{i}"), false, "idle", "1"))
                .collect();
            apply(&mut h, frame(rows));
            let taken = h.take();
            h.consume(&taken, true);
        }
        assert!(h.signatures.len() <= MAX_SIGNATURES);
    }

    #[test]
    fn the_signal_pipe_is_close_on_exec_and_its_write_end_nonblocking() {
        let fds = signal_pipe().unwrap();
        for fd in fds {
            let fd_flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
            assert_ne!(fd_flags & libc::FD_CLOEXEC, 0, "close-on-exec on {fd}");
        }
        let write_flags = unsafe { libc::fcntl(fds[1], libc::F_GETFL) };
        assert_ne!(write_flags & libc::O_NONBLOCK, 0, "nonblocking write end");
        let read_flags = unsafe { libc::fcntl(fds[0], libc::F_GETFL) };
        assert_eq!(
            read_flags & libc::O_NONBLOCK,
            0,
            "the watcher blocks on the read end"
        );
        for fd in fds {
            unsafe { libc::close(fd) };
        }
    }

    #[test]
    fn a_too_long_line_is_dropped_and_reading_goes_on() {
        let mut data = vec![b'x'; MAX_LINE + 10];
        data.push(b'\n');
        data.extend_from_slice(b"{\"a\":1}\n");
        let mut r = BufReader::new(&data[..]);
        assert_eq!(read_line(&mut r).unwrap(), Some(None));
        assert_eq!(
            read_line(&mut r).unwrap(),
            Some(Some(b"{\"a\":1}\n".to_vec()))
        );
        assert_eq!(read_line(&mut r).unwrap(), None);
    }
}
