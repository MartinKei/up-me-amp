# up-me-amp

<p align="center">
  <img src="app/icon/up-me-amp-icon.png" width="128" alt="The up-me-amp app icon: the word uma on a dark blue rounded square">
</p>

up-me-amp is a macOS helper for [Amp](https://ampcode.com/). It keeps a local copy of the
Amp threads that the signed-in `amp` CLI can see, in a SQLite cache. A desktop app and a command-line tool (`uma`) read that cache,
so they show your threads at once, without a call to Amp.

<p align="center">
  <img src="docs/assets/up-me-amp-dark.png" alt="up-me-amp in dark mode: the Threads table with nested threads and their status, folder, and update time (sample data)">
</p>

## Features

- **One view of your threads.** The Threads tab shows the active threads that the signed-in
  `amp` CLI can see, as a tree: a child
  thread is below its parent. The Archive tab shows the archived threads. Each row shows
  the title, the status, the folder, and the time of the last update.
- **Graph.** The Graph tab shows each thread as a card and draws the links between parent
  and child threads. It shows Amp parents and the links of up-me-amp forks. You can zoom from
  50% to 200%.
- **Thread actions.** From a row or a card: Open in Amp, Fork, Spawn, Archive or Unarchive,
  and Open terminal (in the thread folder, with [herdr](https://herdr.dev/) worktrees when
  herdr runs).
- **Mine or All.** Show only the threads that you created, or all synced threads.
- **Keyboard.** All actions have keys. You can change the shortcuts in Settings. Ctrl+B opens
  the context menu of the selected row or card. Cmd+Option+U shows the window from any app.
- **Light, Dark, or System theme.**
- **Command line.** `uma ls` and `uma get` read the cache in a few milliseconds. `uma sync`
  updates it with the threads that the signed-in `amp` CLI can see.
- **Hooks.** `uma sync --hooks` starts your own programs when a thread changes state, for
  example when an agent stops and waits for you.

The cache is a copy. Amp stays the source of the thread data. up-me-amp gets the data from
the `amp` CLI, so the cache is current only after the next sync.

## Requirements

- macOS.
- The [`amp` CLI](https://ampcode.com/), installed and logged in. Do the check:
  `amp threads list --json --limit 1`.
  The app looks for `amp` in your `PATH`, then in `~/.local/bin`, `/opt/homebrew/bin`, and
  `/usr/local/bin`. If you start the app from Finder or at login, it does not get your shell
  `PATH`: then `amp` must be in one of these three folders.
- Rust (stable) and Xcode Command Line Tools, to build up-me-amp.
- Optional: [herdr](https://herdr.dev/), for Open terminal in herdr workspaces.

## Build and install

Install the CLI and the app outside `~/Documents`. The macOS privacy protection stops a
background agent that starts a program inside `~/Documents`: the agent starts, but it never
syncs. The paths below are stable and outside `~/Documents`.

1. Get the source and go to its folder.
2. Build and install the CLI:
   ```sh
   cargo build --locked --release -p uma
   mkdir -p ~/.local/bin
   install -m 755 target/release/uma ~/.local/bin/uma
   ```
3. Build and install the app. The script builds a release and creates the app bundle. The
   bundle path must be absolute and must not exist:
   ```sh
   mkdir -p ~/Applications
   bash app/bundle-macos.sh "$HOME/Applications/up-me-amp.app"
   ```
4. Do the first sync, then list your threads:
   ```sh
   ~/.local/bin/uma sync
   ~/.local/bin/uma ls
   ```
5. Open the app: `open ~/Applications/up-me-amp.app`.

The cache is `~/Library/Application Support/up-me-amp/up-me-amp.db`. The environment variable
`UMA_DB` sets another path. If you set it, set it for the CLI, the sync agent, and the app.

## Keep the cache current: the sync agent

The app does not sync by itself in the background. It syncs only when you click Sync or after
an action. The sync agent keeps the cache current all the time:

- It is a per-user LaunchAgent. It runs as you, in your login session, and it does not need
  `sudo`.
- It starts at once when you load it, and again at each login, also after a restart of the
  Mac. If it stops, launchd starts it again.
- It does not need the desktop app. The CLI and the app read the same cache.

The agent runs `uma sync --watch --interval 60`: one sync, then a pause of 60 seconds, then the
next sync. One sync takes some seconds (about 14 seconds for 17 active threads).

### Optional: delta sync

Delta sync makes most syncs cheaper. Use it only with `--watch`:

```sh
uma sync --watch --delta --interval 60 --reconcile-interval 300
```

- Each sync still reads both thread lists. So it finds new threads, changed titles and update
  times, and archive changes as before.
- Between two full syncs, a sync exports only new threads, threads with changed list data,
  archive changes, and the threads that `amp top --stream-jsonl` names as changed. The stream
  is only a hint: the stored data comes from the lists and the exports, as in the plain mode.
- A full sync exports all active threads: the first sync, the first sync after each
  `--reconcile-interval` seconds (default 300), and each sync while the stream does not work.
  Without a working stream, delta sync works like the plain mode.
- Limits: a short state change (working, waiting for approval, waiting for input) or a short
  archive and unarchive between two observations can be missed. A state change without a
  stream hint shows only after the next full sync. Hooks run only for the changes that a sync
  sees, so hooks are not an event log.
- The desktop app and the agent from `uma launchd plist` do not use `--delta`: they keep the
  plain mode. To use delta sync, run the command yourself.

### Install the agent

Before you start: install `uma` (see [Build and install](#build-and-install)), and log in to
Amp with the `amp` CLI (`amp login`). Copy this snippet into Terminal. It stops at the
first step that fails.

```sh
(
  set -eu
  uma="$HOME/.local/bin/uma"
  plist="$HOME/Library/LaunchAgents/dev.up-me-amp.sync.plist"
  [ -x "$uma" ] || { echo "Install uma first: see Build and install." >&2; exit 1; }
  amp_bin=$(command -v amp) || { echo "The amp CLI is not in your PATH." >&2; exit 1; }
  case "$amp_bin" in "$HOME/Documents"/*) echo "Install amp outside ~/Documents." >&2; exit 1 ;; esac
  "$amp_bin" threads list --json --limit 1 >/dev/null
  if [ -e "$plist" ] || [ -L "$plist" ]; then
    echo "The agent file exists: see Restart, change, or remove the agent." >&2
    exit 1
  fi
  mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
  "$uma" launchd plist --amp-bin "$amp_bin" --log "$HOME/Library/Logs/up-me-amp-sync.log" --interval 60 > "$plist"
  plutil -lint "$plist"
  launchctl bootstrap "gui/$(id -u)" "$plist"
  echo "The sync agent runs now and at each login."
)
```

The agent file uses the full paths of `uma` and `amp`. A LaunchAgent does not use your
shell `PATH`. If `bootstrap` fails, check the error and the agent file before you try again.

`uma launchd plist` needs `--amp-bin` and `--log`. `--interval` (seconds, default 60) and
`--label` (default `dev.up-me-amp.sync`) are optional. If you move or reinstall `amp`, write
the agent file again (see below).

### Make sure that the agent works

1. Show the status of the agent:
   ```sh
   launchctl print gui/$(id -u)/dev.up-me-amp.sync
   ```
   | Output | Meaning and action |
   |---|---|
   | `Could not find service "dev.up-me-amp.sync" in domain for user gui: …` | The agent is not loaded. Install it (see above). |
   | `state = running` and `pid = <number>` | The agent runs. Go to step 2. |
   | The `runs` count increases and the last exit code is not zero | The agent exits and launchd restarts it. Read the log. |
2. Wait one interval and some seconds, then read the log:
   ```sh
   tail -n 20 ~/Library/Logs/up-me-amp-sync.log
   ```
   | Log line | Meaning and action |
   |---|---|
   | `synced 17 threads, exported 3, 0 events` | The sync succeeded. The process ID only tells you that the agent runs. |
   | `sync failed, retry in 60s: …` | The sync failed. The agent tries again after the interval. |
   | No new lines | Check the agent status again. A sync can take longer than the interval. |
3. Do a check of the cache:
   ```sh
   ~/.local/bin/uma ls
   ```
   The update times in this list are the times of the last activity in Amp. They do not
   change when nothing happened in Amp, so use the `synced` lines in the log to see that the
   agent works.

### Restart, change, or remove the agent

- Restart the agent, for example after you installed a new `uma` at the same path:
  ```sh
  launchctl kickstart -k gui/$(id -u)/dev.up-me-amp.sync
  ```
- Change a setting (the `amp` path, the interval, the log): stop the agent, write the file
  again, and load it again:
  ```sh
  launchctl bootout gui/$(id -u)/dev.up-me-amp.sync
  ~/.local/bin/uma launchd plist --amp-bin "$(command -v amp)" --log "$HOME/Library/Logs/up-me-amp-sync.log" --interval 60 > ~/Library/LaunchAgents/dev.up-me-amp.sync.plist
  launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/dev.up-me-amp.sync.plist
  ```
- Remove the agent:
  ```sh
  launchctl bootout gui/$(id -u)/dev.up-me-amp.sync
  rm ~/Library/LaunchAgents/dev.up-me-amp.sync.plist
  ```

## Optional: start the app at login

This is a different LaunchAgent. It only starts the app (hidden, in the menu bar) when you
log in. It does not sync. You can use it with the sync agent, or without it. Do these steps
in the source folder, after you installed the app (see "Build and install"):

```sh
mkdir -p ~/Library/LaunchAgents
bash app/login-plist.sh "$HOME/Applications/up-me-amp.app" > ~/Library/LaunchAgents/dev.up-me-amp.desktop.plist
plutil -lint ~/Library/LaunchAgents/dev.up-me-amp.desktop.plist
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/dev.up-me-amp.desktop.plist
```

To remove it:

```sh
launchctl bootout gui/$(id -u)/dev.up-me-amp.desktop
rm ~/Library/LaunchAgents/dev.up-me-amp.desktop.plist
```

To install a new version of the app: quit the app (menu bar item, then Quit up-me-amp), move
`~/Applications/up-me-amp.app` to the Trash, and do step 3 of "Build and install" again.

## Optional: Find in Herdr

If you run Amp in [Herdr](https://herdr.dev/) panes, the thread menu (right-click a row or a
graph card) can show **Find in Herdr**. It focuses the Herdr pane in which the Amp TUI shows
this thread. It never creates a pane or a terminal, never sends keys or prompts, and never
reads terminal text. **Open terminal** does not change.

The item needs a small Amp plugin that you install yourself (opt-in). The plugin tells Herdr
which thread the Amp TUI in its pane shows: it reports the active thread as a Herdr pane token
that expires after 60 seconds unless the plugin refreshes it (each 20 seconds).

1. Install the plugin for your user (in the source folder):
   ```sh
   mkdir -p ~/.config/amp/plugins
   cp integrations/amp/up-me-amp-herdr.js ~/.config/amp/plugins/
   ```
2. Start Amp again in your Herdr panes. Do a check that Amp loads the plugin:
   ```sh
   amp plugins list
   ```
   The list must show `up-me-amp-herdr.js` as `active`.
3. In up-me-amp, open the menu of a thread that an Amp pane shows. **Find in Herdr** appears
   only when the Herdr server runs and is compatible, and a live Amp pane with a terminal
   reports exactly this thread. A click checks this again, then focuses that pane. If more
   than one pane shows the thread, the focused pane comes first, then the lowest pane ID.

To remove it: delete `~/.config/amp/plugins/up-me-amp-herdr.js` and start Amp again.

Limits: only the default Herdr session; only a local Amp TUI inside a Herdr pane; the plugin
reports only the thread that the Amp TUI shows (its active thread). After Amp stops, the
pane token expires within 60 seconds; Herdr also stops to list the pane as an Amp agent.

## Optional: a keyboard shortcut that also starts the app

Cmd+Option+U shows the window only while up-me-amp runs: the app registers this key itself.
To start or show the app with a key also after you quit it, use the Shortcuts app of macOS:

1. In the Shortcuts app, create a new shortcut.
2. Add the action **Open App**, and select up-me-amp (`~/Applications/up-me-amp.app`).
3. Give the shortcut a keyboard shortcut. Apple describes the steps in
   [Run a shortcut while working on your Mac](https://support.apple.com/guide/shortcuts-mac/apd163eb9f95/mac):
   double-click the shortcut, click the details button, click **Add Keyboard Shortcut**, then
   press the keys.
4. Choose an unused key combination, such as **Control+Option+U**. The app uses Command+Option+U.
5. Quit up-me-amp from its menu bar menu. Press your new shortcut to test that it opens the app.

If you want Cmd+Option+U to work after each login without Shortcuts, start the app hidden at
login instead: see [Optional: start the app at login](#optional-start-the-app-at-login).

## Command line

The examples use `uma`. If `~/.local/bin` is not in your `PATH`, use `~/.local/bin/uma`.

| Command | What it does |
|---|---|
| `uma sync` | Gets the threads that the signed-in `amp` CLI can see one time and writes them into the cache. |
| `uma sync --watch --interval 60` | Syncs again and again, with 60 seconds between two syncs. |
| `uma sync --hooks hooks.toml` | Syncs and starts your hooks (see below). |
| `uma sync --watch --delta --interval 60 --reconcile-interval 300` | Delta sync: exports only changed threads between full syncs (see "Optional: delta sync"). `--reconcile-interval` has the default 300. |
| `uma ls` | Lists the active threads. `--archived`, `--all`, `--state <state>`, and `--json` change the list. |
| `uma get <thread ID>` | Shows one thread as JSON. |
| `uma launchd plist …` | Writes the sync agent file (see above). It does not load the agent. |

## Hooks

A hook starts a program of yours when a field of a thread changes in a sync. Write a TOML
file. `run` must be an absolute path:

```toml
[[hook]]
on = "agent_state:running_tools->idle"
run = "/absolute/path/to/program"
args = ["--example"]  # optional
timeout_ms = 10000    # optional; the default is 10000
```

`on` has the form `field:old->new`. The fields are `agent_state`, `archived`, and
`waiting_on_input`. The program gets the thread as JSON on stdin and these environment
variables: `AMP_THREAD_ID`, `AMP_FIELD`, `AMP_OLD`, `AMP_NEW`, and `AMP_CWD`.

Use only hook files that you trust: up-me-amp starts the programs in them. The sync agent from
`uma launchd plist` does not use hooks. For hooks, run `uma sync --watch --hooks hooks.toml`
yourself (`~/.local/bin/uma` if `~/.local/bin` is not in your `PATH`).

## Not available

- Fork and Spawn do not let you select an executor (an orb, a runner, or the local machine),
  and the cards and rows do not show the executor of a thread. The preferred executor in
  Settings is only a stored preference.
- up-me-amp does not use the Amp REST API or its live event stream. They need access that
  is not generally available. The data comes from the `amp` CLI only, so changes appear
  after the next sync, not at once.

## Release

`bash release/dist-macos.sh` builds the local release for Apple Silicon into `dist/` (ignored
by Git): the app and `uma` with an ad-hoc signature (not notarized), the corresponding source
archive (with every crate vendored; the binaries are built from exactly this source), and
`SHA256SUMS`. `bash tests/dist-check.sh` checks the result: checksums, licenses and notices,
arm64 files with valid signatures, no machine paths. With `DIST_BUILD_SOURCE=1` it also builds
the source archive offline. Nothing is installed.

## License

The up-me-amp source is licensed under the GNU General Public License, version 2 or (at your
option) any later version: see `LICENSE` (GPL-2.0-or-later).

The macOS binaries also contain Apache-2.0 code (the crates `tao` and `dpi`), which is not
compatible with GPL version 2. So the binaries are distributed under the terms of the GNU GPL
version 3: see `COPYING`. Each binary archive includes `THIRD-PARTY-NOTICES.txt` with the
licenses of all included crates, and the matching source archive is published with it.

## More information

- [User guide, limitations, and test commands](docs/README.md)
- [Architecture and design decisions](docs/architecture.md)
