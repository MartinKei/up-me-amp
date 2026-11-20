# up-me-amp

up-me-amp is a macOS helper for [Amp](https://ampcode.com/). It keeps a local SQLite cache of
your Amp threads, shows them as a tree, an archive, and a graph, and gives thread actions. The
CLI `uma` reads the same cache in a few milliseconds, and hooks can notify other tools.

For the design and the decisions, see [architecture.md](architecture.md).

## Install

Requirements: macOS, the `amp` CLI (logged in), Rust (stable), Node.js (for the tests), and
optionally [herdr](https://herdr.dev/) for terminal workspaces.

1. Build the CLI and the app, and install both **outside `~/Documents`**. A LaunchAgent
   cannot run a binary inside `~/Documents` (macOS privacy protection; verified: the agent
   starts but never syncs):
   ```sh
   cargo build --locked --release -p uma
   mkdir -p ~/.local/bin ~/Applications
   install -m 755 target/release/uma ~/.local/bin/uma
   bash app/bundle-macos.sh "$HOME/Applications/up-me-amp.app"
   ```
2. Create the folders for LaunchAgents and logs:
   ```sh
   mkdir -p ~/Library/LaunchAgents ~/Library/Logs
   ```
3. Optional: start the app at login. The script prints a LaunchAgent plist; you install it:
   ```sh
   bash app/login-plist.sh "$HOME/Applications/up-me-amp.app" > ~/Library/LaunchAgents/dev.up-me-amp.desktop.plist
   launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/dev.up-me-amp.desktop.plist
   ```
4. Optional: keep the cache current in the background. `--amp-bin` and `--log` are required:
   ```sh
   ~/.local/bin/uma launchd plist --amp-bin "$(command -v amp)" --log "$HOME/Library/Logs/up-me-amp-sync.log" --interval 60 > ~/Library/LaunchAgents/dev.up-me-amp.sync.plist
   launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/dev.up-me-amp.sync.plist
   ```
   The LaunchAgent generator does not enable hooks: the agent runs `uma sync --watch`
   without `--hooks`. For hooks, run `uma sync --watch --hooks hooks.toml` yourself.
   To remove an agent: `launchctl bootout gui/$(id -u)/<label>` and delete its plist.

The cache is `~/Library/Application Support/up-me-amp/up-me-amp.db` (`UMA_DB` overrides it).

## Use

- `uma sync` polls Amp once; `uma sync --watch --interval 60` keeps polling.
- `uma sync --hooks hooks.toml` runs your programs after each commit. Example:
  ```toml
  [[hook]]
  on = "agent_state:running_tools->idle"
  run = "/absolute/path/to/program"
  ```
  The program gets `AMP_THREAD_ID`, `AMP_FIELD`, `AMP_OLD`, `AMP_NEW`, and `AMP_CWD`.
- `uma ls` (active), `uma ls --archived`, `uma ls --all`, `uma ls --state idle`, `--json`;
  `uma get <thread ID>`.
- The app: the window shows at once. Close hides it; Cmd+Option+U, the Dock icon, and the
  menu bar item show it again. Tabs: Threads (tree), Graph, Archive. Mine/All filters by the
  Amp creator. Select a thread for its actions:
  - **Open in Amp** opens the exact thread in the Amp desktop app.
  - **Archive / Unarchive** calls `amp threads archive`.
  - **Open terminal** opens the thread folder: herdr when it runs (focus or open the
    worktree, or create the managed worktree `<source parent>/<name>-uma-worktrees/<thread ID>`
    on branch `uma/<thread ID>` for a Git subfolder; committed files only), else the terminal
    app (`UMA_TERMINAL_APP`, default Terminal).
  - **Fork** creates a new thread whose first turn gets the parent URL and your task, and
    records a local link. **Spawn** asks an idle parent to create the child, so Amp records the
    parent; it shows only children that Amp recorded.

## Current limitations

- The sync polls the `amp` CLI; it is not a real-time stream. Each poll exports every active
  thread (about 14 s for 17 active threads).
- The REST API and its SSE stream need credentials that are not generally available (M2M app
  by a workspace admin; "Sign in with Amp" not generally available). Not used.
- Spawn depends on the Amp agent: an orb needs plan or credits; a local executor is not
  supported for Spawn; a runner works (verified with the operator's runner).
- Fork memory for a partial fork (child created, first turn failed) is in memory only.
- Mine/All: today `amp threads list` returns only your own threads, so Mine equals All.
- The graph: nodes on one line can hide a link line (the accessible link list has all links).
- The executor of a thread (`executorType`) is undocumented and cannot identify runner threads.
- GUI tests need an unlocked session; they skip (exit 77) when the screen is locked.
- A LaunchAgent cannot run a binary inside `~/Documents`; install `uma` outside it.
- The LaunchAgent generator does not enable hooks (see Install).

## Phase reports

| Phase | Content | Status | Evidence |
|---|---|---|---|
| 1 | SQLite cache, polling sync, `uma` CLI | accepted | core + CLI tests |
| 2 | Hooks, launchd agent, REST probe (fails safely without credentials) | accepted | `crates/cli/tests/hooks.rs`, `tests/launchd-smoke.sh` |
| 3 | Native shell (instant window, menu bar, hotkey, Dock, login agent), tree, archive, Open in Amp | accepted | `tests/desktop-shell-noninteractive.sh`, `tests/views-live.sh`, `tests/amp-open-live.sh` |
| 4 | Graph, Fork, Spawn, Mine/All, palette, sync indicator, Open terminal (herdr worktrees) | accepted | `tests/graph-live.sh`, `tests/ui-live.sh`, `tests/terminal-live.sh`, `tests/runner-spawn-live.sh` |
| Final | End-to-end acceptance gate | this change | `bash tests/acceptance.sh` |

## Test commands

**Primary gate** (reproducible; fixtures only; no real Amp writes, no global input, no focus
change, never the operator's herdr session; GUI stages skip with 77 when locked):

```sh
bash tests/acceptance.sh
```

It runs these stages:

| Stage | Command | New or earlier |
|---|---|---|
| 1 docs | `bash tests/docs-check.sh` | new |
| 2 app unit, IPC, Node, lint | `bash tests/views-noninteractive.sh` | earlier (phases 3–4) |
| 2 core and CLI | `cargo test --locked -p uma-core -p uma` (+ fmt, clippy) | earlier (phases 1–2, 4) |
| 3 launchd | `bash tests/launchd-smoke.sh` | earlier (phase 2) |
| 4 native shell close, no focus | `bash tests/desktop-shell-noninteractive.sh 20` | earlier (phase 3) |
| 5 end-to-end WebKit | `UMA_LIVE_GUI=1 bash tests/e2e-webkit.sh` | new |
| 6 isolated herdr worktrees | `UMA_LIVE_HERDR=1 bash tests/terminal-live.sh` | earlier (phase 4) |

**Optional live tests** (each verified earlier; not in the primary gate):

| Command | What it touches |
|---|---|
| `UMA_LIVE_GUI=1 bash tests/views-live.sh` | test window, no focus |
| `UMA_LIVE_GUI=1 bash tests/graph-live.sh` | test window, no focus |
| `UMA_LIVE_GUI=1 bash tests/ui-live.sh` | test window, no focus |
| `UMA_LIVE_AMP=1 bash tests/amp-open-live.sh` | quits and opens the real Amp app (needs approval) |
| `UMA_LIVE_AMP_WRITE=1 cargo test -p up-me-amp --test fork_spawn_live -- --ignored --nocapture` | creates disposable real Amp threads (needs approval; uses credits) |
| `UMA_LIVE_AMP_WRITE=1 bash tests/runner-spawn-live.sh` | the operator's runner and disposable threads (needs approval) |
| `bash tests/phase2-cli-fallback.sh` | network probe of the Amp API without credentials |

**Global-input tests** (post HID events; only on a machine nobody uses):
`bash tests/desktop-shell-smoke.sh` (hotkey, Dock click, login agent; uses `tests/desktop-shell.swift`).

## Not shipped: executor picker and badges

The executor picker (choose a runner or an Amp orb for Fork and Spawn, with the orb
preselected when both are available) and the executor badges are **not shipped**. The request
is open. A prerequisite review found that Amp documents no authoritative signal for orb
availability and no inventory of remote runners, and that the thread executor field is
undocumented (runner threads report `local-client`). A local runner can be listed with
`amp runner list --json`. The decisions in the review report are still needed before this work
can start. Today Fork runs the first turn with the local `amp` CLI, and Spawn asks the parent
agent; neither offers an executor choice.
