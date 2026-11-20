#!/usr/bin/env python3
"""Bounded, read-only probe of `amp top --stream-jsonl` against timed `amp threads export`.

It runs `amp top --stream-jsonl` for a fixed time and exports some of the threads that the
stream shows, on a timer. It prints one aggregate JSON report: counts only. It never prints
or stores thread IDs, titles, projects, URLs, status texts, or raw responses (all stay in
memory). It calls only `amp top --stream-jsonl` and `amp threads export <id>`.

Usage: python3 -I tests/top-probe.py [--amp amp] [--duration 60] [--export-every 20]
                                     [--max-exports 20] [--max-threads 5] [--export-timeout 30]
"""
import argparse
import json
import os
import queue
import re
import signal
import subprocess
import sys
import threading
import time

ROW_KEYS = ["executorConnected", "id", "project", "status", "title", "updatedAt", "url", "working"]
FRAME_KEYS = ["reconnecting", "threads", "updatedAt"]
# Enum-like values that are safe to name in the report; anything else is counted as "other".
KNOWN_STATES = {"idle", "working", "running_tools", "awaiting_approval", "error", "waiting", "running", "unknown"}
KNOWN_EXECUTOR_TYPES = {"local", "orb", "runner", "remote", "cloud"}
THREAD_ID = re.compile(r"^T-[0-9a-f-]+$")
MISSING = None  # an absent or malformed export field: an omission, never false


def run_amp(amp, args, **kw):
    """The only way the probe calls amp: two read-only forms, checked before the call."""
    allowed = args == ["top", "--stream-jsonl"] or (
        len(args) == 3 and args[:2] == ["threads", "export"] and THREAD_ID.match(args[2])
    )
    if not allowed:
        raise SystemExit("top-probe: refused a non read-only amp call")
    return kw.pop("runner")([amp, *args], **kw)


def safe_name(value):
    if value is None:
        return "missing"
    return value if isinstance(value, str) and value in KNOWN_STATES else "other"


def export_fields(raw):
    """State, waiting, runnerID class, executorType class. Absent stays MISSING (not false)."""
    v = json.loads(raw)
    if not isinstance(v, dict):
        raise ValueError
    obj = lambda x: x if isinstance(x, dict) else {}
    meta = obj(v.get("meta"))
    state = obj(meta.get("lastKnownAgentState")).get("state")
    state = state if isinstance(state, str) else MISSING
    waiting = obj(meta.get("statusMessage")).get("waitingOnInput")
    waiting = waiting if isinstance(waiting, bool) else MISSING
    initial = obj(obj(v.get("env")).get("initial"))
    if "runnerID" not in initial:
        runner = "missing"
    elif initial["runnerID"] is None:
        runner = "null"
    else:
        runner = "set" if isinstance(initial["runnerID"], str) and initial["runnerID"] else "other"
    etype = meta.get("executorType")
    etype = "missing" if etype is None else etype if isinstance(etype, str) and etype in KNOWN_EXECUTOR_TYPES else "other"
    return state, waiting, runner, etype


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--amp", default="amp")
    p.add_argument("--duration", type=float, default=60)
    p.add_argument("--export-every", type=float, default=20)
    p.add_argument("--max-exports", type=int, default=20)
    p.add_argument("--max-threads", type=int, default=5)
    p.add_argument("--export-timeout", type=float, default=30)
    a = p.parse_args()
    # Hard bounds: small samples only.
    duration = min(max(a.duration, 1), 300)
    every = max(a.export_every, 1)
    max_exports = min(max(a.max_exports, 0), 200)
    max_threads = min(max(a.max_threads, 1), 20)
    export_timeout = min(max(a.export_timeout, 1), 60)

    stream = run_amp(a.amp, ["top", "--stream-jsonl"], runner=subprocess.Popen,
                     stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL,
                     text=True, start_new_session=True)
    lines = queue.Queue()

    def reader():
        for line in stream.stdout:
            lines.put((time.monotonic(), line))

    threading.Thread(target=reader, daemon=True).start()

    r = {
        "sample": {"duration_s": duration, "export_every_s": every, "max_exports": max_exports, "max_threads": max_threads},
        "stream": {"lines": 0, "parse_errors": 0, "frames": 0, "reconnecting_frames": 0, "empty_frames": 0,
                   "first_nonempty_frame": None, "seconds_to_first_nonempty": None, "max_threads_in_frame": 0,
                   "frame_keys_omitted": {k: 0 for k in FRAME_KEYS}, "exited_early": False},
        "rows": {"observations": 0, "omitted": {k: 0 for k in ROW_KEYS}, "unknown_keys": 0, "non_bool_working": 0},
        "top_executor_connected_threads": {"true": 0, "false": 0, "missing": 0, "other": 0},
        "top_transitions": {"working_false_to_true": 0, "working_true_to_false": 0, "status_changes": 0,
                            "updatedAt_changes": 0, "appeared": 0, "disappeared": 0, "reappeared": 0},
        "status_values": {"allowlisted": {}, "other": 0, "non_string": 0},
        "threads_seen": 0,
        "exports": {"calls": 0, "failures": 0, "timeouts": 0, "skipped_at_sample_end": 0, "threads_exported": 0,
                    "omitted": {"agent_state": 0, "waiting_on_input": 0}},
        "executor_coverage": {"source": "export env.initial.runnerID only; executorType is measured metadata, not a class",
                              "runner": 0, "unknown": 0,
                              "runner_id": {"set": 0, "null": 0, "missing": 0, "other": 0},
                              "executor_type": {"allowlisted": {}, "other": 0, "missing": 0}},
        "time_correlation": "stream lines are drained before and after each export; a top change is matched to an "
                            "export pair by arrival order only, and the stream sends a line only when its list changes",
        "export_transitions": {"agent_state_changes": 0, "waiting_on_input_changes": 0},
        "export_changes_without_top_change": 0,
        "export_changes_with_top_change": 0,
        "agreement": {"working=true": {}, "working=false": {}, "working=missing": {}},
    }
    rows = {}          # id -> last row (memory only)
    present = set()    # ids in the last authoritative frame
    gone = set()
    executor = {}      # id -> last executorConnected class
    statuses = set()   # string status values only (memory)
    bad_status = set() # ids with a non-string status
    executor_of = {}   # id -> (runnerID class, executorType class) of the last export
    top_version = {}   # id -> count of signature changes
    last_export = {}   # id -> (fields, top_version at export)
    exported = set()
    start = time.monotonic()
    next_export = start + every
    rr = 0

    def sig(row):
        return (row.get("working"), row.get("status"), row.get("updatedAt"))

    def handle(at, line):
        s = r["stream"]
        s["lines"] += 1
        try:
            frame = json.loads(line)
            assert isinstance(frame, dict)
        except Exception:
            s["parse_errors"] += 1
            return
        s["frames"] += 1
        for k in FRAME_KEYS:
            if k not in frame:
                s["frame_keys_omitted"][k] += 1
        threads = frame.get("threads") if isinstance(frame.get("threads"), list) else []
        if frame.get("reconnecting"):
            s["reconnecting_frames"] += 1
        if not threads:
            s["empty_frames"] += 1
        else:
            if s["first_nonempty_frame"] is None:
                s["first_nonempty_frame"] = s["frames"]
                s["seconds_to_first_nonempty"] = round(at - start, 1)
            s["max_threads_in_frame"] = max(s["max_threads_in_frame"], len(threads))
        # Reconnecting or empty frames are not authoritative: no absence from them.
        authoritative = bool(threads) and not frame.get("reconnecting")
        now_ids = set()
        for row in threads:
            if not isinstance(row, dict) or not isinstance(row.get("id"), str):
                continue
            r["rows"]["observations"] += 1
            for k in ROW_KEYS:
                if k not in row:
                    r["rows"]["omitted"][k] += 1
            r["rows"]["unknown_keys"] += len(set(row) - set(ROW_KEYS))
            tid = row["id"]
            now_ids.add(tid)
            if isinstance(row.get("status"), str):
                statuses.add(row["status"])
            elif "status" in row:
                bad_status.add(tid)
            if "working" in row and not isinstance(row["working"], bool):
                r["rows"]["non_bool_working"] += 1
            ec = row.get("executorConnected", "missing")
            executor[tid] = ec if ec == "missing" else "true" if ec is True else "false" if ec is False else "other"
            old = rows.get(tid)
            t = r["top_transitions"]
            if old is None:
                t["appeared"] += 1
                top_version[tid] = 0
            else:
                if tid in gone:
                    t["reappeared"] += 1
                    gone.discard(tid)
                if old.get("working") is False and row.get("working") is True:
                    t["working_false_to_true"] += 1
                if old.get("working") is True and row.get("working") is False:
                    t["working_true_to_false"] += 1
                if old.get("status") != row.get("status"):
                    t["status_changes"] += 1
                if old.get("updatedAt") != row.get("updatedAt"):
                    t["updatedAt_changes"] += 1
                if sig(old) != sig(row):
                    top_version[tid] += 1
            rows[tid] = row
        if authoritative:
            for tid in present - now_ids:
                r["top_transitions"]["disappeared"] += 1
                gone.add(tid)
            present.clear()
            present.update(now_ids)

    def export_round():
        nonlocal rr
        candidates = sorted(present)
        if not candidates:
            return
        picked = [candidates[(rr + i) % len(candidates)] for i in range(min(max_threads, len(candidates)))]
        rr += len(picked)
        for tid in picked:
            remaining = duration - (time.monotonic() - start)
            if r["exports"]["calls"] >= max_exports:
                return
            if remaining < 0.5:
                r["exports"]["skipped_at_sample_end"] += 1
                return
            drain(0)
            r["exports"]["calls"] += 1
            try:
                # One export never runs past the end of the sample.
                out = run_amp(a.amp, ["threads", "export", tid], runner=subprocess.run,
                              capture_output=True, text=True, timeout=min(export_timeout, remaining),
                              stdin=subprocess.DEVNULL)
                if out.returncode != 0:
                    raise ValueError
                state, waiting, runner, etype = export_fields(out.stdout)
            except subprocess.TimeoutExpired:
                r["exports"]["timeouts"] += 1
                continue
            except Exception:
                r["exports"]["failures"] += 1
                continue
            # Read the stream lines that came in during the export before the comparison, so
            # a late read does not look like a change without a top change.
            drain(0)
            exported.add(tid)
            executor_of[tid] = (runner, etype)
            if state is MISSING:
                r["exports"]["omitted"]["agent_state"] += 1
            if waiting is MISSING:
                r["exports"]["omitted"]["waiting_on_input"] += 1
            working = rows.get(tid, {}).get("working")
            bucket = "working=true" if working is True else "working=false" if working is False else "working=missing"
            name = safe_name(state)
            r["agreement"][bucket][name] = r["agreement"][bucket].get(name, 0) + 1
            prev = last_export.get(tid)
            if prev is not None:
                (pstate, pwaiting), pversion = prev
                # A change only between two known values: an omission is not a change.
                state_changed = pstate is not MISSING and state is not MISSING and pstate != state
                waiting_changed = pwaiting is not MISSING and waiting is not MISSING and pwaiting != waiting
                if state_changed:
                    r["export_transitions"]["agent_state_changes"] += 1
                if waiting_changed:
                    r["export_transitions"]["waiting_on_input_changes"] += 1
                if state_changed or waiting_changed:
                    if pversion == top_version.get(tid, 0):
                        r["export_changes_without_top_change"] += 1
                    else:
                        r["export_changes_with_top_change"] += 1
            # Keep the last known value of each field for the next comparison.
            keep_state = state if state is not MISSING else (prev[0][0] if prev else MISSING)
            keep_waiting = waiting if waiting is not MISSING else (prev[0][1] if prev else MISSING)
            last_export[tid] = ((keep_state, keep_waiting), top_version.get(tid, 0))

    def drain(timeout):
        try:
            at, line = lines.get(timeout=timeout)
            handle(at, line)
            while True:
                at, line = lines.get_nowait()
                handle(at, line)
        except queue.Empty:
            pass

    try:
        while time.monotonic() - start < duration:
            drain(min(0.2, max(0.0, duration - (time.monotonic() - start))))
            if stream.poll() is not None and lines.empty():
                r["stream"]["exited_early"] = True
                break
            if time.monotonic() >= next_export:
                export_round()
                next_export = time.monotonic() + every
    finally:
        try:
            os.killpg(stream.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            stream.wait(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(stream.pid, signal.SIGKILL)
            stream.wait()

    r["threads_seen"] = len(rows)
    r["exports"]["threads_exported"] = len(exported)
    for v in executor.values():
        r["top_executor_connected_threads"][v] += 1
    cov = r["executor_coverage"]
    for runner, etype in executor_of.values():
        cov["runner_id"][runner] += 1
        if runner == "set":
            cov["runner"] += 1
        else:
            cov["unknown"] += 1
        if etype in ("other", "missing"):
            cov["executor_type"][etype] += 1
        else:
            cov["executor_type"]["allowlisted"][etype] = cov["executor_type"]["allowlisted"].get(etype, 0) + 1
    r["status_values"]["non_string"] = len(bad_status)
    for s in statuses:
        if isinstance(s, str) and s in KNOWN_STATES:
            r["status_values"]["allowlisted"][s] = r["status_values"]["allowlisted"].get(s, 0) + 1
        else:
            r["status_values"]["other"] += 1
    counted = {**r["top_transitions"], **r["export_transitions"],
               "export_changes_without_top_change": r["export_changes_without_top_change"]}
    r["not_observed"] = sorted(k for k, v in counted.items() if v == 0)
    json.dump(r, sys.stdout, indent=2, sort_keys=True)
    print()


if __name__ == "__main__":
    main()
