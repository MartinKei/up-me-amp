// Pure graph model for the Graph tab. No DOM: graph.mjs and the Node tests import it.
//
// Nodes: every active thread, also one with no links.
// Links: an Amp parent ID (kind "amp") and a local link (kind "local") between two
// active threads. The same pair from both sources is one link of kind "both".
// A link with a missing or archived endpoint, and a self link, is left out.
//
// Each node has at most one primary parent, which gives the tree layout and the arrow
// keys: the Amp parent first, else the local parent with the smallest thread ID. A primary
// parent that would close a cycle is rejected, so the node becomes a root. All other links
// stay as secondary links. No node and no link is hidden.

/** Newest first; equal times by ID, so the order never depends on the input order. */
const newestFirst = (a, b) =>
  (b.updated_at ?? "").localeCompare(a.updated_at ?? "") || a.id.localeCompare(b.id);
const byId = (a, b) => (a < b ? -1 : a > b ? 1 : 0);

export function graphModel(threads, links) {
  const active = threads.filter((t) => !t.archived);
  const ids = new Set(active.map((t) => t.id));
  const edges = new Map();
  const add = (source, target, kind) => {
    if (!source || source === target || !ids.has(source) || !ids.has(target)) return;
    const key = `${source}\u0000${target}`;
    const old = edges.get(key);
    edges.set(key, { source, target, kind: old && old.kind !== kind ? "both" : kind, primary: false });
  };
  for (const t of active) add(t.parent_id, t.id, "amp");
  for (const l of links) add(l.from_id, l.to_id, "local");

  // Primary parents: Amp parents first, then local ones, each pass in thread ID order.
  const parent = new Map();
  const parentKind = new Map();
  const closesCycle = (child, candidate) => {
    for (let p = candidate; p; p = parent.get(p)) if (p === child) return true;
    return false;
  };
  const incoming = (child, kinds) =>
    [...edges.values()].filter((e) => e.target === child && kinds.includes(e.kind)).map((e) => e.source).sort(byId);
  const sortedIds = [...ids].sort(byId);
  for (const [kinds, kind] of [[["amp", "both"], "amp"], [["local"], "local"]]) {
    for (const child of sortedIds) {
      if (parent.has(child)) continue;
      const candidate = incoming(child, kinds).find((p) => !closesCycle(child, p));
      if (candidate) {
        parent.set(child, candidate);
        edges.get(`${candidate}\u0000${child}`).primary = true;
        parentKind.set(child, kind);
      }
    }
  }

  // Tree layout: roots and siblings newest first; one row per card in depth-first order.
  const sorted = [...active].sort(newestFirst);
  const children = new Map(sorted.map((t) => [t.id, []]));
  for (const t of sorted) if (parent.has(t.id)) children.get(parent.get(t.id)).push(t.id);
  const roots = sorted.filter((t) => !parent.has(t.id)).map((t) => t.id);
  const order = [];
  const depth = new Map();
  const walk = (id, d) => {
    depth.set(id, d);
    order.push(id);
    for (const c of children.get(id)) walk(c, d + 1);
  };
  for (const id of roots) walk(id, 0);

  const thread = new Map(active.map((t) => [t.id, t]));
  const nodes = order.map((id, row) => {
    const t = thread.get(id);
    return {
      id,
      title: t.title || t.id,
      state: t.agent_state ?? "unknown",
      waiting: Boolean(t.waiting_on_input),
      cwd: t.cwd ?? null,
      parent: parent.get(id) ?? null,
      parentKind: parentKind.get(id) ?? null,
      children: children.get(id),
      depth: depth.get(id),
      row,
    };
  });
  const edgeList = [...edges.values()].sort((a, b) => byId(a.source, b.source) || byId(a.target, b.target));
  return { nodes, edges: edgeList, roots, order };
}

/**
 * The card that a key moves to from `id`, or null: Left = primary parent,
 * Right = first child, Up/Down = previous/next sibling (the roots are siblings),
 * Page Up/Page Down = the first/last card in displayed order.
 */
export function navigate(model, id, key) {
  const node = model.nodes.find((n) => n.id === id);
  if (!node) return null;
  const siblings = node.parent ? model.nodes.find((n) => n.id === node.parent).children : model.roots;
  const i = siblings.indexOf(id);
  switch (key) {
    case "ArrowLeft": return node.parent;
    case "ArrowRight": return node.children[0] ?? null;
    case "ArrowUp": return siblings[i - 1] ?? null;
    case "ArrowDown": return siblings[i + 1] ?? null;
    case "PageUp": return model.order[0] ?? null;
    case "PageDown": return model.order[model.order.length - 1] ?? null;
    default: return null;
  }
}

/** Graph zoom in percent: the Graph tab only, never the app-wide zoom. */
export const ZOOM = { min: 50, max: 200, step: 10, reset: 100 };

export function zoomClamp(z) {
  if (!Number.isFinite(z)) return ZOOM.reset;
  return Math.min(ZOOM.max, Math.max(ZOOM.min, Math.round(z)));
}

/** One step in (`dir` 1) or out (-1); an off-grid value snaps to the next grid step. */
export function zoomStep(z, dir) {
  const grid = dir > 0 ? Math.floor(z / ZOOM.step) + 1 : Math.ceil(z / ZOOM.step) - 1;
  return zoomClamp(grid * ZOOM.step);
}

const WHEEL_STEP = 40;

/**
 * Cmd+wheel zoom: null when the wheel event is not a zoom (a plain wheel scrolls). Else
 * the new accumulated delta and the step: 1 in, -1 out, 0 not yet (trackpad deltas are
 * small). A change of direction starts the sum again.
 */
export function wheelZoom(acc, e) {
  if (!e.metaKey || e.ctrlKey || e.altKey) return null;
  const sum = Math.sign(acc) === Math.sign(e.deltaY) ? acc + e.deltaY : e.deltaY;
  if (Math.abs(sum) < WHEEL_STEP) return { acc: sum, dir: 0 };
  return { acc: 0, dir: sum < 0 ? 1 : -1 };
}

/** The scroll position that keeps the content point under `pointer` in place. */
export function anchorScroll(scroll, pointer, from, to) {
  const f = to / from;
  return {
    left: Math.max(0, (scroll.left + pointer.x) * f - pointer.x),
    top: Math.max(0, (scroll.top + pointer.y) * f - pointer.y),
  };
}
