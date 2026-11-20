// Graph tab renderer. app.js imports this module only on the first Graph tab open;
// this module then loads the vendored Sigma.js and graphology files (local, pinned in
// vendor/SHA256SUMS). Nothing loads from the network.
import { graphModel } from "./graph-model.mjs";

const VENDOR = ["./vendor/graphology.umd.min.js", "./vendor/sigma.min.js"];
const KIND_TEXT = { amp: "Amp parent", local: "local link", both: "Amp parent and local link" };
const KIND_COLOR = { amp: "#7aa2f7", local: "#e0af68", both: "#bb9af7" };
const STATE_COLOR = { idle: "#9ece6a", working: "#7aa2f7", running_tools: "#7aa2f7", awaiting_approval: "#e0af68", error: "#f7768e" };

function loadScript(src) {
  return new Promise((resolve, reject) => {
    const s = document.createElement("script");
    s.src = new URL(src, import.meta.url).href;
    s.onload = resolve;
    s.onerror = () => reject(new Error(`cannot load ${src}`));
    document.head.append(s);
  });
}

let libraries = null;
let loading = null;
/** Loads the vendored libraries once. A failed load can be retried. */
export function loadLibraries() {
  loading ??= (async () => {
    // Sequential: Sigma's bundle does not need graphology at load, but keep the order fixed.
    for (const src of VENDOR) await loadScript(src);
    const Sigma = window.Sigma?.Sigma ?? window.Sigma;
    if (typeof Sigma !== "function" || typeof window.graphology !== "function") {
      throw new Error("graph libraries did not load");
    }
    libraries = { Sigma, Graph: window.graphology };
  })().catch((e) => {
    loading = null;
    throw e;
  });
  return loading;
}

function text(tag, value) {
  const n = document.createElement(tag);
  n.textContent = value;
  return n;
}

/**
 * Mounts the graph into `host`, synchronously: call it only after `loadLibraries()`
 * resolved and the caller checked that the Graph tab is still the current view.
 * Returns { update(snapshot), kill() }. `onSelect(id)` runs on a node click.
 */
export function mountGraph(host, snapshot, onSelect) {
  if (!libraries) throw new Error("graph libraries are not loaded");
  const { Sigma, Graph } = libraries;
  const canvas = document.createElement("div");
  canvas.className = "graph-canvas";
  const legend = document.createElement("p");
  legend.className = "graph-legend";
  legend.setAttribute("aria-hidden", "true");
  for (const [kind, label] of Object.entries(KIND_TEXT)) {
    const item = text("span", label);
    item.style.setProperty("--kind", KIND_COLOR[kind]);
    legend.append(item);
  }
  const described = document.createElement("ul");
  described.className = "sr-only";
  described.setAttribute("aria-label", "Graph links");
  host.replaceChildren(canvas, legend, described);

  const graph = new Graph({ type: "directed", multi: false });
  // Sigma 4 options only (no styles API): node label, x, y, size, and color attributes.
  const renderer = new Sigma(graph, canvas, {
    renderEdgeLabels: false,
    labelRenderedSizeThreshold: 0,
  });
  renderer.on("clickNode", ({ node }) => onSelect(node));

  let titles = new Map();
  let summary = "";
  // The accessible summary appears only after Sigma rendered the current graph.
  renderer.on("afterRender", () => host.setAttribute("aria-label", summary));

  function update(snap) {
    const model = graphModel(snap.threads, snap.links);
    titles = new Map(model.nodes.map((n) => [n.id, n.label]));
    graph.clear();
    for (const n of model.nodes) {
      graph.addNode(n.id, {
        x: n.x,
        y: n.y,
        size: n.waiting ? 9 : 7,
        label: n.label,
        color: STATE_COLOR[n.state] ?? "#9aa0ab",
      });
    }
    for (const e of model.edges) {
      graph.addDirectedEdge(e.source, e.target, { color: KIND_COLOR[e.kind], size: 2, kind: e.kind });
    }
    summary = `Graph: ${model.nodes.length} threads, ${model.edges.length} links`;
    described.replaceChildren(
      ...model.edges.map((e) => text("li", `${titles.get(e.source)} → ${titles.get(e.target)} (${KIND_TEXT[e.kind]})`)),
    );
    renderer.refresh();
  }

  update(snapshot);
  return {
    update,
    kill() {
      renderer.kill();
      host.removeAttribute("aria-label");
      host.replaceChildren();
    },
  };
}
