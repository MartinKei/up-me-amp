// Pure graph model for the Graph tab. No DOM, no Sigma: graph.mjs and the Node tests
// import this module.
//
// Nodes: every active thread, also one with no links.
// Links: an Amp parent ID (kind "amp") and a local link (kind "local") between two
// active threads. The same pair from both sources is one link of kind "both".
// A link with a missing or archived endpoint, and a self link, is left out.

export function graphModel(threads, links) {
  const active = threads.filter((t) => !t.archived);
  const ids = new Set(active.map((t) => t.id));
  const edges = new Map();
  const add = (source, target, kind) => {
    if (!source || source === target || !ids.has(source) || !ids.has(target)) return;
    const key = `${source}\u0000${target}`;
    const old = edges.get(key);
    edges.set(key, { source, target, kind: old && old.kind !== kind ? "both" : kind });
  };
  for (const t of active) add(t.parent_id, t.id, "amp");
  for (const l of links) add(l.from_id, l.to_id, "local");
  const edgeList = [...edges.values()];
  const pos = layout(active, edgeList);
  const nodes = active.map((t) => ({
    id: t.id,
    label: shortLabel(t.title || t.id),
    fullLabel: t.title || t.id,
    state: t.agent_state ?? "unknown",
    waiting: Boolean(t.waiting_on_input),
    ...pos.get(t.id),
  }));
  return { nodes, edges: edgeList };
}

const LABEL_MAX = 32;

/** A graph label of at most 32 characters; the full title shows on hover and selection. */
export function shortLabel(title, max = LABEL_MAX) {
  return title.length <= max ? title : `${title.slice(0, max - 1).trimEnd()}…`;
}

/** Newest first; equal times by ID, so the order never depends on the input order. */
const newestFirst = (a, b) =>
  (b.updated_at ?? "").localeCompare(a.updated_at ?? "") || a.id.localeCompare(b.id);

/**
 * One row per thread: the newest `updated_at` at the top (Sigma's y axis points up), the
 * oldest at the bottom, equal times by ID. So no two labels share a row.
 * x = depth along the links (roots at 0); a node in a rootless cycle gets depth 0.
 */
const ROW = 1;
const COLUMN = 4;

function layout(threads, edges) {
  const ids = threads.map((t) => t.id);
  const children = new Map(ids.map((id) => [id, []]));
  const indegree = new Map(ids.map((id) => [id, 0]));
  for (const e of edges) {
    children.get(e.source).push(e.target);
    indegree.set(e.target, indegree.get(e.target) + 1);
  }
  const depth = new Map();
  const visit = (id, d) => {
    if (depth.has(id) && depth.get(id) >= d) return;
    if (d > ids.length) return; // cycle guard
    depth.set(id, d);
    for (const c of children.get(id)) visit(c, d + 1);
  };
  const ordered = [...threads].sort(newestFirst).map((t) => t.id);
  for (const id of ordered) if (indegree.get(id) === 0) visit(id, 0);
  for (const id of ordered) if (!depth.has(id)) visit(id, 0);
  const pos = new Map();
  ordered.forEach((id, rank) => pos.set(id, { x: depth.get(id) * COLUMN, y: -rank * ROW }));
  return pos;
}
