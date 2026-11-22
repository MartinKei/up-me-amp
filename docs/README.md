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
- Optional delta sync: `uma sync --watch --delta --interval 60 --reconcile-interval 300`
  (`--delta` needs `--watch`; `--reconcile-interval` needs `--delta`, default 300). Each sync
  reads both lists. Between full syncs, a sync exports only new threads, changed list data,
  archive changes, and the threads that `amp top --stream-jsonl` names as changed (a hint
  only). A full sync runs first, at the first sync after each reconcile interval, and while the
  stream does not work. The desktop app and the generated LaunchAgent keep the plain mode.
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
  menu bar item show it again. Tabs: Threads, Graph, Archive. Mine/All filters by the Amp
  creator; Mine is the default on the first run, and an explicit choice is kept.
- Threads and Archive are one table: Title (with the hierarchy as indentation), Status,
  Folder, Updated, and Actions. An archived thread has a grey dot. Each row has icon buttons:
  Open in Amp, Archive/Unarchive, and More (the same menu as a right-click on the row).
- The row menu: **Open in Amp**, **Fork…**, **Spawn…**, **Archive/Unarchive**, **Open
  terminal**. An action that is not possible stays visible, disabled, with its reason (for
  example: Fork and Spawn need an unarchived thread; Spawn needs an idle thread; Open terminal
  needs a local folder). Nothing is unarchived implicitly.
  - **Open in Amp** opens the exact thread in the Amp desktop app.
  - **Archive / Unarchive** calls `amp threads archive`.
  - **Open terminal** opens the thread folder: herdr when it runs (focus or open the
    worktree, or create the managed worktree `<source parent>/<name>-uma-worktrees/<thread ID>`
    on branch `uma/<thread ID>` for a Git subfolder; committed files only), else the terminal
    app (`UMA_TERMINAL_APP`, default Terminal).
  - **Fork…** asks for the task in a dialog, then creates a new thread whose first turn gets
    the parent URL and the task, and records a local link. **Spawn…** asks for the task, then
    asks the idle parent to create the child, so Amp records the parent; it shows only
    children that Amp recorded.
- Focus: each activation of Threads, Graph, or Archive (click, tab keys, or shortcut) selects
  and focuses the first row or card. An empty view keeps the focus on its tab. On a cold
  open, the first row gets the focus when the first rows arrive, unless you already used
  the window (Search, a button, a dialog, or Settings). A sync or a filter keeps the
  selection; when the selected thread is gone, the row at its position takes over.
- **Find in Herdr** (opt-in, see the root README): the row and graph-card menu shows it only
  when `herdr status server --json` reports `running` and `compatible`, and `herdr agent list`
  has an `amp` agent with a non-empty `terminal_id` whose token `amp_thread` is exactly this
  thread. The menu opens at once; the item is added when the check answers, and only to the
  same open menu. A click checks again, then runs `herdr agent focus <pane>` (the focused
  match first, then the lowest pane ID). The token comes from the opt-in Amp plugin
  `integrations/amp/up-me-amp-herdr.js` (`amp.activeThread`, TTL 60 s, refresh 20 s, one
  report at a time).
- Keys: Tab reaches the row and its buttons; Up/Down move between rows; Page Up/Page Down
  go to the first/last visible row (in the graph: the first/last card); Enter (or a double
  click) opens the thread in Amp; Shift+F10 or the menu key opens the row menu. Text fields
  keep their standard keys. There is no WebKit menu (no Reload); a right-click outside a row
  or a graph card does nothing.
- The graph shows one card for each active thread: the full title, the status, and the
  folder when it is known. Each tree depth has its own lane. A card has one primary parent:
  the Amp parent, else the local parent with the smallest thread ID. A primary parent that
  closes a cycle is not used, and the card becomes a root. Other links stay visible as
  dashed lines ("second parent").
  - Mouse: a click selects a card, a double click opens it in Amp, and a right-click shows
    the same menu as a table row.
  - Keys: Tab reaches the graph. Left goes to the primary parent, Right to the first child,
    and Up/Down to the previous or next sibling. Enter opens the card in Amp, and Shift+F10
    or the menu key opens the menu.
  - Zoom: the buttons −, the percentage (reset to 100%), and + below the graph change the
    zoom in 10% steps from 50% to 200%. Cmd+mouse wheel over the graph zooms around the
    pointer; a wheel without Cmd scrolls. The zoom stays across sync updates and tab
    changes until the app quits. The zoom of the app window does not change.
  - The cards show no executor (orb, runner, or local). The cache has no confirmed executor
    data, and the undocumented `executorType` cannot identify a runner thread.
- Settings (the gear button or Cmd+,; Esc or Done closes):
  - Appearance: System (the default), Dark, or Light. The graph uses the same palette.
  - Preferred executor: Amp orb (the default), Runner, or Local. This is a preference only.
    It does not start an orb or a runner, and Fork and Spawn do not use it yet.
  - Keyboard shortcuts for the selected row: Open in Amp Cmd+Option+O, Fork Cmd+Option+F,
    Spawn Cmd+Option+S, Archive/Unarchive Cmd+Option+A, Open terminal Cmd+Option+T, and
    Search Cmd+F; views: Show Threads F1, Show Graph F2, Show Archive F3. Select a shortcut
    and press the new keys; Esc cancels. A thread action needs Cmd or Ctrl. A view shortcut
    needs Cmd or Ctrl, or is a plain F1, F2, or F3. The app rejects a shortcut that another
    action uses or that text editing or macOS uses (for example Cmd+C, Cmd+Q). Reset puts
    back one default or all defaults. In a text field, only Search and the view shortcuts
    work.
  - Each tab shows its current view shortcut in its tooltip, for example "Graph (F2)", and
    in `aria-keyshortcuts` for screen readers. A rebind or a reset updates both at once.
  - The window handles all these keys itself. They are not global shortcuts: they work
    only when the up-me-amp window has the focus. On some Macs, F1 to F3 control the screen
    brightness or Mission Control; then press Fn with the key.
  - Cmd+Option+U (show the window from anywhere) is fixed. It is a native global shortcut,
    and a safe test of a change and its rollback is not available.
  - The app keeps the settings in its WebKit storage.

## Current limitations

- The sync polls the `amp` CLI; it is not a real-time stream. Each poll exports every active
  thread (about 14 s for 17 active threads), except the routine syncs of `--delta`.
- Delta sync: a short state change (working, waiting for approval, waiting for input) or a
  short archive and unarchive between two observations can be missed. A state change without
  a stream hint shows only after the next full sync. Hooks run only for the changes that a sync
  sees: hooks are not an event log. `amp top --stream-jsonl` has an EXPERIMENTAL schema.
- The REST API and its SSE stream need credentials that are not generally available (M2M app
  by a workspace admin; "Sign in with Amp" not generally available). Not used.
- Spawn depends on the Amp agent: an orb needs plan or credits; a local executor is not
  supported for Spawn; a runner works (verified with the operator's runner).
- Fork memory for a partial fork (child created, first turn failed) is in memory only.
- Mine/All: today `amp threads list` returns only your own threads, so Mine equals All.
- The executor of a thread (`executorType`) is undocumented and cannot identify runner threads.
- GUI tests need an unlocked session; they skip (exit 77) when the screen is locked.
- A LaunchAgent cannot run a binary inside `~/Documents`; install `uma` outside it.
- Keyboard keys and the mouse wheel are unit-tested only; the live tests inject no keys and
  no mouse input. The live tests use AXPress, which runs the click handler of a button.
- Find in Herdr, tested live: in an isolated Herdr 0.9.5 session, `pane report-metadata` with
  `--token` and `--ttl-ms` is returned by `pane get`, `pane list`, and `agent list`, and it
  expires after the TTL; `agent focus` focuses exactly the reported pane; the real
  `amp plugins list` loads the plugin (isolated config, project plugin folder). Not tested
  live: a real Amp TUI with the plugin (no real thread was opened), the presence of
  `HERDR_PANE_ID` in the Amp plugin process, and the argument escaping of `amp.$` (tested with
  a fake plugin API only). The operator saw Herdr list a live Amp pane as agent `amp`.
- The native window background is dark. With the Light theme, the window can show dark for a
  moment before the page loads.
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
| 5 table, menu, dialog, no focus | `UMA_LIVE_GUI=1 bash tests/table-live.sh` | new (table UI) |
| 5 settings, no focus | `UMA_LIVE_GUI=1 bash tests/settings-live.sh` | new (Settings) |
| 5 graph, no focus | `UMA_LIVE_GUI=1 bash tests/graph-live.sh` | new (graph cards, zoom) |
| 5 focus, no focus | `UMA_LIVE_GUI=1 bash tests/focus-live.sh` | new (view focus) |
| 6 isolated herdr worktrees | `UMA_LIVE_HERDR=1 bash tests/terminal-live.sh` | earlier (phase 4) |

**Optional live tests** (each verified earlier; not in the primary gate):

| Command | What it touches |
|---|---|
| `UMA_LIVE_GUI=1 bash tests/views-live.sh` | test window, no focus |
| `bash tests/table-scroll-live.sh` | never-shown WKWebView, fixture data (table keyboard scrolling) |
| `bash tests/herdr-menu-live.sh` | never-shown WKWebView, fixture data (Find in Herdr menu races) |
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
