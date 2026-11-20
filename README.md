# up-me-amp

up-me-amp is a macOS helper for [Amp](https://ampcode.com/). It keeps a local copy of the
Amp threads that the signed-in `amp` CLI can see, in a SQLite cache. A desktop app and a command-line tool (`uma`) read that cache,
so they show your threads at once, without a call to Amp.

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
- **Keyboard.** All actions have keys. You can change the shortcuts in Settings. Cmd+Option+U
  shows the window from any app.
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
an action. The sync agent keeps the cache current all the time. It is a per-user LaunchAgent:
it runs as you, in your login session, and it does not need `sudo`.

The agent runs `uma sync --watch --interval 60`: one sync, then a pause of 60 seconds, then the
next sync. One sync takes some seconds (about 14 seconds for 17 active threads).

### Install the agent

1. Find the full path of the `amp` CLI. A LaunchAgent does not use your shell `PATH`, so the
   agent needs the full path:
   ```sh
   command -v amp
   ```
   The path must not be inside `~/Documents`. If you later move or reinstall `amp`, do the
   steps again.
2. Create the folders for LaunchAgents and logs:
   ```sh
   mkdir -p ~/Library/LaunchAgents ~/Library/Logs
   ```
3. Write the agent file. Use the installed `uma`: the file starts the `uma` that wrote it.
   `--amp-bin` and `--log` are necessary; `--interval` (seconds, default 60) and `--label`
   (default `dev.up-me-amp.sync`) are optional:
   ```sh
   ~/.local/bin/uma launchd plist --amp-bin "$(command -v amp)" --log "$HOME/Library/Logs/up-me-amp-sync.log" --interval 60 > ~/Library/LaunchAgents/dev.up-me-amp.sync.plist
   ```
4. Do a check of the file:
   ```sh
   plutil -lint ~/Library/LaunchAgents/dev.up-me-amp.sync.plist
   ```
5. Load and start the agent:
   ```sh
   launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/dev.up-me-amp.sync.plist
   ```

The agent starts at once and again at each login. If it stops, launchd starts it again.

### Make sure that the agent works

- The agent is loaded and has a process ID:
  ```sh
  launchctl print gui/$(id -u)/dev.up-me-amp.sync | grep -E 'state|pid'
  ```
- The agent syncs: the log gets one line for each sync. Wait one interval and some
  seconds, then read the last lines:
  ```sh
  tail -n 20 ~/Library/Logs/up-me-amp-sync.log
  ```
  A successful sync writes a line such as `synced 17 threads, exported 3, 0 events`. New
  `synced` lines must appear after each interval. A failed sync writes
  `sync failed, retry in 60s: …`, and the agent then tries again.
- The cache has your threads:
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
  again (step 3), and load it again:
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

## Command line

The examples use `uma`. If `~/.local/bin` is not in your `PATH`, use `~/.local/bin/uma`.

| Command | What it does |
|---|---|
| `uma sync` | Gets the threads that the signed-in `amp` CLI can see one time and writes them into the cache. |
| `uma sync --watch --interval 60` | Syncs again and again, with 60 seconds between two syncs. |
| `uma sync --hooks hooks.toml` | Syncs and starts your hooks (see below). |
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

## More information

- [User guide, limitations, and test commands](docs/README.md)
- [Architecture and design decisions](docs/architecture.md)
