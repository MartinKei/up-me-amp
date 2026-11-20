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
  const pos = layout(active.map((t) => t.id), edgeList);
  const nodes = active.map((t) => ({
    id: t.id,
    label: t.title || t.id,
    state: t.agent_state ?? "unknown",
    waiting: Boolean(t.waiting_on_input),
    ...pos.get(t.id),
  }));
  return { nodes, edges: edgeList };
}

/**
 * Layered layout: x = depth along the links (roots at 0), y = position in the layer.
 * A node in a cycle without a root gets depth 0. Nodes without links share layer 0.
 */
function layout(ids, edges) {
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
  for (const id of ids) if (indegree.get(id) === 0) visit(id, 0);
  for (const id of ids) if (!depth.has(id)) visit(id, 0);
  const layers = new Map();
  const pos = new Map();
  for (const id of ids) {
    const d = depth.get(id);
    const row = layers.get(d) ?? 0;
    layers.set(d, row + 1);
    pos.set(id, { x: d * 10, y: -row * 3 });
  }
  return pos;
}
