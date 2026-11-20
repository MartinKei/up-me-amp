# up-me-amp: architecture and decisions

This document records the decisions from the design session on 2026-11-20. It also records how the parts of up-me-amp work together. For the product idea, see [`IDEA.md`](../IDEA.md).

The implementation plan for phase 1 is in `~/Documents/nowa/git/app-prompts/up-me-amp-phase-1-plan.md`.

## 1. Goals

- Sync all Amp threads and their relations into a local database.
- Show the threads in a tree view, a graph view, and an archive view.
- Give actions for each thread: open in Amp, archive and unarchive, fork, and open in terminal or herdr.
- Give a fast CLI that reads the local database.
- Start scripts when the state of a thread changes, to send messages to agents in herdr.
- Show the app window instantly, even before the data is loaded.

## 2. Decisions

| Topic | Decision | Reason |
|---|---|---|
| App name | up-me-amp. The CLI is `uma`. The repository folder stays `amp-me-up`. | Decision of the user. |
| Desktop app | Tauri 2 | It gives the most freedom for rendering, because it can use web graph libraries. Electron is too slow and too heavy. Native Swift starts faster, but it makes the graph view difficult. |
| Core language | Rust | One language for the sync, the CLI, and the Tauri backend. A Rust CLI starts in about 5 ms. |
| Storage | SQLite in WAL mode | The CLI and the app read the file directly, without a running daemon. Many readers can read while one writer writes. Shell scripts can use `sqlite3`. |
| Writer | Only the sync process writes to the database. | This prevents write conflicts. |
| Instant window | The app stays in the menu bar. It hides the window and does not quit. It shows the window before it loads data. | A hide and show takes less than 50 ms. A cold start of Tauri takes about 200–400 ms. |
| Data source, phase 1 | The `amp` CLI | It works now and needs no extra token. |
| Data source, phase 2 | REST API v2 and its SSE event stream, if the API test passes | It is faster and it sends live state changes. |
| Open in Amp | `open -a Amp "https://ampcode.com/threads/<id>"` | Tested: Amp shows the correct thread. `open "amp://threads/<id>"` only brings Amp to the front. |
| Fork | Two actions: "Fork" and "Spawn from thread". See section 6. | Amp removed its Fork command, and the API does not let a client set the parent of a thread. |

## 3. Facts that we verified

These facts come from tests on 2026-11-20 with Amp CLI `0.0.1794974444` and herdr `0.9.5`.

- `amp threads list --json` gives `id`, `title`, `updated`, `tree`, and `messageCount`. It has no state field and no archived field. The maximum `--limit` is 500.
- `--offset` works: `--offset 1` returns the second row. The phase 1 reviewer verified this.
- `updated` in the list is not a state revision. In one sample, it matched `meta.lastUserMessageAt` from the export. A change of the agent state does not need to change it.
- `tree` had the form `file:///<absolute path>` in all samples. Other forms are not observed.
- A thread is archived when it is in the list with `--include-archived` and not in the list without it.
- `amp threads export <id>` takes about 0.5 s. It gives:
  - the agent state in `meta.lastKnownAgentState.state`
  - the status text and the input flag in `meta.statusMessage.text` and `meta.statusMessage.waitingOnInput`
  - the parent thread in `messages[0].meta.fromExecutorThreadID`
- The agent state has more values than the REST docs list. For example, `running_tools` occurs.
- `amp threads raw <id>` returns `403`. Do not use it.
- `amp threads archive [--unarchive] <id>` archives and unarchives a thread. The REST API has no archive endpoint.
- `Amp.app` registers the URL schemes `amp` and `amp-macos`.
- `herdr worktree list --cwd <repo>` returns JSON. Each worktree that herdr has open has an `open_workspace_id`.
- `herdr status server` prints `status: running` when herdr runs.

## 4. Components

```
amp-me-up/
  crates/core/   Rust library: SQLite schema and queries, sync, calls to amp and herdr, hooks
  crates/cli/    `uma` binary: queries, sync, sync --watch
  app/           Tauri 2 app (phase 3)
  docs/          this document
```

```mermaid
flowchart LR
  AMP[Amp: amp CLI, later REST + SSE] -->|sync| SYNC[uma sync --watch<br/>launchd agent]
  SYNC -->|only writer| DB[(SQLite<br/>WAL)]
  SYNC -->|on change| HOOKS[hook scripts]
  HOOKS --> HERDR[herdr agents]
  DB --> CLI[uma ls / get]
  DB --> APP[Tauri app]
  APP -->|actions| AMPACT[amp CLI, open -a Amp, herdr]
```

The sync runs as a separate process, so the hooks also run when the app is closed.

## 5. Data model

The database is at `~/Library/Application Support/up-me-amp/up-me-amp.db`. The environment variable `UMA_DB` overrides the path.

- `cwd` comes from `tree`. The sync accepts a plain absolute path and a local `file://` URI. For all other values, `cwd` is `NULL`.
  - The sync checks the raw authority of a `file://` URI before it decodes the URI. The authority must be empty (`file:///…`) or `localhost` (`file://localhost/…`).
  - Thus `file://localhost%2Ftmp` and `file://%2Ftmp` give `NULL`.
- The sync never deletes rows. A thread that Amp does not return keeps its last row.

| Table | Content |
|---|---|
| `threads` | One row for each thread: `id`, `title`, `cwd`, `archived`, `agent_state`, `waiting_on_input`, `status_text`, `parent_id`, `message_count`, `updated_at`, `synced_at` |
| `links` | Relations that Amp does not store: `from_id`, `to_id`, `kind`, `source` (`local` or `amp`), `created_at` |
| `events` | One row for each change of `agent_state`, `archived`, or `waiting_on_input`: `thread_id`, `field`, `old`, `new`, `at` |

The graph uses two sources of relations:
1. `threads.parent_id`, which Amp sets.
2. `links`, which up-me-amp writes for its own forks.

Each thread has at most one primary parent: the Amp parent, else the local parent with the
smallest thread ID. The primary parents give the tree layout and the arrow keys. A primary
parent that closes a cycle is rejected, and the thread becomes a root. All other relations
stay visible as secondary links.

## 6. Sync

The phase 1 sync is **polling**. It is not a real-time stream. A change is visible only after the next poll.

One sync pass:

1. Start an `IMMEDIATE` transaction. This takes the write lock before the data collection, so two passes cannot interleave. WAL readers stay available.
2. Read the inclusive list (`--include-archived`) and the active list. Page each list with `--limit 500 --offset N` until a page is shorter than 500.
3. Remove duplicate IDs. Stop with an error on a full page that has only known IDs.
4. Stop with an error when an active ID is not in the inclusive list. Write nothing.
5. Mark an observed thread as archived when it is not in the active list.
6. Export these threads with `amp threads export`:
   - every active thread, on each pass, because `updated` is not a state revision
   - an archived thread on first sight, on a changed `updated`, or on the transition to archived
7. Compare the old and the new values. Write an `events` row for each change. The first snapshot of a thread writes no event.
8. Commit. On any list or export failure, roll back the full pass.

Rules:

- Each `amp` call has a 30 s timeout. The timeout applies until the `amp` process has exited and both of its output pipes are closed. A descendant that keeps a pipe open thus cannot block the sync.
- On a timeout, the sync kills the process group of the call. It does not wait for the pipe readers.
- A read error on a pipe is an error of the pass.
- The sync reads the known export fields with typed serde structs. The export must be a JSON object. A known field with a wrong type is an error, and the pass rolls back. The sync does not record such a field as `null` or `false`.
- A one-shot `uma sync` exits nonzero on a failure.
- `uma sync --watch` logs a failure and retries after the interval. The interval must be positive. The default is 60 seconds.
- Cost: one export for each active thread, one after the other. On the live account, one pass takes about 14 s for 17 active threads.

**Optional delta mode** (`uma sync --watch --delta --interval 60 --reconcile-interval 300`):

- A full pass is the pass above. A routine pass reads both lists too, but exports only new threads, archive transitions, changed list data (`updated`, title, message count, folder), threads with a creator that was never read, and the hinted threads.
- Hints come from a long-lived `amp top --stream-jsonl` child (EXPERIMENTAL schema). A row is hinted when its `working`, `status`, or `updatedAt` changes. The first valid frame after a start or a reconnect hints all its rows. A frame counts only with `reconnecting: false` and at least one valid row. An absent, empty, reconnecting, or malformed frame or row changes nothing. The stream never writes a value; it never marks a thread archived or idle.
- A full pass runs first, at the first pass after `--reconcile-interval` seconds (monotonic time since the last successful full pass), and while the stream is not usable. A failed pass keeps its hints and does not move the full deadline. Hooks still run after the commit.
- The reader is bounded (signatures, hints, line length), prints no stream text, and retries a dead stream at the watch interval. On SIGTERM, SIGINT, or SIGHUP, uma stops the child before it exits.
- See [sync-deltas.md](sync-deltas.md) for the research and the measurement.

**Phase 2 data source:** keep the Amp CLI as the data source. The [Amp External API reference](https://ampcode.com/api/external) requires OAuth with `amp.api:threads.meta:read` for list, metadata, and SSE. SSE requires a Sign in with Amp token. Amp restricts access to that experimental feature.

The read-only probe returned HTTP 401 for workspace list, thread metadata, and SSE without an External API token. No approved token was available. This result proves that unsigned requests fail. It does not test an approved token. Do not enable REST or SSE on this evidence.

Run `bash tests/phase2-cli-fallback.sh` to repeat the unsigned probe and verify two live CLI syncs in a temporary database. To test an approved token, supply it through `UMA_AMP_ACCESS_TOKEN` and run `python3 tests/probe-amp-api.py`. Do not put the token on the command line. Use an account with a thread in the supported 24-hour list window. The probe prints endpoint results only. It does not write a database. Exit 0 means all three checks passed. Exit 77 means Amp denied access. Exit 1 means the probe could not verify access.

## 7. Thread actions

### Open in Amp

```sh
open -a Amp "https://ampcode.com/threads/<id>"
```

### Archive and unarchive

```sh
amp threads archive <id>
amp threads archive --unarchive <id>
```

### Fork

"Fork" creates an independent thread. It does not change the parent.

1. Run `amp threads new`. It prints the URL of the new thread.
2. Send the first prompt with the URL of the parent:
   ```sh
   amp threads continue <new-id> -x "Continue the work from https://ampcode.com/threads/<parent-id>. Read that thread first. Then: <task>"
   ```
3. Write a row into `links` with `kind = 'fork'` and `source = 'local'`.

Amp does not know this relation. Only up-me-amp shows it.

### Spawn from thread

"Spawn from thread" lets the parent thread create the child. Amp then sets the parent relation itself.

```sh
amp threads continue <parent-id> -x "Create a new thread for this task: <task>. Give it the relevant context."
```

- The UI enables this action only when the parent is `idle`.
- The parent gets an extra message, and its agent runs one turn.

### Open in terminal or herdr

1. Run `herdr status server`.
2. If herdr does not run, open the configured terminal at the `cwd` of the thread. Stop.
3. Run `herdr worktree list --cwd <cwd>`.
4. If a worktree with the path `cwd` has an `open_workspace_id`, run `herdr workspace focus <open_workspace_id>`. Stop.
5. If a worktree with the path `cwd` exists, run `herdr worktree open --path <cwd>`. Stop.
6. If no worktree exists, run `herdr worktree create --branch <branch> --path <cwd>`.

## 8. CLI

| Command | Function |
|---|---|
| `uma ls` | List the active threads: state, id, title |
| `uma ls --archived` | List the archived threads |
| `uma ls --all` | List all threads |
| `uma ls --state <state>` | Filter by agent state |
| `uma ls --json` | Give the output as JSON |
| `uma get <id>` | Show one thread as JSON |
| `uma sync` | Sync one time |
| `uma sync --watch --interval <s>` | Sync in a loop |

- `uma ls` and `uma get` open the database read-only. They never create a directory, a file, or the schema. When the database file does not exist, they fail with "run `uma sync` first".
- `--archived` and `--all` cannot be used together.
- `UMA_AMP_BIN` and `UMA_AMP_TIMEOUT_MS` override the `amp` binary and the timeout. The tests use them with a fake `amp` script.
- Tested: `uma ls` takes about 4 ms for 20 threads.

## 9. Hooks (phase 2)

Hooks are off unless you pass `--hooks <path>` to `uma sync`. Use only a trusted TOML file. The sync runs each matching program after it commits the transaction. An initial snapshot or a rollback does not start hooks.

The program receives these environment variables:

- `AMP_THREAD_ID`
- `AMP_FIELD`
- `AMP_OLD`
- `AMP_NEW`
- `AMP_CWD`

The program reads the thread JSON from stdin. Missing values in `AMP_OLD`, `AMP_NEW`, and `AMP_CWD` are empty strings.

Get the absolute path to Herdr with `command -v herdr`. Replace `/absolute/path/to/herdr` with that path. Set the agent target in `args`.

```toml
[[hook]]
on = "agent_state:running_tools->idle"
run = "/absolute/path/to/herdr"
args = ["agent", "prompt", "my-coordinator", "An Amp thread is idle."]
timeout_ms = 10000
```

Save the file as `hooks.toml`. Run `uma sync --watch --hooks ./hooks.toml`.

The `on` field matches one exact `field:old->new` change. The sync passes `args` as literal arguments and does not run a shell. To use thread data in a message, use a trusted script. Do not evaluate thread values as commands.

Hooks run in configuration order for each event. The default timeout is 10 seconds. After a timeout or error, the sync logs the error and continues. The sync discards hook output. It does not retry hooks or replay events after a restart.

### LaunchAgent (macOS)

Run `cargo install --locked --path crates/cli` from the repository root. Sign in to Amp as the same macOS user. Confirm that `amp threads list` works.

Run these commands from the user's macOS session. Do not use `sudo`. If the agent already runs, stop it before you replace its plist.

```sh
agent="$HOME/Library/LaunchAgents/dev.up-me-amp.sync.plist"
mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
"$HOME/.cargo/bin/uma" launchd plist --amp-bin "$(command -v amp)" \
  --log "$HOME/Library/Logs/up-me-amp-sync.log" --interval 60 > "$agent" &&
  plutil -lint "$agent" && launchctl bootstrap "gui/$(id -u)" "$agent"
```

`uma launchd plist` writes XML to stdout. It does not install or start the agent. The plist records the absolute paths to `uma`, Amp, the database, and the log. Set `UMA_DB` to an absolute path before you generate the plist to use a different database. The agent starts at login and runs `uma sync --watch` without the app. It waits 60 seconds after each pass by default. It does not enable hooks.

Use `launchctl print "gui/$(id -u)/dev.up-me-amp.sync"` to inspect the agent. Use `launchctl bootout "gui/$(id -u)/dev.up-me-amp.sync"` to stop it. Remove the plist to prevent a start at the next login.

Run `bash tests/launchd-smoke.sh` from a macOS GUI session to test the lifecycle. The test uses a unique agent label, a temporary database, and a fake Amp CLI. It removes the agent after the test.

## 10. Desktop app (phase 3)

- The app starts at login and stays in the menu bar.
- A global hotkey and a Dock click show the window. Closing the window hides it.
- The window is visible from the start and has a native background color. The app does not wait for the frontend before it shows the window.
- The frontend is plain ES modules without a framework. The first view is in the bundle. The app loads the graph module only when you open the graph view.
- The frontend asks the Rust backend for a SQLite snapshot after it renders the empty shell.
- Views: tree, graph (HTML cards and SVG connectors, no third-party library), and archive.

## 11. Phases

| Phase | Content | Status |
|---|---|---|
| 1 | Cargo workspace, SQLite schema, polling sync through the `amp` CLI, `uma ls`, `uma get`, `uma sync --watch` | Accepted |
| 2 | CLI data source, hooks, launchd agent (REST and SSE need access that is not generally available) | Accepted |
| 3 | Tauri 2 app: native shell, menu bar, tree, archive, Open in Amp | Accepted |
| UI | Table and menu, Settings, graph with HTML cards and no third-party graph library | See [README.md](README.md) |
| 4 | Graph, Fork, Spawn from thread (live-verified on the operator's runner), Mine/All, Open terminal with herdr worktrees | Accepted |
| Final | End-to-end acceptance gate `bash tests/acceptance.sh` | See [README.md](README.md) |

The executor picker and the executor badges are not shipped; see [README.md](README.md).
Install, use, current limitations, and the exact test commands are in [README.md](README.md).

## 12. Open questions

1. Can this project get approved Sign in with Amp access for the External API? If it can, run the read-only probe in section 6.
2. What are the rate limits of the REST API?
3. Does `open -a Amp` also show the correct thread when Amp is closed before the command runs?
4. Can the Amp agent read the parent thread when the first prompt contains only its URL? Test this with the first fork.
