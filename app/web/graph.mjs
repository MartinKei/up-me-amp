// Graph tab renderer. app.js imports this module only on the first Graph tab open;
// this module then loads the vendored Sigma.js and graphology files (local, pinned in
// vendor/SHA256SUMS). Nothing loads from the network.
import { graphModel } from "./graph-model.mjs";

const VENDOR = ["./vendor/graphology.umd.min.js", "./vendor/sigma.min.js"];
const KIND_TEXT = { amp: "Amp parent", local: "local link", both: "Amp parent and local link" };
const KIND_TOKEN = { amp: "link-amp", local: "link-local", both: "link-both" };
const STATE_TOKEN = { idle: "state-idle", working: "state-busy", running_tools: "state-busy", awaiting_approval: "state-waiting", error: "state-error" };

/** The shared palette: CSS custom properties from shell.css (no own colors here). */
function palette() {
  const css = getComputedStyle(document.documentElement);
  return (name) => css.getPropertyValue(`--${name}`).trim();
}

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
    // Sigma 4 replaces the whole default node style when `styles.nodes` is given, so keep
    // the defaults (the color, size, and label attribute mapping) at hand to extend them.
    const defaults = window.Sigma?.DEFAULT_STYLES ?? Sigma.DEFAULT_STYLES;
    if (!defaults?.nodes) throw new Error("Sigma default styles are missing");
    libraries = { Sigma, Graph: window.graphology, DEFAULT_STYLES: defaults };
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
  const { Sigma, Graph, DEFAULT_STYLES } = libraries;
  const canvas = document.createElement("div");
  canvas.className = "graph-canvas";
  const color = palette();
  const legend = document.createElement("p");
  legend.className = "graph-legend";
  legend.setAttribute("aria-hidden", "true");
  for (const [kind, label] of Object.entries(KIND_TEXT)) {
    const item = text("span", label);
    item.style.setProperty("--kind", `var(--${KIND_TOKEN[kind]})`);
    legend.append(item);
  }
  const described = document.createElement("ul");
  described.className = "sr-only";
  described.setAttribute("aria-label", "Graph links");
  const order = document.createElement("ol");
  order.className = "sr-only";
  order.setAttribute("aria-label", "Graph threads, newest first");
  host.replaceChildren(canvas, legend, order, described);

  const graph = new Graph({ type: "directed", multi: false });
  // Small nodes with a fixed size on screen (also when zooming); light labels on the
  // charcoal canvas through Sigma 4 styles.
  // Sigma 4 options: settings and styles are separate objects.
  const renderer = new Sigma(graph, canvas, {
    settings: {
      renderEdgeLabels: false,
      labelRenderedSizeThreshold: 0,
      itemSizesReference: "screen",
      zoomToSizeRatioFunction: () => 1,
      stagePadding: 24,
    },
    styles: { nodes: { ...DEFAULT_STYLES.nodes, labelColor: color("text"), labelSize: 12 } },
  });
  // Full title on hover and on selection; the short label otherwise.
  let selected = null;
  const fullLabel = (node, full) => {
    if (graph.hasNode(node)) {
      graph.setNodeAttribute(node, "label", graph.getNodeAttribute(node, full ? "fullLabel" : "shortLabel"));
    }
  };
  renderer.on("enterNode", ({ node }) => fullLabel(node, true));
  renderer.on("leaveNode", ({ node }) => fullLabel(node, node === selected));
  renderer.on("clickNode", ({ node }) => {
    const previous = selected;
    selected = node;
    if (previous && previous !== node) fullLabel(previous, false);
    fullLabel(node, true);
    onSelect(node);
  });

  let titles = new Map();
  let summary = "";
  // The accessible summary appears only after Sigma rendered the current graph.
  renderer.on("afterRender", () => host.setAttribute("aria-label", summary));

  function update(snap) {
    const model = graphModel(snap.threads, snap.links);
    titles = new Map(model.nodes.map((n) => [n.id, n.fullLabel]));
    graph.clear();
    for (const n of model.nodes) {
      graph.addNode(n.id, {
        x: n.x,
        y: n.y,
        size: n.waiting ? 5 : 4,
        label: n.id === selected ? n.fullLabel : n.label,
        shortLabel: n.label,
        fullLabel: n.fullLabel,
        color: color(STATE_TOKEN[n.state] ?? "muted"),
      });
    }
    for (const e of model.edges) {
      graph.addDirectedEdge(e.source, e.target, { color: color(KIND_TOKEN[e.kind]), size: 1.5, kind: e.kind });
    }
    summary = `Graph: ${model.nodes.length} threads, ${model.edges.length} links`;
    described.replaceChildren(
      ...model.edges.map((e) => text("li", `${titles.get(e.source)} → ${titles.get(e.target)} (${KIND_TEXT[e.kind]})`)),
    );
    // The same top-to-bottom order as on screen (Sigma's y axis points up).
    order.replaceChildren(...[...model.nodes].sort((a, b) => b.y - a.y).map((n) => text("li", `Row: ${n.fullLabel}`)));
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
