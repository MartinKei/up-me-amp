// Graph UI wiring: focusable cards in an accessible tree, SVG connectors, the shared menu
// and dialogs, keys, and the shared palette.
// Run: node --test app/web-tests/graph-ui.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { keyAction } from "../web/model.mjs";

const web = (f) => readFileSync(new URL(`../web/${f}`, import.meta.url), "utf8");
const key = (k, extra = {}) => ({ key: k, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...extra });

test("cards are focusable tree items with a level, a label, and a roving tab stop", () => {
  const graph = web("graph.mjs");
  assert.match(graph, /setAttribute\("role", "tree"\)/);
  assert.match(graph, /setAttribute\("role", "treeitem"\)/);
  assert.match(graph, /setAttribute\("aria-level"/);
  assert.match(graph, /setAttribute\("aria-label"/);
  assert.match(graph, /tabIndex = /);
  assert.match(graph, /dataset\.threadId = /);
});

test("connectors are SVG paths; secondary links are drawn and listed", () => {
  const graph = web("graph.mjs");
  assert.match(graph, /createElementNS\(SVG, tag\)/);
  assert.match(graph, /svg\("svg", /);
  assert.match(graph, /svg\("path", /);
  assert.match(graph, /secondary/);
  assert.match(graph, /aria-label", "Graph links"/);
  assert.match(graph, /ResizeObserver/);
});

test("the arrow keys of a card use the pure navigation; Enter and the menu key go to app.js", () => {
  const graph = web("graph.mjs");
  assert.match(graph, /navigate\(model, /);
  assert.match(graph, /ArrowLeft|navigate/);
  assert.equal(keyAction(key("Enter"), { focus: "node" }), "open");
  assert.equal(keyAction(key("ContextMenu"), { focus: "node" }), "menu");
  assert.equal(keyAction(key("F10", { shiftKey: true }), { focus: "node" }), "menu");
  // The arrows of a card belong to the graph, not to the table rows.
  assert.equal(keyAction(key("ArrowDown"), { focus: "node" }), null);
  assert.equal(keyAction(key("Escape"), { focus: "node" }), "escape");
});

test("app.js uses the shared menu and dialogs for cards; no WebKit menu anywhere", () => {
  const app = web("app.js");
  assert.match(app, /#graph \[data-thread-id\]/);
  assert.match(app, /closest\?\.\("#rows \[data-thread-id\], #graph \[data-thread-id\]"\)/);
  assert.match(app, /if \(target\.matches\?\.\("#graph \[role='treeitem'\]"\)\) return "node"/);
  assert.match(app, /onOpen: \(id\) => run\("open", id\)/);
  assert.match(app, /e\.preventDefault\(\);\n\s*const r = e\.target\.closest/);
});

test("the graph colors come from the shared palette tokens only", () => {
  const css = web("shell.css");
  const graphCss = css.slice(css.indexOf("/* Graph */"));
  assert.ok(css.includes("/* Graph */"));
  assert.doesNotMatch(graphCss.split("/* End graph */")[0], /#[0-9a-f]{3,8}\b|rgb\(/i);
  assert.doesNotMatch(web("graph.mjs"), /#[0-9a-f]{6}\b|rgb\(/i);
  for (const k of ["link-amp", "link-local", "link-both"]) assert.match(graphCss, new RegExp(`var\\(--${k}\\)`), k);
});

test("zoom controls: a labelled toolbar in the Graph tab; the graph scales, not the app", () => {
  const graph = web("graph.mjs");
  assert.match(graph, /setAttribute\("role", "toolbar"\)/);
  assert.match(graph, /"Graph zoom"/);
  assert.match(graph, /"Zoom out"/);
  assert.match(graph, /"Zoom in"/);
  assert.match(graph, /Reset zoom \(now \$\{zoom\}%\)/);
  // Cards and connectors share one scaled stage; a sizer keeps normal scrolling.
  assert.match(graph, /stage\.style\.transform = `scale\(/);
  assert.match(graph, /sizer\.style\.width = /);
  // The zoom lives outside the mount, so a sync update or a remount keeps it.
  assert.match(graph, /^let zoom = ZOOM\.reset;/m);
  for (const f of ["graph.mjs", "app.js", "shell.css"]) {
    assert.doesNotMatch(web(f), /setZoom|zoomLevel|document\.body\.style\.zoom|^\s*zoom:/m, f);
  }
});

test("Cmd+wheel over the graph zooms around the pointer; a plain wheel keeps scrolling", () => {
  const graph = web("graph.mjs");
  assert.match(graph, /scroll\.addEventListener\("wheel", /);
  assert.match(graph, /\{ passive: false \}/);
  const handler = graph.slice(graph.indexOf('scroll.addEventListener("wheel"'));
  // preventDefault only after wheelZoom said it is a zoom wheel.
  assert.ok(handler.indexOf("wheelZoom(") < handler.indexOf("preventDefault()"));
  assert.match(handler, /if \(!r\) return;/);
  assert.match(handler, /anchorScroll\(/);
});
