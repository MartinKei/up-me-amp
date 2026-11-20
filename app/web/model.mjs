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
