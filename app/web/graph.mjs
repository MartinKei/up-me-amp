// Graph tab renderer: native HTML cards in a grid (one lane per tree depth, one row per
// card) and SVG connectors. app.js imports this module only on the first Graph tab open.
// No third-party library; the colors come from the shell.css tokens.
import { anchorScroll, graphModel, navigate, wheelZoom, ZOOM, zoomStep } from "./graph-model.mjs";
import { fallbackSelection } from "./model.mjs";

const SVG = "http://www.w3.org/2000/svg";
const KIND_TEXT = { amp: "Amp parent", local: "local link", both: "Amp parent and local link" };
const ARROWS = new Set(["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "PageUp", "PageDown"]);

// The zoom lives outside the mount, so a sync update, a theme change, or a tab change keeps it.
let zoom = ZOOM.reset;

function el(tag, className, text) {
  const n = document.createElement(tag);
  if (className) n.className = className;
  if (text !== undefined) n.textContent = text;
  return n;
}

function svg(tag, attrs) {
  const n = document.createElementNS(SVG, tag);
  for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
  return n;
}

/**
 * Mounts the graph into `host`. Returns { update(snapshot), kill() }.
 * `onSelect(id)` runs when a card gets the selection, `onOpen(id)` on a double click.
 */
export function mountGraph(host, snapshot, { onSelect, onOpen }) {
  const scroll = el("div", "graph-scroll");
  // The stage holds the connector layer and the tree side by side: the tree has only cards.
  // The zoom scales the stage (cards and connectors together); the sizer has the scaled
  // size, so the scroll area follows the zoom.
  const sizer = el("div", "graph-sizer");
  const stage = el("div", "graph-stage");
  const canvas = el("div", "graph-canvas");
  canvas.setAttribute("role", "tree");
  const lines = svg("svg", { class: "graph-links", "aria-hidden": "true" });
  const defs = svg("defs", {});
  for (const kind of Object.keys(KIND_TEXT)) {
    const marker = svg("marker", { id: `graph-arrow-${kind}`, viewBox: "0 0 8 8", refX: "7", refY: "4", markerWidth: "7", markerHeight: "7", orient: "auto" });
    marker.append(svg("path", { d: "M0,0 L8,4 L0,8 z", class: `arrow kind-${kind}` }));
    defs.append(marker);
  }
  lines.append(defs);
  const paths = svg("g", {});
  lines.append(paths);
  stage.append(lines, canvas);
  sizer.append(stage);
  scroll.append(sizer);
  const legend = el("p", "graph-legend");
  legend.setAttribute("aria-hidden", "true");
  for (const [kind, label] of Object.entries(KIND_TEXT)) legend.append(el("span", `kind-${kind}`, label));
  legend.append(el("span", "secondary", "dashed: second parent"));
  const bar = el("div", "graph-bar");
  const tools = el("div", "graph-zoom");
  tools.setAttribute("role", "toolbar");
  tools.setAttribute("aria-label", "Graph zoom");
  const zoomButton = (text, name, onClick) => {
    const b = el("button", "icon", text);
    b.type = "button";
    if (name) {
      b.setAttribute("aria-label", name);
      b.title = name;
    }
    b.addEventListener("click", onClick);
    return b;
  };
  const zoomOut = zoomButton("−", "Zoom out", () => applyZoom(zoomStep(zoom, -1)));
  const zoomReset = zoomButton("", null, () => applyZoom(ZOOM.reset));
  const zoomIn = zoomButton("+", "Zoom in", () => applyZoom(zoomStep(zoom, 1)));
  tools.append(zoomOut, zoomReset, zoomIn);
  bar.append(legend, tools);
  const described = el("ul", "sr-only");
  described.setAttribute("aria-label", "Graph links");
  host.replaceChildren(scroll, bar, described);

  let model = graphModel([], []);
  let selected = null;
  const cards = new Map();

  function setSelected(id) {
    if (!cards.has(id)) return;
    selected = id;
    for (const [cid, c] of cards) {
      c.setAttribute("aria-selected", String(cid === id));
      c.tabIndex = cid === id ? 0 : -1;
    }
    onSelect(id);
  }

  function focusCard(id) {
    setSelected(id);
    cards.get(id)?.focus();
    cards.get(id)?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  function card(n) {
    const c = el("div", "graph-card");
    c.setAttribute("role", "treeitem");
    c.setAttribute("aria-level", String(n.depth + 1));
    c.setAttribute("aria-label", n.title);
    c.setAttribute("aria-selected", "false");
    c.tabIndex = -1;
    c.dataset.threadId = n.id;
    c.style.gridRow = String(n.row + 1);
    c.style.gridColumn = String(n.depth + 1);
    const head = el("div", "graph-head");
    head.append(el("span", `dot state-${n.state.replace(/[^a-z_]/g, "") || "unknown"}`), el("span", "", n.state));
    if (n.waiting) head.append(el("span", "badge", "needs input"));
    c.append(head, el("div", "graph-title", n.title));
    if (n.cwd) c.append(el("div", "graph-path", n.cwd));
    c.addEventListener("click", () => focusCard(n.id));
    c.addEventListener("dblclick", () => onOpen(n.id));
    c.addEventListener("focus", () => selected !== n.id && setSelected(n.id));
    c.addEventListener("keydown", (e) => {
      if (!ARROWS.has(e.key) || e.metaKey || e.ctrlKey || e.altKey || e.shiftKey) return;
      e.preventDefault();
      e.stopPropagation();
      const next = navigate(model, n.id, e.key);
      if (next) focusCard(next);
    });
    return c;
  }

  /** Scales cards and connectors together; the focus and the selection stay. */
  function applyZoom(next) {
    const had = document.activeElement;
    zoom = next;
    stage.style.transform = `scale(${zoom / 100})`;
    sizer.style.width = `${stage.offsetWidth * (zoom / 100)}px`;
    sizer.style.height = `${stage.offsetHeight * (zoom / 100)}px`;
    zoomReset.textContent = `${zoom}%`;
    zoomReset.setAttribute("aria-label", `Reset zoom (now ${zoom}%)`);
    zoomReset.title = "Reset zoom to 100%";
    zoomOut.disabled = zoom <= ZOOM.min;
    zoomIn.disabled = zoom >= ZOOM.max;
    // A zoom button that becomes disabled loses the focus: keep the focus in the toolbar.
    if ((had === zoomOut || had === zoomIn) && had.disabled) zoomReset.focus();
  }

  // Cmd+wheel zooms around the pointer; any other wheel scrolls as usual.
  let wheelAcc = 0;
  scroll.addEventListener("wheel", (e) => {
    const r = wheelZoom(wheelAcc, e);
    if (!r) return;
    e.preventDefault();
    wheelAcc = r.acc;
    if (!r.dir) return;
    const from = zoom;
    const to = zoomStep(zoom, r.dir);
    if (to === from) return;
    const box = scroll.getBoundingClientRect();
    const pointer = { x: e.clientX - box.left, y: e.clientY - box.top };
    const next = anchorScroll({ left: scroll.scrollLeft, top: scroll.scrollTop }, pointer, from, to);
    applyZoom(to);
    scroll.scrollLeft = next.left;
    scroll.scrollTop = next.top;
  }, { passive: false });

  /** Connectors from the card boxes: primary links as elbows, secondary links dashed. */
  function drawLinks() {
    lines.setAttribute("width", String(canvas.scrollWidth));
    lines.setAttribute("height", String(canvas.scrollHeight));
    paths.replaceChildren();
    for (const e of model.edges) {
      const a = cards.get(e.source);
      const b = cards.get(e.target);
      if (!a || !b) continue;
      const x1 = a.offsetLeft + a.offsetWidth;
      const y1 = a.offsetTop + Math.min(a.offsetHeight / 2, 18);
      const x2 = b.offsetLeft - 2;
      const y2 = b.offsetTop + Math.min(b.offsetHeight / 2, 18);
      const mid = x1 + Math.max(12, (x2 - x1) / 2);
      // A secondary link to a card in a lane further right enters it from the left; to a
      // card in the same lane or further left it loops around the right edges, so it never
      // runs behind the cards between them.
      const xr = b.offsetLeft + b.offsetWidth + 2;
      const loop = Math.max(x1, xr) + 28;
      let d;
      if (e.primary) d = `M${x1},${y1} H${mid} V${y2} H${x2}`;
      else if (x2 > x1 + 10) d = `M${x1},${y1} C${x1 + 70},${y1} ${x2 - 70},${y2} ${x2},${y2}`;
      else d = `M${x1},${y1} C${loop},${y1} ${loop},${y2} ${xr},${y2}`;
      paths.append(svg("path", {
        d,
        class: `link kind-${e.kind}${e.primary ? "" : " secondary"}`,
        "marker-end": `url(#graph-arrow-${e.kind})`,
      }));
    }
  }
  // Offsets ignore the transform, so the connectors use unscaled card boxes.
  const resize = new ResizeObserver(() => {
    drawLinks();
    applyZoom(zoom);
  });
  resize.observe(canvas);

  function update(snap) {
    const focused = canvas.contains(document.activeElement) ? document.activeElement.dataset.threadId : null;
    const previousOrder = model.order;
    model = graphModel(snap.threads, snap.links);
    const titles = new Map(model.nodes.map((n) => [n.id, n.title]));
    cards.clear();
    canvas.replaceChildren();
    canvas.style.setProperty("--lanes", String(Math.max(1, ...model.nodes.map((n) => n.depth + 1))));
    for (const n of model.nodes) {
      const c = card(n);
      cards.set(n.id, c);
      canvas.append(c);
    }
    if (!model.nodes.length) canvas.append(el("p", "empty", "No active threads."));
    canvas.setAttribute("aria-label", `Graph: ${model.nodes.length} threads, ${model.edges.length} links`);
    described.replaceChildren(
      ...model.edges.map((e) =>
        el("li", "", `${titles.get(e.source)} → ${titles.get(e.target)} (${KIND_TEXT[e.kind]}${e.primary ? "" : ", second parent"})`),
      ),
    );
    // A refresh keeps the selection; a card that is gone passes it (and the focus) to the
    // card now at its old position.
    const before = selected;
    const keep = fallbackSelection(selected, previousOrder, model.order);
    selected = keep;
    for (const [cid, c] of cards) {
      c.setAttribute("aria-selected", String(cid === keep));
      c.tabIndex = cid === keep ? 0 : -1;
    }
    // An empty graph keeps the focus in the graph: on the zoom reset button.
    if (focused) (cards.get(focused) ?? cards.get(keep) ?? zoomReset).focus();
    else if (before && keep !== before) onSelect(keep);
    drawLinks();
    applyZoom(zoom);
  }

  update(snapshot);
  return {
    update,
    kill() {
      resize.disconnect();
      host.replaceChildren();
    },
  };
}
