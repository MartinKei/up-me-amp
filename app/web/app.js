// Thread views: the Threads/Archive table, the graph, and the thread actions.
// All thread data goes into the DOM through textContent only.
import {
  archiveToast, canSpawn, dotClass, fallbackSelection, folderName, forkMessage, initialFocusAllowed, initialOwner, keyAction, menuItems,
  ownedThreads, prunePendingArchive, relativeTime, spawnMessage, terminalMessage, threadRows, withPendingArchive,
} from "./model.mjs";
import { createGraphController } from "./graph-controller.mjs";
import { appendMenuItem, closeMenu, menuIsOpen, openMenu } from "./menu.mjs";
import {
  ACTIONS, formatShortcut, loadSettings, resetShortcut, resetShortcuts, resolveTheme, setShortcut,
  shortcutAction, shortcutFromEvent, tabShortcuts,
} from "./settings.mjs";

const tauri = window.__TAURI__;
const invoke = tauri.core.invoke;
const $ = (id) => document.getElementById(id);

function storedOwner() {
  try {
    return localStorage.getItem("uma-owner");
  } catch {
    return null;
  }
}

const state = {
  view: "tree", snapshot: null, selected: null, query: "", busy: false, syncing: false,
  owner: initialOwner(storedOwner()), previousView: "tree", recording: null, initialFocusDone: false,
  // Archive or Unarchive results (id -> archived) until a sync writes them to the cache.
  pendingArchive: new Map(),
};

// ---- Settings (persisted per viewer) ----

let settings = loadSettings((() => {
  try {
    return localStorage.getItem("uma-settings");
  } catch {
    return null;
  }
})());

function saveSettings(next) {
  settings = next;
  applyTabShortcuts();
  try {
    localStorage.setItem("uma-settings", JSON.stringify(settings));
  } catch {
    // per-viewer convenience only
  }
}

/** Each view tab shows its current shortcut as a tooltip and in aria-keyshortcuts. */
function applyTabShortcuts() {
  const all = tabShortcuts(settings);
  for (const tab of document.querySelectorAll("[data-view]")) {
    const info = all[tab.dataset.view];
    tab.title = info.title;
    tab.setAttribute("aria-keyshortcuts", info.keys);
  }
}

const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");

/** Applies the theme; the graph remounts so that it reads the new color tokens. */
function applyTheme() {
  const theme = resolveTheme(settings.theme, darkQuery.matches);
  if (document.documentElement.dataset.theme === theme) return;
  document.documentElement.dataset.theme = theme;
  graph.unmount();
  graph.render();
}

/** The snapshot after the global Mine/All filter: table and graph use it. */
function visibleSnapshot() {
  const snap = state.snapshot;
  if (!snap) return snap;
  const threads = withPendingArchive(snap.threads, state.pendingArchive);
  return { ...snap, threads: ownedThreads(threads, state.owner, snap.me ?? null) };
}

// Graph tab: its renderer module is imported only on the first open of the tab.
const graph = createGraphController({
  load: () => import("./graph.mjs"),
  host: () => $("graph"),
  view: () => state.view,
  snapshot: () => visibleSnapshot(),
  onSelect: (id) => select(id),
  onOpen: (id) => run("open", id),
  onError: (e) => setStatus(`Graph: ${e?.message ?? e}`, true),
});

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

let toastTimer = null;

/** Shows `text` in a toast at the bottom of the window for some seconds. */
function showToast(text) {
  const toast = $("toast");
  toast.textContent = text;
  toast.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    toast.hidden = true;
  }, 4000);
}

function setStatus(text, isError = false) {
  const s = $("status");
  s.textContent = text;
  s.classList.toggle("error", isError);
}

function threadById(id) {
  return visibleSnapshot()?.threads.find((t) => t.id === id) ?? null;
}

// ---- Table ----

function iconButton(icon, label, onClick) {
  const b = el("button", "icon", icon);
  b.type = "button";
  b.setAttribute("aria-label", label);
  b.title = label;
  b.addEventListener("click", (e) => {
    e.stopPropagation();
    onClick(b);
  });
  return b;
}

function row(thread, depth, current) {
  const title = thread.title || thread.id;
  const r = el("div", "row");
  r.setAttribute("role", "row");
  r.setAttribute("aria-level", String(depth + 1));
  r.setAttribute("aria-selected", String(current));
  r.setAttribute("aria-label", title);
  r.dataset.threadId = thread.id;
  r.tabIndex = current ? 0 : -1;
  if (thread.archived) r.classList.add("archived");

  const name = el("span", "cell title");
  name.setAttribute("role", "gridcell");
  name.style.setProperty("--depth", depth);
  name.append(el("span", dotClass(thread)), el("span", "title-text", title));
  if (thread.waiting_on_input) name.append(el("span", "badge", "needs input"));
  const status = el("span", "cell status", thread.agent_state ?? "unknown");
  status.setAttribute("role", "gridcell");
  const folder = el("span", "cell folder", folderName(thread.cwd));
  folder.setAttribute("role", "gridcell");
  if (thread.cwd) folder.title = thread.cwd;
  const updated = el("span", "cell updated", relativeTime(thread.updated_at));
  updated.setAttribute("role", "gridcell");
  updated.title = thread.updated_at;
  const actions = el("span", "cell actions");
  actions.setAttribute("role", "gridcell");
  const archiveLabel = thread.archived ? "Unarchive" : "Archive";
  const buttons = [
    iconButton("↗", `Open ${title} in Amp`, () => run("open", thread.id)),
    iconButton(thread.archived ? "⤴" : "⤓", `${archiveLabel} ${title}`, () => run("archive", thread.id)),
    iconButton("⋯", `More actions for ${title}`, (b) => {
      const box = b.getBoundingClientRect();
      showMenu(thread.id, box.left, box.bottom + 2, b);
    }),
  ];
  for (const b of buttons) {
    b.tabIndex = current ? 0 : -1;
    b.disabled = state.busy && b !== buttons[2];
    actions.append(b);
  }
  r.append(name, status, folder, updated, actions);
  r.addEventListener("click", () => select(thread.id, { focus: true }));
  r.addEventListener("dblclick", (e) => {
    if (!e.target.closest("button")) run("open", thread.id);
  });
  return r;
}

let currentRows = [];

function renderList() {
  const rows = $("rows");
  // Keep the focus across a re-render: the same row, or the same button in it.
  const active = document.activeElement;
  const focusRow = active?.closest?.("#rows [data-thread-id]")?.dataset.threadId;
  const focusButton = focusRow && active.matches("button") ? active.getAttribute("aria-label") : null;
  const previousIds = currentRows.map((r) => r.thread.id);
  rows.replaceChildren();
  currentRows = [];
  const snap = visibleSnapshot();
  if (!snap || state.view === "graph" || state.view === "settings") return;
  if (snap.error) {
    rows.append(el("p", "empty", "No thread data yet. Press Sync, or run `uma sync`."));
    rows.append(el("p", "empty detail", snap.error));
    return;
  }
  currentRows = threadRows(snap.threads, snap.links, state.view, state.query);
  // A refresh keeps the selection; a selection that is gone falls back to a nearby row.
  state.selected = fallbackSelection(state.selected, previousIds, currentRows.map((r) => r.thread.id));
  const current = state.selected;
  for (const { thread, depth } of currentRows) rows.append(row(thread, depth, thread.id === current));
  if (!currentRows.length) {
    const what = state.view === "archive" ? "No archived threads." : "No active threads.";
    rows.append(el("p", "empty", state.query ? "No match." : what));
  }
  if (focusRow) {
    // The focused row is gone: the focus goes to the fallback row, never to the page.
    const r = rows.querySelector(`[data-thread-id="${CSS.escape(focusRow)}"]`)
      ?? (state.selected ? rows.querySelector(`[data-thread-id="${CSS.escape(state.selected)}"]`) : null);
    const target = (focusButton && r?.querySelector(`button[aria-label="${CSS.escape(focusButton)}"]`)) || r;
    (target ?? document.querySelector(`[data-view="${state.view}"]`))?.focus();
  }
}

function renderSettings() {
  for (const r of document.querySelectorAll('input[name="theme"]')) r.checked = r.value === settings.theme;
  for (const r of document.querySelectorAll('input[name="executor"]')) r.checked = r.value === settings.executor;
  const list = $("shortcut-list");
  const active = document.activeElement?.dataset?.shortcut;
  list.replaceChildren();
  for (const { id, label } of ACTIONS) {
    const line = el("div", "shortcut-row");
    const recording = state.recording === id;
    const keys = recording ? "Press keys…" : formatShortcut(settings.shortcuts[id]);
    const rec = el("button", "shortcut", keys);
    rec.type = "button";
    rec.dataset.shortcut = id;
    rec.setAttribute("aria-pressed", String(recording));
    rec.setAttribute("aria-label", recording ? `Shortcut for ${label}: press the new keys` : `Shortcut for ${label}: ${keys}`);
    rec.addEventListener("click", () => {
      state.recording = recording ? null : id;
      renderSettings();
    });
    const reset = el("button", "", "Reset");
    reset.type = "button";
    reset.setAttribute("aria-label", `Reset the shortcut for ${label}`);
    reset.addEventListener("click", () => {
      saveSettings(resetShortcut(settings, id));
      settingsStatus(`${label}: ${formatShortcut(settings.shortcuts[id])}`);
      renderSettings();
    });
    line.append(el("span", "", label), rec, reset);
    list.append(line);
  }
  if (active) list.querySelector(`[data-shortcut="${active}"]`)?.focus();
  $("search").placeholder = `Search  ${formatShortcut(settings.shortcuts.search)}`;
}

function settingsStatus(text, isError = false) {
  const s = $("settings-status");
  s.textContent = text;
  s.classList.toggle("error", isError);
}

function render() {
  for (const tab of document.querySelectorAll("[data-view]")) {
    tab.setAttribute("aria-selected", String(tab.dataset.view === state.view));
  }
  const showSettings = state.view === "settings";
  $("settings").hidden = !showSettings;
  if (showSettings) renderSettings();
  const showGraph = state.view === "graph" && !state.snapshot?.error;
  $("list").hidden = showGraph || showSettings;
  $("graph").hidden = !showGraph;
  graph.render();
  for (const b of document.querySelectorAll("[data-owner]")) {
    b.setAttribute("aria-pressed", String(b.dataset.owner === state.owner));
  }
  renderList();
  const syncing = state.syncing || Boolean(state.snapshot?.syncing);
  // aria-disabled, not disabled: a focused Sync button keeps the focus during the sync.
  $("sync").setAttribute("aria-disabled", String(syncing));
  $("sync-indicator").hidden = !syncing;
}

/**
 * Scrolls the table by the smallest amount that shows `row` entirely below the sticky
 * header; a row that is already visible does not scroll. (focus() alone does not scroll
 * the #list scrollport.)
 */
function revealRow(row) {
  const list = $("list");
  const box = list.getBoundingClientRect();
  const top = Math.max(box.top, list.querySelector(".row.head").getBoundingClientRect().bottom);
  const bottom = box.top + list.clientHeight;
  const r = row.getBoundingClientRect();
  if (r.top < top) list.scrollTop -= top - r.top;
  else if (r.bottom > bottom) list.scrollTop += r.bottom - bottom;
}

function select(id, { focus = false } = {}) {
  state.selected = id;
  render();
  const r = focus ? $("rows").querySelector(`[data-thread-id="${CSS.escape(id)}"]`) : null;
  if (r) {
    r.focus({ preventScroll: true });
    revealRow(r);
  }
}

/** Page Up / Page Down: the row at `index` in displayed order; an empty view does nothing. */
function moveTo(index) {
  if (!currentRows.length) return;
  select(currentRows[index].thread.id, { focus: true });
}

function moveSelection(step) {
  if (!currentRows.length) return;
  const i = currentRows.findIndex((r) => r.thread.id === state.selected);
  const next = currentRows[Math.max(0, Math.min(currentRows.length - 1, (i < 0 ? 0 : i + step)))];
  select(next.thread.id, { focus: true });
}

async function refresh() {
  try {
    state.snapshot = await invoke("snapshot");
    if (!state.snapshot.error) state.pendingArchive = prunePendingArchive(state.snapshot.threads, state.pendingArchive);
    if (state.owner === "mine" && !state.snapshot.error && !state.snapshot.me) {
      setStatus("Mine needs the current Amp user, which is unknown; showing nothing", true);
    }
    render();
    initialFocus();
  } catch (e) {
    setStatus(String(e), true);
  }
}

/** The first visible row or card gets the selection and the focus; an empty view: its tab. */
function focusFirstVisible() {
  const view = state.view;
  if (view === "graph") {
    // The graph mounts asynchronously (lazy module): focus its first card after the mount.
    return Promise.resolve(graph.render()).then(() => {
      if (state.view !== "graph") return;
      const card = $("graph").querySelector("[role='treeitem']");
      (card ?? document.querySelector('[data-view="graph"]')).focus();
    });
  }
  if (currentRows.length) return select(currentRows[0].thread.id, { focus: true });
  document.querySelector(`[data-view="${view}"]`)?.focus();
  return undefined;
}

/** Threads, Graph, Archive: by mouse, by the tab keys, or by a shortcut. */
function activateView(view) {
  closeMenu({ restoreFocus: false });
  state.recording = null;
  state.initialFocusDone = true;
  state.view = view;
  state.selected = null;
  render();
  return focusFirstVisible();
}

/** Cold open: once the first snapshot has rows, focus the first row, unless someone took the focus. */
function initialFocus() {
  if (state.initialFocusDone) return;
  const a = document.activeElement;
  const active = !a || a === document.body ? "body" : focusKind(a);
  if (!initialFocusAllowed({ active, dialogOpen: $("task-dialog").open || menuIsOpen(), view: state.view })) {
    state.initialFocusDone = true;
    return;
  }
  if (!currentRows.length) return; // no rows yet: wait for a later snapshot
  state.initialFocusDone = true;
  focusFirstVisible();
}

// ---- Actions ----

async function busyCall(label, work) {
  state.busy = true;
  render();
  setStatus(`${label}…`);
  try {
    await work();
  } catch (e) {
    setStatus(`${label}: ${e}`, true);
  } finally {
    state.busy = false;
    await refresh();
  }
}

function showMenu(id, x, y, returnFocus) {
  const thread = threadById(id);
  if (!thread) return;
  state.selected = id;
  render();
  const handle = openMenu({
    x, y,
    label: `Actions for ${thread.title || thread.id}`,
    items: menuItems(thread, { busy: state.busy }),
    onChoose: (action) => run(action, id),
    returnFocus: returnFocus?.isConnected ? returnFocus : document.querySelector(`#rows [data-thread-id="${CSS.escape(id)}"], #graph [data-thread-id="${CSS.escape(id)}"]`),
  });
  // Find in Herdr appears only after the app verified a live pane for exactly this thread;
  // appendMenuItem ignores the answer if this menu is no longer open.
  invoke("herdr_match", { id })
    .then((found) => {
      if (found !== true) return;
      const item = menuItems(thread, { busy: state.busy, herdr: true }).at(-1);
      appendMenuItem(handle, item);
    })
    .catch(() => {});
}

/** The row or graph card of the selected thread in the current view, or null. */
function selectedElement() {
  if (!state.selected) return null;
  const view = state.view === "graph" ? "#graph" : "#rows";
  return document.querySelector(`${view} [data-thread-id="${CSS.escape(state.selected)}"]`);
}

/**
 * Opens the context menu of the selected thread below its row or graph card, as the
 * right-click does. The menu focuses its first item.
 */
function showSelectedMenu() {
  const anchor = selectedElement();
  if (!anchor) return;
  const r = anchor.getBoundingClientRect();
  showMenu(state.selected, r.left + 24, r.bottom, anchor);
}

/** Runs one thread action; the menu and the icon buttons share this path. */
function run(action, id) {
  const thread = threadById(id);
  if (!thread) return;
  if (action === "herdr") {
    if (state.busy) return setStatus("Find in Herdr: Another action is running", true);
    // The app checks the pane again before it focuses it.
    busyCall("Find in Herdr", async () => {
      const result = await invoke("find_in_herdr", { id });
      setStatus(`Find in Herdr: focused pane ${result.pane_id}`);
    });
    return;
  }
  const item = menuItems(thread, { busy: state.busy }).find((i) => i.id === action);
  if (!item?.enabled) {
    if (item) setStatus(`${item.label.replace("…", "")}: ${item.reason}`, true);
    return;
  }
  if (action === "open") {
    busyCall("Open in Amp", async () => {
      await invoke("open_in_amp", { id });
      setStatus("Open in Amp: done");
    });
  } else if (action === "archive") {
    const archived = !thread.archived;
    busyCall(archived ? "Archive" : "Unarchive", async () => {
      await invoke("set_archived", { id, archived });
      state.pendingArchive.set(id, archived);
      setStatus(`${archived ? "Archive" : "Unarchive"}: done`);
      showToast(archiveToast(thread, archived));
    }).then(() => {
      // The row or card left the view: the focus goes to the selection, never to the page.
      if (document.activeElement !== document.body) return;
      const target = selectedElement();
      if (target) target.focus();
      else focusFirstVisible();
    });
  } else if (action === "terminal") {
    busyCall("Open terminal", async () => setStatus(terminalMessage(await invoke("open_terminal", { id }))));
  } else if (action === "fork" || action === "spawn") {
    askTask(action, thread);
  }
}

/** The safe prompt for Fork and Spawn: the task goes to the command as one argument. */
function askTask(kind, thread) {
  const dialog = $("task-dialog");
  const title = thread.title || thread.id;
  $("task-dialog-title").textContent = kind === "fork" ? `Fork “${title}”` : `Spawn from “${title}”`;
  $("task-dialog-text").textContent =
    kind === "fork"
      ? "Creates a new thread. Its first turn gets the link to this thread and your task."
      : "Asks this idle thread to create a child thread for your task. Amp checks again that it is idle.";
  const input = $("task-input");
  const confirm = $("task-confirm");
  input.value = "";
  confirm.textContent = kind === "fork" ? "Fork" : "Spawn";
  confirm.disabled = true;
  const returnFocus = document.activeElement;
  dialog.onclose = () => {
    const task = input.value.trim();
    if (dialog.returnValue === "confirm" && task) {
      const fresh = threadById(thread.id);
      if (kind === "spawn" && !canSpawn(fresh)) {
        setStatus("Spawn: the thread is no longer idle", true);
      } else {
        const [label, command, describe] = kind === "fork" ? ["Fork", "fork", forkMessage] : ["Spawn", "spawn_from", spawnMessage];
        busyCall(`${label} (this can take some minutes)`, async () => {
          const result = await invoke(command, { id: thread.id, task });
          const partial = result.first_turn_ok === false || result.link_recorded === false || result.children?.length === 0;
          setStatus(describe(result), partial);
        });
      }
    }
    dialog.returnValue = "";
    if (returnFocus?.isConnected) returnFocus.focus();
  };
  dialog.showModal();
  input.focus();
}

// ---- Wiring ----

function focusKind(target) {
  if (!target) return "other";
  if (target.matches?.("input, textarea, select, [contenteditable='true']")) return "editable";
  if (target.matches?.("#rows [role='row']")) return "row";
  if (target.matches?.("#graph [role='treeitem']")) return "node";
  if (target.matches?.("button, [role='menuitem']")) return "button";
  return "other";
}

function openSettings() {
  if (state.view !== "settings") state.previousView = state.view;
  state.view = "settings";
  closeMenu({ restoreFocus: false });
  render();
  document.querySelector(`input[name="theme"][value="${settings.theme}"]`)?.focus();
}

function closeSettings() {
  state.recording = null;
  state.view = state.previousView;
  render();
}

/** While recording, the next key combination becomes the shortcut (or is rejected). */
function recordShortcut(e) {
  e.preventDefault();
  e.stopPropagation();
  const action = state.recording;
  if (e.key === "Escape") {
    state.recording = null;
    renderSettings();
    return;
  }
  const combo = shortcutFromEvent(e);
  if (!combo) return; // a modifier alone: wait for the key
  const label = ACTIONS.find((a) => a.id === action)?.label ?? action;
  const result = setShortcut(settings, action, combo);
  if (result.ok) {
    saveSettings(result.settings);
    settingsStatus(`${label}: ${formatShortcut(combo)}`);
  } else {
    settingsStatus(`${label}: ${result.reason}`, true);
  }
  state.recording = null;
  renderSettings();
}

function wire() {
  // Cold open: someone who focuses, clicks, or types before the first rows arrive keeps the focus.
  for (const type of ["focusin", "pointerdown", "keydown"]) {
    document.addEventListener(type, () => { state.initialFocusDone = true; }, { capture: true, once: true });
  }
  $("open-settings").addEventListener("click", openSettings);
  $("close-settings").addEventListener("click", closeSettings);
  for (const r of document.querySelectorAll('input[name="theme"]')) {
    r.addEventListener("change", () => {
      saveSettings({ ...settings, theme: r.value });
      applyTheme();
    });
  }
  for (const r of document.querySelectorAll('input[name="executor"]')) {
    r.addEventListener("change", () => saveSettings({ ...settings, executor: r.value }));
  }
  $("reset-shortcuts").addEventListener("click", () => {
    saveSettings(resetShortcuts(settings));
    settingsStatus("All shortcuts are back to their defaults");
    renderSettings();
  });
  darkQuery.addEventListener("change", applyTheme);
  for (const tab of document.querySelectorAll("[data-view]")) {
    tab.addEventListener("click", () => activateView(tab.dataset.view));
  }
  for (const b of document.querySelectorAll("[data-owner]")) {
    b.addEventListener("click", () => {
      state.owner = b.dataset.owner;
      try {
        localStorage.setItem("uma-owner", state.owner);
      } catch {
        // per-viewer convenience only
      }
      render(); // a filter change keeps the selection while its row is visible
    });
  }
  $("search").addEventListener("input", (e) => {
    state.query = e.target.value;
    renderList();
  });
  $("sync").addEventListener("click", () => {
    if ($("sync").getAttribute("aria-disabled") === "true") return;
    invoke("sync_now");
  });
  $("task-input").addEventListener("input", (e) => {
    $("task-confirm").disabled = !e.target.value.trim();
  });
  $("task-cancel").addEventListener("click", () => $("task-dialog").close("cancel"));

  // No WebKit menu (with Reload) anywhere; the custom menu only on a row or a graph card.
  document.addEventListener("contextmenu", (e) => {
    e.preventDefault();
    const r = e.target.closest?.("#rows [data-thread-id], #graph [data-thread-id]");
    if (r) showMenu(r.dataset.threadId, e.clientX, e.clientY, r);
  });

  document.addEventListener("keydown", (e) => {
    if (state.recording) return recordShortcut(e);
    if ($("task-dialog").open || menuIsOpen()) return; // the dialog and the menu own their keys
    const focus = focusKind(document.activeElement);
    if (e.metaKey && !e.altKey && !e.ctrlKey && !e.shiftKey && e.code === "Comma") {
      e.preventDefault();
      return openSettings();
    }
    const configured = shortcutAction(e, settings, focus);
    // View keys (default F1, F2, F3): handled here in the window only, never registered globally.
    if (configured?.startsWith("view-")) {
      e.preventDefault();
      return activateView(configured.slice(5));
    }
    if (state.view === "settings") {
      if (e.key === "Escape" && focus !== "editable") {
        e.preventDefault();
        closeSettings();
      }
      return;
    }
    if (configured === "search") {
      e.preventDefault();
      $("search").focus();
      $("search").select();
      return;
    }
    if (configured === "menu") {
      e.preventDefault();
      return showSelectedMenu();
    }
    if (configured) {
      e.preventDefault();
      if (state.selected) run(configured, state.selected);
      return;
    }
    const action = keyAction(e, { focus });
    // The search key is configurable: the built-in Cmd+F of keyAction is not used here.
    if (!action || action === "focus-search") return;
    e.preventDefault();
    if (action === "next-row") moveSelection(1);
    else if (action === "previous-row") moveSelection(-1);
    else if (action === "first-row") moveTo(0);
    else if (action === "last-row") moveTo(currentRows.length - 1);
    else if (action === "open" && state.selected) run("open", state.selected);
    else if (action === "menu") showSelectedMenu();
    else if (action === "escape") {
      closeMenu();
    }
  });
  $("rows").addEventListener("focusin", (e) => {
    const r = e.target.closest("[data-thread-id]");
    if (r && r.dataset.threadId !== state.selected) {
      state.selected = r.dataset.threadId;
      for (const other of $("rows").querySelectorAll("[data-thread-id]")) {
        const on = other === r;
        other.setAttribute("aria-selected", String(on));
        other.tabIndex = on ? 0 : -1;
        for (const b of other.querySelectorAll("button")) b.tabIndex = on ? 0 : -1;
      }
    }
  });

  tauri.event.listen("sync-started", () => {
    state.syncing = true;
    render();
  });
  tauri.event.listen("sync-finished", (event) => {
    state.syncing = false;
    setStatus(event.payload.message, !event.payload.ok);
    refresh();
  });
  window.addEventListener("focus", refresh);
  setInterval(() => document.visibilityState === "visible" && !$("task-dialog").open && !menuIsOpen() && refresh(), 5000);
}

applyTheme();
applyTabShortcuts();
wire();
refresh();
