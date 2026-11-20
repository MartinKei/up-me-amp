# Delta sync: research note

Date: 2026-11-20. Research only: no code change. No authenticated call, no plugin install,
no config change, no thread created. Amp CLI version: `0.0.1795165186-g8afd64`.

## Answer

The `amp` CLI does not provide a documented delta feed for all cached fields. It does provide
an experimental stream of thread lists. The stream can tell the sync process which threads to
export first. Two of the three change classes are already cheap. Agent state accounts for most
of the cost:

| Change class | Fields | Source today | Cost today |
|---|---|---|---|
| Metadata | title, `updated`, message count, folder (`tree`) | `amp threads list --json` | 2 list calls for each pass (paged by 500) |
| Archive membership | archived or not | difference of the list with and without `--include-archived` | included in the 2 list calls |
| State only | `agent_state`, `waiting_on_input`, status text | `amp threads export <id>`, one call for each thread | one export for each active thread on each pass (about 14 s for 17 active threads) |

The sync exports each active thread on each pass, because `updated` is not a state revision
([`crates/core/src/sync.rs`](../crates/core/src/sync.rs), comment at the export rule;
[architecture.md section 6](architecture.md#6-sync)).

## Evidence

### Installed CLI (local help only)

- `amp --help` lists `threads list` ("List all threads"), `threads search`, `threads export`,
  `threads raw` ("Export raw actor thread data as JSON"), and `top` ("Show live active threads").
- `amp threads list --help` lists `--json`, `--limit`, `--offset`, `--include-archived`,
  and `--installation-id`. It does not list a filter for updates since a given time.
- `amp top --help`: "Show a live list of active threads across all repositories." Option
  `--stream-jsonl`: "Stream a JSON line whenever the thread list changes (output schema is
  EXPERIMENTAL)".
- A short read-only check through the existing CLI login confirmed that `amp top --stream-jsonl`
  emits JSON lines with the keys `reconnecting`, `threads`, and
  `updatedAt`. The first line had zero threads, a later line had 10. Each thread row had the
  keys `executorConnected`, `id`, `project`, `status`, `title`, `updatedAt`, `url`, and
  `working`. The values of `status` are not documented. No `archived` or
  `waiting_on_input` key was seen.

### Official docs

| Source | Finding |
|---|---|
| [Threads](https://ampcode.com/docs/threads#organize-threads) | `amp threads list` is mentioned without flags. No CLI time filter; the "Last 24h" filter is in the web Activity page only. |
| [CLI settings](https://ampcode.com/docs/cli/settings) | `amp.notifications.enabled` plays a sound "when the agent completes a task or is blocked waiting for user input". It is a sound, not a hook. No hooks setting. |
| [Streaming JSON](https://ampcode.com/docs/cli/streaming-json) | `--stream-json` streams one `--execute` run of one thread. No state or approval events; the `result` message is "the only signal that the run is over". |
| [Plugins](https://ampcode.com/docs/customize/plugins), [Plugin API](https://ampcode.com/docs/plugin-api) | Events: `session.start`, `agent.start`, `tool.call`, `tool.result`, `agent.end`, `changes.prompt`. "There is no `session.end` event." No idle, archive, or approval-required event. Plugins run where the thread executes; coverage of orb and runner threads on other machines is not documented. |
| [External API: list](https://ampcode.com/api/external#workspace-threads-list) | `GET /api/v2/workspace/threads` has `updatedAfter` (requires `orderBy=updatedAt`) and `cursor`. With `orderBy=updatedAt`, a thread can "appear on two pages or on none; dedupe by `id`". No archived filter. |
| [External API: metadata](https://ampcode.com/api/external#threads-metadata-get) | The thread object has `archived`, `agentState` (`state`, `updatedAt`), `updatedAt`, `parentThreadID`, `creatorUserID`. States: `working`, `idle`, `awaiting_approval`, `error`. |
| [External API: events (SSE)](https://ampcode.com/api/external#threads-events) | `GET /api/v2/workspace/threads/events`, marked experimental. A `thread` event comes for each thread in a snapshot, then when a thread is created or its "title, agent state, archived state, or read state changes". Only your own threads updated in the last 24 hours. The server closes the stream after about 60 s; no `Last-Event-ID`; reconnect means a new snapshot. Sign in with Amp tokens only. |
| [External API: auth](https://ampcode.com/api/external#auth-m2m-app) | M2M apps: "Workspace admins create M2M applications"; the token acts for the whole workspace. "Sign in with Amp applications are not generally available." Scope for list, metadata, and SSE: `amp.api:threads.meta:read`. No rate limits documented. |
| Earlier probe ([architecture.md section 6](architecture.md#6-sync)) | Without a token, list, metadata, and SSE return HTTP 401. An approved token was never tested. |

## Options

### A. Safe CLI optimization (no new access)

1. Keep both list calls on each pass. Metadata and archive membership stay exact.
2. Export only some active threads on each pass, in tiers. A thread is "hot" when its list
   `updated` changed, or its last state was not `idle`, or `waiting_on_input` was true. Hot
   threads are exported on each pass. All other active threads are exported at least once
   in each staleness bound (for example 5 minutes).
3. Run the exports with a small, fixed concurrency (for example 4) and keep the 30 s timeout
   for each call.

This can reduce the number of exports in a routine pass. A state-only change on a quiet
thread can be late. The sync can also miss a state that changes and changes back between
exports. Do not use `updated` on its own to decide which threads to export.

### B. Bounded-staleness tiered polling

This is option A with a declared contract: metadata and archive membership are at most
one interval old; the state of a hot thread is at most one interval old; the state of a
cold thread is at most the bound old. The app and the hooks can show this age. Hooks then
fire late for cold threads. This is acceptable only if the operator accepts the bound.

### C. OAuth (External API)

- **M2M** (available now, if a workspace admin creates an app): poll the list with
  `orderBy=updatedAt&updatedAfter=<last pass>` and dedupe by `id`. The thread object has
  `archived` and `agentState`. Open questions: does `updatedAt` change on a state-only
  change (the object has a separate `agentState.updatedAt`), and what are the rate limits?
  The token reads the whole workspace, which is more access than this per-user tool needs.
  The secret must be stored safely. No archive or unarchive endpoint: actions stay on the CLI.
- **Sign in with Amp + SSE** (not generally available, experimental): the only real push
  source for all three change classes. It covers only your own threads of the last
  24 hours and needs a reconnect each 60 s, so a periodic full sync stays necessary.

### D. Hybrid: `amp top --stream-jsonl` as a trigger (promising)

The stream works through the CLI login, so it needs no new access. Use it only as a trigger,
never as the source of truth:

1. Keep the list sync (both lists) for metadata and archive membership, on the normal interval.
2. Keep a bounded full export of all active threads (option B), as the fallback.
3. Run one `amp top --stream-jsonl` process next to the sync. When a row of a known thread
   changes `working`, `status`, or `updatedAt`, or a new thread `id` appears, export only that
   thread at once. This gives fast state updates for the threads that work now.

Rules, because the schema is EXPERIMENTAL and the stream is not complete:

- A line with `reconnecting` true, an empty `threads` list, or the first lines after a start
  are not authoritative. Do not change any thread because of them. The observed stream
  started with zero threads and then had 10.
- A thread that is not in the stream is not archived, not idle, and not deleted for this
  reason. Only the list sync and the export decide these values.
- `working` and `status` are a hint. The stored `agent_state` and `waiting_on_input` come
  only from `amp threads export`.
- Ignore fields that the sync does not use. If a row lacks required fields, do not use it
  as a trigger. Restart after a process exit or read error, with a delay between attempts.
  Silence alone does not indicate a failure: the CLI can send data only when the list changes.

Open questions, to measure before you build it: the values of `status`, and whether a
change to `awaiting_approval` or to waiting for input changes a row (no such key was seen);
the scope of the stream (account or this machine; threads on runners and orbs); how often
it sends lines; the cost of one long-lived process.

### E. Other candidates

- A plugin on `agent.start` and `agent.end` could signal `uma` to sync one thread. It needs a
  plugin install, which changes the operator's Amp setup, and it covers only threads that
  load the plugin. It gives no archive or approval event.

## Measurement of `amp top --stream-jsonl` (2026-11-20)

Probe: [`tests/top-probe.py`](../tests/top-probe.py), tested by
[`tests/top-probe-test.sh`](../tests/top-probe-test.sh) with a fake `amp`. The probe runs
`amp top --stream-jsonl` for a fixed time and exports some of the threads that the stream
shows, on a timer. It calls only `amp top --stream-jsonl` and `amp threads export <id>` (a
guard refuses all other forms). It prints aggregate counts only and stores no raw response.
Each export ends at the sample end at the latest.

Commands (both exit 0):

```sh
bash tests/top-probe-test.sh
python3 -I tests/top-probe.py --duration 120 --export-every 30 --max-exports 16 --max-threads 5 --export-timeout 30
```

Real sample through the existing CLI login, 120 s (an earlier 90 s sample of the first probe
version gave the same picture):

| Item | Result |
|---|---|
| Stream lines | 2 in 120 s: 1 empty frame, then 1 frame with 10 threads after 1.5 s. 0 parse errors, 0 `reconnecting` frames. |
| Row keys | All 8 keys in all 10 rows; no unknown keys; `working` always a bool. |
| `status` values | 6 distinct strings: 1 allowlisted (`working`), 5 not allowlisted (counted, not printed). |
| `executorConnected` | `false` for 10 of 10 threads. |
| Exports | 15 calls for 10 threads, 0 failures, 0 timeouts. |
| Export omissions | `agentState.state` absent in 0 of 15; `statusMessage.waitingOnInput` absent in **12 of 15**. |
| Executor coverage (export `env.initial.runnerID`) | runner ID set: 8 threads (class runner); null: 1; key absent: 1. These 2 stay **unknown**. |
| `meta.executorType` | present in 10 of 10, value not allowlisted in 10 of 10: unknown, no class taken from it. |
| `top` row vs. export state | `working=false`: export `idle` 12 times. `working=true`: `running_tools` 2, `working` 1. No disagreement seen. |

Observed transitions: none. Not observed in the sample: `working` false to true and true to
false, `status` and `updatedAt` changes, rows that disappear or come back, export changes of
the agent state or of `waitingOnInput`, and export changes without a `top` change. So these
stay **unknown**: whether a `top` line comes for a change to `awaiting_approval` or to waiting
for input, and how fast the stream reports a change.

Findings:

- The stream sends a line only when its list changes: in a quiet period it is silent. A
  quiet stream is no evidence that nothing changed.
- `executorConnected` is not an executor class: it was `false` also for the 8 runner
  threads. Use the export `runnerID` to find runner threads; everything else stays unknown.
- `waitingOnInput` is usually absent from the export. Absent is an omission, not `false`. The
  production sync reads an absent value as `false` (`unwrap_or(false)` in
  [`crates/core/src/amp.rs`](../crates/core/src/amp.rs)); the probe does not. This needs a
  decision before a hook relies on `waiting_on_input`.
- Time correlation limit: the probe reads all pending stream lines before and after each
  export. It matches a `top` change to an export pair by arrival order only. A change between
  two exports that is back to the old value at the second export is not seen.

To observe transitions, repeat the sample while a thread works, waits for approval, and
waits for input (the operator starts these; the probe never does).

## Recommendation

1. Measure option D first. Compare stream frames with the result of exports during known
   state changes. Check scope, disconnect behavior, and export count.
2. If the measurements are useful, add an optional mode that uses the stream as a trigger.
   Keep the list checks and a periodic full export. Keep the current mode as the fallback.
3. Later: Sign in with Amp + SSE when Amp makes it generally available. Use M2M only if the
   workspace admin accepts a token with access to the whole workspace.

## Implementation (2026-11-20)

Option D on top of option B is available as an option: `uma sync --watch --delta --interval 60
--reconcile-interval 300`. The plain mode stays the default, also in the desktop app and in the
generated LaunchAgent. The tests use a fake `amp` with a fake stream
([`crates/cli/tests/delta.rs`](../crates/cli/tests/delta.rs)).

Fixture counts, exports for each pass of the same workload (3 active threads; 3 unchanged
passes, then a state change of one thread with a stream hint, then 2 passes):

| Mode | Exports for each pass | Events for each pass |
|---|---|---|
| Plain `--watch` | 3, 3, 3, 3, 3, 3 | 0, 0, 0, 1, 0, 0 |
| `--watch --delta` | 0, 0, 0, 1, 0, 0 | 0, 0, 0, 1, 0, 0 |

In both modes, the 4th pass records the change.

A state-only change without a hint (the list timestamp stays the same) is not exported by the
routine passes; the next full pass repairs it. Short changes between two observations can be
missed, and hooks are not an event log.
