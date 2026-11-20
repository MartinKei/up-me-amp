// UI follow-up: graph order and labels, shared charcoal palette, sync indicator,
// Mine/All ownership filter. Deterministic fixtures only.
// Run: node --test app/web-tests/ui-followup.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { graphModel, shortLabel } from "../web/graph-model.mjs";
import { ownedThreads } from "../web/model.mjs";

const web = (f) => readFileSync(new URL(`../web/${f}`, import.meta.url), "utf8");
const t = (id, updated_at, extra = {}) => ({ id, title: `Title ${id}`, archived: false, parent_id: null, agent_state: "idle", updated_at, ...extra });

// ---- Graph order: newest at top (largest y in Sigma's y-up space), ties by ID ----
test("graph rows: newest updated_at at the top, oldest at the bottom, ties by ID", () => {
  const threads = [
    t("T-old", "2026-01-01T00:00:00.000Z"),
    t("T-new", "2026-03-01T00:00:00.000Z"),
    t("T-tie-b", "2026-02-01T00:00:00.000Z"),
    t("T-tie-a", "2026-02-01T00:00:00.000Z", { parent_id: "T-new" }),
  ];
  const m = graphModel(threads, []);
  const topToBottom = [...m.nodes].sort((a, b) => b.y - a.y).map((n) => n.id);
  assert.deepEqual(topToBottom, ["T-new", "T-tie-a", "T-tie-b", "T-old"]);
  assert.equal(new Set(m.nodes.map((n) => n.y)).size, 4, "one row per thread: labels cannot share a row");
});

test("graph order is deterministic for any input order", () => {
  const threads = [t("T-c", "2026-01-02T00:00:00.000Z"), t("T-a", "2026-01-02T00:00:00.000Z"), t("T-b", "2026-01-03T00:00:00.000Z")];
  const pos = (list) => graphModel(list, []).nodes.map((n) => `${n.id}:${n.x},${n.y}`).sort();
  assert.deepEqual(pos(threads), pos([...threads].reverse()));
});

test("graph rows have meaningful spacing, and depth still follows the links", () => {
  const m = graphModel([t("T-p", "2026-01-01T00:00:00.000Z"), t("T-c", "2026-01-02T00:00:00.000Z", { parent_id: "T-p" })], []);
  const p = m.nodes.find((n) => n.id === "T-p");
  const c = m.nodes.find((n) => n.id === "T-c");
  assert.ok(c.x > p.x, "child right of its parent");
  assert.ok(Math.abs(c.y - p.y) >= 1, "row spacing");
  assert.deepEqual(m.edges.map((e) => e.kind), ["amp"], "link types are kept");
});

test("graph labels are short; the full title stays available", () => {
  const long = "WKW-3116: Implement batch-processing Huey queue and queue tracking for everything";
  assert.equal(shortLabel(long).length <= 32, true);
  assert.ok(shortLabel(long).endsWith("…"));
  assert.equal(shortLabel("Short title"), "Short title");
  const m = graphModel([t("T-l", "2026-01-01T00:00:00.000Z", { title: long })], []);
  assert.equal(m.nodes[0].label, shortLabel(long));
  assert.equal(m.nodes[0].fullLabel, long);
});

// ---- Shared softened charcoal palette ----
function tokens() {
  const css = web("shell.css");
  const root = css.match(/:root\s*\{([^}]*)\}/)[1];
  return Object.fromEntries([...root.matchAll(/--([\w-]+)\s*:\s*(#[0-9a-fA-F]{6})/g)].map((m) => [m[1], m[2].toLowerCase()]));
}
const lum = (hex) => {
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
};
const contrast = (a, b) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05);

test("palette: softened charcoal background, not black and not light", () => {
  const p = tokens();
  for (const k of ["bg", "panel", "line", "text", "muted", "link-amp", "link-local", "link-both", "state-idle", "state-busy", "state-waiting", "state-error"]) {
    assert.ok(p[k], `token --${k}`);
  }
  assert.notEqual(p.bg, "#000000");
  assert.ok(lum(p.bg) > 0.01 && lum(p.bg) < 0.03, `--bg is charcoal (${p.bg})`);
  assert.ok(lum(p.panel) < 0.06, "--panel stays dark");
});

test("palette: readable contrast for text and muted accents", () => {
  const p = tokens();
  assert.ok(contrast(p.text, p.bg) >= 7, "text on bg");
  assert.ok(contrast(p.muted, p.bg) >= 4.5, "muted on bg");
  for (const k of ["link-amp", "link-local", "link-both", "state-idle", "state-busy", "state-waiting", "state-error"]) {
    assert.ok(contrast(p[k], p.bg) >= 3, `--${k} on bg`);
    assert.ok(contrast(p[k], p.bg) <= 11, `--${k} stays muted`);
  }
});

test("the graph uses the shared palette: no own colors and no light canvas", () => {
  const graph = web("graph.mjs");
  assert.doesNotMatch(graph, /#[0-9a-fA-F]{3,8}\b/, "graph.mjs reads colors from CSS tokens");
  assert.match(graph, /getPropertyValue\(/);
  const css = web("shell.css");
  const canvas = css.match(/\.graph-canvas\s*\{([^}]*)\}/)[1];
  assert.match(canvas, /background:\s*var\(--bg\)/);
  // The color value white, not the white-space property.
  assert.doesNotMatch(css, /#e9ebf0|#fff\b|#ffffff|:\s*white\b/i);
});

test("graph styles extend Sigma's default node style instead of replacing it", () => {
  // Sigma 4 uses `styles.nodes ?? DEFAULT_STYLES.nodes`: an own `nodes` object replaces the
  // mapping of the color, size, and label attributes unless it spreads the defaults.
  const graph = web("graph.mjs");
  const nodes = graph.match(/styles:\s*\{\s*nodes:\s*\{([^}]*)\}/);
  assert.ok(nodes, "styles.nodes");
  assert.match(nodes[1], /\.\.\.\s*[\w.]*DEFAULT_STYLES\.nodes/);
});

test("Sigma 4 settings are nested under settings, so the screen-size nodes apply", () => {
  // Sigma 4 options are { settings, styles, ... }; top-level setting keys are ignored.
  const graph = web("graph.mjs");
  const settings = graph.match(/settings:\s*\{([^}]*)\}/);
  assert.ok(settings, "options.settings");
  assert.match(settings[1], /itemSizesReference:\s*"screen"/);
  assert.match(settings[1], /zoomToSizeRatioFunction/);
  const call = graph.match(/new Sigma\(graph, canvas, \{([\s\S]*?)\n  \}\);/)[1];
  assert.doesNotMatch(call.replace(/settings:\s*\{[^}]*\}/, ""), /itemSizesReference|renderEdgeLabels|labelRenderedSizeThreshold/);
});

test("the native window background equals --bg, so the shell shows no color flash", () => {
  const lib = readFileSync(new URL("../src/lib.rs", import.meta.url), "utf8");
  const [, r, g, b] = lib.match(/background_color\(Color\((\d+),\s*(\d+),\s*(\d+),\s*255\)\)/).map(Number);
  const hex = "#" + [r, g, b].map((v) => v.toString(16).padStart(2, "0")).join("");
  assert.equal(hex, tokens().bg);
});

// ---- Sync indicator ----
test("sync indicator: hidden by default, rotating icon and 1/2/3 dots, fixed width, reduced motion", () => {
  const html = web("index.html");
  assert.match(html, /<span id="sync-indicator"[^>]*hidden/);
  assert.match(html, /class="sync-icon"/);
  assert.equal((html.match(/class="sync-dot"/g) ?? []).length, 3);
  const css = web("shell.css");
  assert.match(css, /#sync-indicator\s*\{[^}]*width:\s*[\d.]+(ch|rem|px)/);
  assert.match(css, /@keyframes\s+sync-spin/);
  assert.match(css, /@keyframes\s+sync-dots/);
  const reduced = css.match(/@media\s*\(prefers-reduced-motion:\s*reduce\)\s*\{([\s\S]*?)\n\}/);
  assert.ok(reduced, "reduced-motion block");
  assert.match(reduced[1], /animation:\s*none/);
});

// ---- Mine/All ownership filter ----
test("Mine keeps only threads whose Amp creator is the current user; All keeps all", () => {
  const threads = [t("T-1", "x", { creator_user_id: "u-me" }), t("T-2", "x", { creator_user_id: "u-other" }), t("T-3", "x", { creator_user_id: null })];
  assert.deepEqual(ownedThreads(threads, "all", "u-me").map((x) => x.id), ["T-1", "T-2", "T-3"]);
  assert.deepEqual(ownedThreads(threads, "mine", "u-me").map((x) => x.id), ["T-1"]);
  assert.deepEqual(ownedThreads(threads, "mine", null).map((x) => x.id), [], "unknown user: Mine shows nothing, never a guess");
});

test("the ownership filter is one global control used by tree, archive, and graph", () => {
  const html = web("index.html");
  assert.match(html, /data-owner="mine"/);
  assert.match(html, /data-owner="all"/);
  const app = web("app.js");
  assert.match(app, /ownedThreads\(/);
  assert.match(app, /visibleSnapshot\(\)/);
});
