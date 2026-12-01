// Pure view model for the thread views. No DOM, no Tauri: app.js and the Node tests
// import this module.

export const threadUrl = (id) => `https://ampcode.com/threads/${id}`;

const newestFirst = (a, b) => (b.updated_at ?? "").localeCompare(a.updated_at ?? "");

/**
 * Active threads as a tree. A thread nests under its Amp parent (`parent_id`), else
 * under a local link parent. A parent that is archived, unknown, or part of a cycle
 * makes the thread a root, so no thread is lost.
 */
export function buildTree(threads, links) {
  const active = threads.filter((t) => !t.archived);
  const byId = new Map(active.map((t) => [t.id, t]));
  const linkParent = new Map();
  for (const l of links) if (!linkParent.has(l.to_id)) linkParent.set(l.to_id, l.from_id);
  const parentOf = (t) => {
    const p = t.parent_id ?? linkParent.get(t.id) ?? null;
    return p && p !== t.id && byId.has(p) ? p : null;
  };
  const nodes = new Map(active.map((t) => [t.id, { thread: t, children: [] }]));
  const roots = [];
  for (const t of active) {
    let parent = parentOf(t);
    const seen = new Set([t.id]);
    for (let cur = parent; cur; cur = parentOf(byId.get(cur))) {
      if (seen.has(cur)) {
        parent = null;
        break;
      }
      seen.add(cur);
    }
    (parent ? nodes.get(parent).children : roots).push(nodes.get(t.id));
  }
  const sort = (list) => {
    list.sort((a, b) => newestFirst(a.thread, b.thread));
    list.forEach((n) => sort(n.children));
  };
  sort(roots);
  return roots;
}

export function archivedThreads(threads) {
  return threads.filter((t) => t.archived).sort(newestFirst);
}

/** Case-insensitive match on title, ID, and folder. */
export function matches(thread, query) {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return [thread.title, thread.id, thread.cwd ?? ""].some((v) => v.toLowerCase().includes(q));
}

/** Keeps a tree node when it or one of its descendants matches. */
export function filterTree(roots, query) {
  if (!query.trim()) return roots;
  const keep = (n) => {
    const children = n.children.map(keep).filter(Boolean);
    return matches(n.thread, query) || children.length ? { ...n, children } : null;
  };
  return roots.map(keep).filter(Boolean);
}

export function relativeTime(iso, now = Date.now()) {
  const s = Math.max(0, Math.round((now - Date.parse(iso)) / 1000));
  if (!Number.isFinite(s)) return "";
  if (s < 60) return "now";
  if (s < 3600) return `${Math.floor(s / 60)} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86400)} d`;
}

/** Spawn from thread is possible only for an active thread that is idle (cache state;
 * the command checks the state again from Amp). */
export function canSpawn(thread) {
  return Boolean(thread) && !thread.archived && thread.agent_state === "idle";
}

export function forkMessage(r) {
  const where = r.reused ? `Retried in ${r.child_id}` : `Forked to ${r.child_id}`;
  const problems = [];
  if (!r.link_recorded) problems.push(`the fork link was not recorded: ${r.link_error ?? "unknown error"}`);
  if (!r.first_turn_ok) problems.push(`the first turn failed: ${r.first_turn_error ?? "unknown error"}`);
  if (!problems.length) return `${where}; first turn done`;
  return `${where}, but ${problems.join("; ")}. Fork again with the same task to retry in ${r.child_id}.`;
}

export function spawnMessage(r) {
  const turn = r.first_turn_ok === false ? ` (the parent turn failed: ${r.first_turn_error ?? "unknown error"})` : "";
  if (!r.children.length) return `The parent ran, but Amp recorded no new child thread${turn}`;
  const noun = r.children.length === 1 ? "child" : "children";
  return `Amp recorded ${noun} ${r.children.join(", ")}${turn}`;
}

/**
 * Global Mine/All filter. "mine" keeps the threads whose Amp creator (creatorUserID from
 * `amp threads export`) is the current Amp user (`amp account list`). An unknown current
 * user keeps nothing: never a guess.
 */
export function ownedThreads(threads, owner, me) {
  if (owner !== "mine") return threads;
  return me ? threads.filter((t) => t.creator_user_id === me) : [];
}

/** Status text for the "Open terminal" result. */
export function terminalMessage(r) {
  switch (r.route) {
    case "terminal":
      return "Opened the folder in the terminal";
    case "focus":
      return `Focused the herdr workspace ${r.workspace_id}`;
    case "open_worktree":
      return `Opened the worktree ${r.path} in herdr`;
    case "create_worktree":
      return (
        `Created the worktree ${r.path} with committed files only (uncommitted changes are not copied). ` +
        "herdr can also open the parent repository workspace."
      );
    default:
      return "Opened";
  }
}

// ---- Threads/Archive table ----

/**
 * Table rows for the Threads view (active threads) or the Archive view (archived threads):
 * the same hierarchy for both (newest roots first, each child right after its parent), with
 * the depth for indentation. The filter keeps matching rows and their ancestors.
 */
export function threadRows(threads, links, view, query) {
  const archived = view === "archive";
  const scoped = threads
    .filter((t) => Boolean(t.archived) === archived)
    // buildTree keeps only non-archived threads, so it gets the scoped set as "active".
    .map((t) => ({ ...t, archived: false, _archived: t.archived }));
  const rows = [];
  const walk = (node, depth) => {
    const { _archived, ...thread } = node.thread;
    rows.push({ thread: { ...thread, archived: _archived }, depth });
    node.children.forEach((c) => walk(c, depth + 1));
  };
  filterTree(buildTree(scoped, links), query).forEach((n) => walk(n, 0));
  return rows;
}

/** The status dot: grey for an archived thread, else the agent state. */
export function dotClass(thread) {
  if (thread.archived) return "dot state-archived";
  const state = (thread.agent_state ?? "unknown").replace(/[^a-z_]/g, "");
  return `dot state-${state || "unknown"}`;
}

export function folderName(cwd) {
  const name = cwd ? cwd.split("/").filter(Boolean).pop() : "";
  return name || "—";
}

// ---- Archive results that the cache does not show yet ----

/**
 * The threads with the archive state that the app set (`pending`: id -> archived). The
 * cache gets the new state only from the next sync; until then the views use `pending`.
 */
export function withPendingArchive(threads, pending) {
  if (!pending.size) return threads;
  return threads.map((t) => (pending.has(t.id) ? { ...t, archived: pending.get(t.id) } : t));
}

/** `pending` without the threads whose cached state now agrees, or that are gone. */
export function prunePendingArchive(threads, pending) {
  const byId = new Map(threads.map((t) => [t.id, t]));
  return new Map([...pending].filter(([id, archived]) => byId.has(id) && byId.get(id).archived !== archived));
}

/** The toast text after a successful Archive or Unarchive. */
export function archiveToast(thread, archived) {
  const title = thread.title || thread.id;
  return archived
    ? `Archived “${title}”. It is now in the Archive view.`
    : `Unarchived “${title}”. It is back in the Threads view.`;
}

// ---- Row actions (context menu and More button) ----

/**
 * The actions of a thread, each enabled or disabled with a reason. Archived threads are
 * never unarchived implicitly: Fork and Spawn stay disabled until the user unarchives.
 */
export function menuItems(thread, { busy, herdr = false }) {
  const items = [
    { id: "open", label: "Open in Amp" },
    { id: "fork", label: "Fork…" },
    { id: "spawn", label: "Spawn…" },
    { id: "archive", label: thread.archived ? "Unarchive" : "Archive" },
    { id: "terminal", label: "Open terminal" },
  ];
  // Only with a verified live Herdr pane for exactly this thread (app checks it).
  if (herdr) items.push({ id: "herdr", label: "Find in Herdr" });
  const reason = (id) => {
    if (busy) return "Another action is running";
    if ((id === "fork" || id === "spawn") && thread.archived) return "Unarchive the thread first";
    if (id === "spawn" && thread.agent_state !== "idle") {
      return `Spawn needs an idle thread (now: ${thread.agent_state ?? "unknown"})`;
    }
    if (id === "terminal" && !thread.cwd) return "The thread has no local folder";
    return null;
  };
  return items.map((item) => {
    const why = reason(item.id);
    return { ...item, enabled: why === null, reason: why };
  });
}

// ---- Keys ----

/**
 * The app action for a key event, or null to leave the event alone. `focus` is what owns
 * the focus: "row", "editable" (input, textarea), "button", or "other". Editable fields
 * keep all their standard keys; only Cmd+F (find) is taken everywhere.
 */
export function keyAction(e, { focus }) {
  const command = e.metaKey && !e.ctrlKey && !e.altKey;
  if (command && !e.shiftKey && e.key.toLowerCase() === "f") return "focus-search";
  if (focus === "editable") return null;
  if (e.key === "Escape") return "escape";
  if ((focus !== "row" && focus !== "node") || command || e.ctrlKey || e.altKey) return null;
  // A graph card (node) handles its arrow keys itself (graph.mjs).
  if (e.key === "ArrowDown" && focus === "row") return "next-row";
  if (e.key === "ArrowUp" && focus === "row") return "previous-row";
  if (e.key === "PageUp" && focus === "row" && !e.shiftKey) return "first-row";
  if (e.key === "PageDown" && focus === "row" && !e.shiftKey) return "last-row";
  if (e.key === "Enter") return "open";
  if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) return "menu";
  return null;
}

// ---- Owner filter ----

/** Mine on the first run; an explicit choice (All or Mine) is kept. */
export function initialOwner(stored) {
  return stored === "all" ? "all" : "mine";
}

// ---- Selection and focus ----

/**
 * The selection after a refresh: the same thread while it is visible, else the row now at
 * its old position (or the new last row), else the first row; null for an empty view.
 */
export function fallbackSelection(selected, previousIds, ids) {
  if (!ids.length) return null;
  if (selected && ids.includes(selected)) return selected;
  const at = previousIds.indexOf(selected);
  if (at < 0) return ids[0];
  return ids[Math.min(at, ids.length - 1)];
}

/**
 * Cold open: the first row takes the focus only when nobody has it yet (`active` is the
 * focus kind: "body" or "none"), no dialog is open, and Settings is not shown.
 */
export function initialFocusAllowed({ active, dialogOpen, view }) {
  return (active === "body" || active === "none") && !dialogOpen && view !== "settings";
}
