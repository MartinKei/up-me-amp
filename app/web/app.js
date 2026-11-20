// Thread views (tree and archive) and phase 3 actions. Loads after the static shell.
// All thread data goes into the DOM through textContent only.
import { archivedThreads, buildTree, canSpawn, filterTree, forkMessage, matches, ownedThreads, relativeTime, spawnMessage, terminalMessage } from "./model.mjs";
import { createGraphController } from "./graph-controller.mjs";

const tauri = window.__TAURI__;
const invoke = tauri.core.invoke;
const $ = (id) => document.getElementById(id);

function savedOwner() {
  try {
    return localStorage.getItem("uma-owner") === "mine" ? "mine" : "all";
  } catch {
    return "all";
  }
}

const state = { view: "tree", snapshot: null, selected: null, query: "", busy: false, syncing: false, owner: savedOwner() };

/** The snapshot after the global Mine/All filter: tree, archive, and graph all use it. */
function visibleSnapshot() {
  const snap = state.snapshot;
  if (!snap) return snap;
  return { ...snap, threads: ownedThreads(snap.threads, state.owner, snap.me ?? null) };
}

// Graph tab: its renderer module (and the graph libraries it loads) is imported only
// on the first open of the tab.
const graph = createGraphController({
  load: () => import("./graph.mjs"),
  host: () => $("graph"),
  view: () => state.view,
  snapshot: () => visibleSnapshot(),
  onSelect: (id) => select(id),
  onError: (e) => setStatus(`Graph: ${e?.message ?? e}`, true),
});

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function setStatus(text, isError = false) {
  const s = $("status");
  s.textContent = text;
  s.classList.toggle("error", isError);
}

function selectedThread() {
  return visibleSnapshot()?.threads.find((t) => t.id === state.selected) ?? null;
}

function row(thread, depth) {
  const button = el("button", "row");
  button.type = "button";
  button.dataset.id = thread.id;
  button.style.setProperty("--depth", depth);
  button.setAttribute("aria-pressed", String(thread.id === state.selected));
  const stateName = thread.agent_state ?? "unknown";
  button.append(el("span", `dot state-${stateName.replace(/[^a-z_]/g, "")}`));
  button.append(el("span", "title", thread.title || thread.id));
  if (thread.waiting_on_input) button.append(el("span", "badge", "needs input"));
  const folder = thread.cwd ? thread.cwd.split("/").filter(Boolean).pop() : "";
  button.append(el("span", "meta", [stateName, folder, relativeTime(thread.updated_at)].filter(Boolean).join(" · ")));
  button.addEventListener("click", () => select(thread.id));
  button.addEventListener("dblclick", () => openInAmp(thread.id));
  return button;
}

function renderList() {
  const list = $("list");
  list.replaceChildren();
  const snap = visibleSnapshot();
  if (!snap) return;
  if (snap.error) {
    list.append(el("p", "empty", "No thread data yet. Press Sync, or run `uma sync`."));
    list.append(el("p", "empty detail", snap.error));
    return;
  }
  if (state.view === "graph") return;
  if (state.view === "tree") {
    const roots = filterTree(buildTree(snap.threads, snap.links), state.query);
    const walk = (node, depth) => {
      list.append(row(node.thread, depth));
      node.children.forEach((c) => walk(c, depth + 1));
    };
    roots.forEach((n) => walk(n, 0));
    if (!roots.length) list.append(el("p", "empty", state.query ? "No match." : "No active threads."));
  } else {
    const items = archivedThreads(snap.threads).filter((t) => matches(t, state.query));
    items.forEach((t) => list.append(row(t, 0)));
    if (!items.length) list.append(el("p", "empty", state.query ? "No match." : "No archived threads."));
  }
}

function renderDetail() {
  const t = selectedThread();
  $("detail").hidden = !t;
  if (!t) return;
  $("detail-title").textContent = t.title || t.id;
  $("detail-meta").textContent = [t.agent_state ?? "unknown", t.cwd ?? "no local folder", t.status_text ?? ""]
    .filter(Boolean)
    .join(" · ");
  const archive = $("action-archive");
  archive.textContent = t.archived ? "Unarchive" : "Archive";
  for (const b of document.querySelectorAll("#detail button")) b.disabled = state.busy;
  const hasTask = Boolean($("task").value.trim());
  $("action-fork").disabled = state.busy || t.archived || !hasTask;
  $("action-spawn").disabled = state.busy || !canSpawn(t) || !hasTask;
  $("action-spawn").title = canSpawn(t) ? "" : "Spawn needs an idle thread";
}

function render() {
  for (const tab of document.querySelectorAll("[data-view]")) {
    tab.setAttribute("aria-selected", String(tab.dataset.view === state.view));
  }
  const showGraph = state.view === "graph" && !state.snapshot?.error;
  $("list").hidden = showGraph;
  $("graph").hidden = !showGraph;
  graph.render();
  for (const b of document.querySelectorAll("[data-owner]")) {
    b.setAttribute("aria-pressed", String(b.dataset.owner === state.owner));
  }
  renderList();
  renderDetail();
  const syncing = state.syncing || Boolean(state.snapshot?.syncing);
  $("sync").disabled = syncing;
  $("sync-indicator").hidden = !syncing;
}

function select(id) {
  state.selected = state.selected === id ? null : id;
  render();
}

async function refresh() {
  try {
    state.snapshot = await invoke("snapshot");
    if (state.selected && !selectedThread()) state.selected = null;
    if (state.owner === "mine" && !state.snapshot.error && !state.snapshot.me) {
      setStatus("Mine needs the current Amp user, which is unknown; showing nothing", true);
    }
    render();
  } catch (e) {
    setStatus(String(e), true);
  }
}

async function act(label, command, args) {
  state.busy = true;
  render();
  setStatus(`${label}…`);
  try {
    await invoke(command, args);
    setStatus(`${label}: done`);
  } catch (e) {
    setStatus(`${label}: ${e}`, true);
  } finally {
    state.busy = false;
    await refresh();
  }
}

const openInAmp = (id) => act("Open in Amp", "open_in_amp", { id });

/** Same pattern as Open in Amp; the status line explains the route in words. */
async function openTerminal(id) {
  state.busy = true;
  render();
  setStatus("Open terminal…");
  try {
    setStatus(terminalMessage(await invoke("open_terminal", { id })));
  } catch (e) {
    setStatus(`Open terminal: ${e}`, true);
  } finally {
    state.busy = false;
    await refresh();
  }
}

/** Fork and Spawn return a result object; the status line shows it in words. */
async function runTask(label, command, describe) {
  const t = selectedThread();
  const task = $("task").value.trim();
  if (!t || !task) return;
  state.busy = true;
  render();
  setStatus(`${label}: running (this can take some minutes)…`);
  try {
    const result = await invoke(command, { id: t.id, task });
    const text = describe(result);
    const partial = result.first_turn_ok === false || result.link_recorded === false || result.children?.length === 0;
    setStatus(text, partial);
    if (!partial) $("task").value = "";
  } catch (e) {
    setStatus(`${label}: ${e}`, true);
  } finally {
    state.busy = false;
    await refresh();
  }
}

function wire() {
  for (const tab of document.querySelectorAll("[data-view]")) {
    tab.addEventListener("click", () => {
      state.view = tab.dataset.view;
      state.selected = null;
      render();
    });
  }
  for (const b of document.querySelectorAll("[data-owner]")) {
    b.addEventListener("click", () => {
      state.owner = b.dataset.owner;
      try {
        localStorage.setItem("uma-owner", state.owner);
      } catch {
        // per-viewer convenience only
      }
      state.selected = null;
      render();
    });
  }
  $("search").addEventListener("input", (e) => {
    state.query = e.target.value;
    renderList();
  });
  $("sync").addEventListener("click", () => invoke("sync_now"));
  $("action-open").addEventListener("click", () => state.selected && openInAmp(state.selected));
  $("action-terminal").addEventListener("click", () => state.selected && openTerminal(state.selected));
  $("action-archive").addEventListener("click", () => {
    const t = selectedThread();
    if (t) act(t.archived ? "Unarchive" : "Archive", "set_archived", { id: t.id, archived: !t.archived });
  });
  $("task").addEventListener("input", renderDetail);
  $("action-fork").addEventListener("click", () => runTask("Fork", "fork", forkMessage));
  $("action-spawn").addEventListener("click", () => runTask("Spawn", "spawn_from", spawnMessage));
  document.addEventListener("keydown", (e) => {
    if (e.key === "/" && document.activeElement !== $("search")) {
      e.preventDefault();
      $("search").focus();
    } else if (e.key === "Escape") {
      state.selected = null;
      render();
    } else if (e.key === "Enter" && state.selected && !["search", "task"].includes(document.activeElement?.id)) {
      openInAmp(state.selected);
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
  setInterval(() => document.visibilityState === "visible" && refresh(), 5000);
}

wire();
refresh();
