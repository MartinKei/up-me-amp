// Thread views (tree and archive) and phase 3 actions. Loads after the static shell.
// All thread data goes into the DOM through textContent only.
import { archivedThreads, buildTree, filterTree, matches, relativeTime } from "./model.mjs";
import { createGraphController } from "./graph-controller.mjs";

const tauri = window.__TAURI__;
const invoke = tauri.core.invoke;
const $ = (id) => document.getElementById(id);

const state = { view: "tree", snapshot: null, selected: null, query: "", busy: false };

// Graph tab: its renderer module (and the graph libraries it loads) is imported only
// on the first open of the tab.
const graph = createGraphController({
  load: () => import("./graph.mjs"),
  host: () => $("graph"),
  view: () => state.view,
  snapshot: () => state.snapshot,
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
  return state.snapshot?.threads.find((t) => t.id === state.selected) ?? null;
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
  const snap = state.snapshot;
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
}

function render() {
  for (const tab of document.querySelectorAll("[data-view]")) {
    tab.setAttribute("aria-selected", String(tab.dataset.view === state.view));
  }
  const showGraph = state.view === "graph" && !state.snapshot?.error;
  $("list").hidden = showGraph;
  $("graph").hidden = !showGraph;
  graph.render();
  renderList();
  renderDetail();
  $("sync").disabled = Boolean(state.snapshot?.syncing);
}

function select(id) {
  state.selected = state.selected === id ? null : id;
  render();
}

async function refresh() {
  try {
    state.snapshot = await invoke("snapshot");
    if (state.selected && !selectedThread()) state.selected = null;
    if (state.snapshot.syncing) setStatus("Syncing…");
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

function wire() {
  for (const tab of document.querySelectorAll("[data-view]")) {
    tab.addEventListener("click", () => {
      state.view = tab.dataset.view;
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
  $("action-archive").addEventListener("click", () => {
    const t = selectedThread();
    if (t) act(t.archived ? "Unarchive" : "Archive", "set_archived", { id: t.id, archived: !t.archived });
  });
  document.addEventListener("keydown", (e) => {
    if (e.key === "/" && document.activeElement !== $("search")) {
      e.preventDefault();
      $("search").focus();
    } else if (e.key === "Escape") {
      state.selected = null;
      render();
    } else if (e.key === "Enter" && state.selected && document.activeElement?.id !== "search") {
      openInAmp(state.selected);
    }
  });
  tauri.event.listen("sync-started", () => {
    setStatus("Syncing…");
    $("sync").disabled = true;
  });
  tauri.event.listen("sync-finished", (event) => {
    setStatus(event.payload.message, !event.payload.ok);
    refresh();
  });
  window.addEventListener("focus", refresh);
  setInterval(() => document.visibilityState === "visible" && refresh(), 5000);
}

wire();
refresh();
