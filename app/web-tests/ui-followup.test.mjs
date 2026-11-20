// UI follow-up: graph order, shared charcoal palette, sync indicator,
// Mine/All ownership filter. Deterministic fixtures only.
// Run: node --test app/web-tests/ui-followup.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { graphModel } from "../web/graph-model.mjs";
import { ownedThreads } from "../web/model.mjs";

const web = (f) => readFileSync(new URL(`../web/${f}`, import.meta.url), "utf8");
const t = (id, updated_at, extra = {}) => ({ id, title: `Title ${id}`, archived: false, parent_id: null, agent_state: "idle", updated_at, ...extra });

// ---- Graph order: newest at the top, one row per card, ties by ID ----
test("graph rows: newest updated_at at the top, a child right after its parent, ties by ID", () => {
  const threads = [
    t("T-old", "2026-01-01T00:00:00.000Z"),
    t("T-new", "2026-03-01T00:00:00.000Z"),
    t("T-tie-b", "2026-02-01T00:00:00.000Z"),
    t("T-tie-a", "2026-02-01T00:00:00.000Z", { parent_id: "T-new" }),
  ];
  const m = graphModel(threads, []);
  const topToBottom = [...m.nodes].sort((a, b) => a.row - b.row).map((n) => n.id);
  assert.deepEqual(topToBottom, ["T-new", "T-tie-a", "T-tie-b", "T-old"]);
  assert.equal(new Set(m.nodes.map((n) => n.row)).size, 4, "one row per card: cards cannot overlap");
});

test("graph order is deterministic for any input order", () => {
  const threads = [t("T-c", "2026-01-02T00:00:00.000Z"), t("T-a", "2026-01-02T00:00:00.000Z"), t("T-b", "2026-01-03T00:00:00.000Z")];
  const pos = (list) => graphModel(list, []).nodes.map((n) => `${n.id}:${n.depth},${n.row}`).sort();
  assert.deepEqual(pos(threads), pos([...threads].reverse()));
});

test("a child is in the lane right of its parent, and link types are kept", () => {
  const m = graphModel([t("T-p", "2026-01-01T00:00:00.000Z"), t("T-c", "2026-01-02T00:00:00.000Z", { parent_id: "T-p" })], []);
  const p = m.nodes.find((n) => n.id === "T-p");
  const c = m.nodes.find((n) => n.id === "T-c");
  assert.equal(c.depth, p.depth + 1, "child right of its parent");
  assert.equal(c.row, p.row + 1, "child right after its parent");
  assert.deepEqual(m.edges.map((e) => e.kind), ["amp"], "link types are kept");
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

test("the graph uses the shared palette: no own colors in graph.mjs, the canvas on --bg", () => {
  const graph = web("graph.mjs");
  assert.doesNotMatch(graph, /#[0-9a-fA-F]{3,8}\b/, "graph.mjs takes colors from the CSS tokens");
  const css = web("shell.css");
  const scroll = css.match(/\.graph-scroll\s*\{([^}]*)\}/)[1];
  assert.match(scroll, /background:\s*var\(--bg\)/);
  // The color value white, not the white-space property.
  assert.doesNotMatch(css, /#e9ebf0|#fff\b|#ffffff|:\s*white\b/i);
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
