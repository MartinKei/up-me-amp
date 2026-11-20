// Graph model: nodes, links, primary parents, cycle breaking, tree layout, navigation.
// Run: node --test app/web-tests/graph-model.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { graphModel, navigate } from "../web/graph-model.mjs";

const t = (id, extra = {}) => ({ id, title: `Title ${id}`, archived: false, parent_id: null, agent_state: "idle", updated_at: "2026-01-01T00:00:00.000Z", cwd: null, ...extra });
const link = (from_id, to_id) => ({ from_id, to_id, kind: "fork", source: "local" });
const edgeSet = (m) => m.edges.map((e) => `${e.source}->${e.target}:${e.kind}${e.primary ? ":primary" : ""}`).sort();
const node = (m, id) => m.nodes.find((n) => n.id === id);
const parents = (m) => Object.fromEntries(m.nodes.map((n) => [n.id, n.parent]));

test("every active thread is a node, also a disconnected one; archived threads are not", () => {
  const m = graphModel([t("T-a"), t("T-b", { parent_id: "T-a" }), t("T-lone"), t("T-z", { archived: true })], []);
  assert.deepEqual(m.nodes.map((n) => n.id).sort(), ["T-a", "T-b", "T-lone"]);
});

test("Amp parent IDs and local links both become links", () => {
  const m = graphModel([t("T-a"), t("T-b", { parent_id: "T-a" }), t("T-c")], [link("T-a", "T-c")]);
  assert.deepEqual(edgeSet(m), ["T-a->T-b:amp:primary", "T-a->T-c:local:primary"]);
});

test("when both apply to the same pair, one link of kind both", () => {
  const m = graphModel([t("T-a"), t("T-d", { parent_id: "T-a" })], [link("T-a", "T-d"), link("T-a", "T-d")]);
  assert.deepEqual(edgeSet(m), ["T-a->T-d:both:primary"]);
});

test("links with a missing or archived endpoint and self links are excluded", () => {
  const threads = [t("T-a", { parent_id: "T-a" }), t("T-b", { parent_id: "T-gone" }), t("T-c", { parent_id: "T-z" }), t("T-z", { archived: true })];
  const m = graphModel(threads, [link("T-a", "T-z"), link("T-z", "T-a"), link("T-a", "T-missing"), link("T-a", "T-a")]);
  assert.deepEqual(edgeSet(m), []);
  assert.deepEqual(m.nodes.map((n) => n.id).sort(), ["T-a", "T-b", "T-c"]);
});

test("the Amp parent is the primary parent; a second local parent stays a secondary link", () => {
  const m = graphModel([t("T-a"), t("T-c"), t("T-d", { parent_id: "T-a" })], [link("T-c", "T-d")]);
  assert.equal(node(m, "T-d").parent, "T-a");
  assert.equal(node(m, "T-d").parentKind, "amp");
  assert.deepEqual(edgeSet(m), ["T-a->T-d:amp:primary", "T-c->T-d:local"]);
});

test("without an Amp parent, the local parent with the smallest ID is primary, in any input order", () => {
  const threads = [t("T-b"), t("T-a"), t("T-c")];
  const one = graphModel(threads, [link("T-b", "T-c"), link("T-a", "T-c")]);
  const two = graphModel([...threads].reverse(), [link("T-a", "T-c"), link("T-b", "T-c")]);
  assert.equal(node(one, "T-c").parent, "T-a");
  assert.equal(node(one, "T-c").parentKind, "local");
  assert.deepEqual(one, two);
});

test("an Amp cycle is broken deterministically: every node stays, all links stay", () => {
  const threads = [t("T-a", { parent_id: "T-c" }), t("T-b", { parent_id: "T-a" }), t("T-c", { parent_id: "T-b" }), t("T-x")];
  const m = graphModel(threads, []);
  const again = graphModel([...threads].reverse(), []);
  assert.deepEqual(m, again);
  assert.equal(m.nodes.length, 4);
  assert.equal(m.edges.length, 3);
  // T-a takes T-c, T-b takes T-a; T-c -> T-b would close the cycle, so T-c is a root.
  assert.deepEqual(parents(m), { "T-a": "T-c", "T-b": "T-a", "T-c": null, "T-x": null });
  assert.deepEqual(edgeSet(m), ["T-a->T-b:amp:primary", "T-b->T-c:amp", "T-c->T-a:amp:primary"]);
});

test("a rejected Amp parent falls back to a local parent when that makes no cycle", () => {
  const m = graphModel([t("T-a", { parent_id: "T-b" }), t("T-b", { parent_id: "T-a" }), t("T-r")], [link("T-r", "T-b")]);
  assert.deepEqual(parents(m), { "T-a": "T-b", "T-b": "T-r", "T-r": null });
});

test("layout: a tree, one row per card, children right of the parent and right after it", () => {
  const threads = [
    t("T-a", { updated_at: "2026-01-03T00:00:00.000Z" }),
    t("T-b", { parent_id: "T-a", updated_at: "2026-01-01T00:00:00.000Z" }),
    t("T-c", { parent_id: "T-a", updated_at: "2026-01-02T00:00:00.000Z" }),
    t("T-d", { parent_id: "T-c" }),
    t("T-r", { updated_at: "2026-01-04T00:00:00.000Z" }),
  ];
  const m = graphModel(threads, []);
  // Roots and siblings newest first; each subtree directly under its root.
  assert.deepEqual(m.order, ["T-r", "T-a", "T-c", "T-d", "T-b"]);
  assert.deepEqual(m.nodes.map((n) => [n.id, n.row, n.depth]).sort(), [
    ["T-a", 1, 0], ["T-b", 4, 1], ["T-c", 2, 1], ["T-d", 3, 2], ["T-r", 0, 0],
  ]);
  assert.deepEqual(m.roots, ["T-r", "T-a"]);
  assert.deepEqual(node(m, "T-a").children, ["T-c", "T-b"]);
});

test("cards carry the full title, the status, and the folder when it is known", () => {
  const long = "A very long thread title that is longer than any short graph label could ever be";
  const m = graphModel([t("T-a", { title: long, cwd: "/work/repo", agent_state: "working", waiting_on_input: true }), t("T-b", { title: "", agent_state: null })], []);
  assert.deepEqual(
    { title: node(m, "T-a").title, state: node(m, "T-a").state, waiting: node(m, "T-a").waiting, cwd: node(m, "T-a").cwd },
    { title: long, state: "working", waiting: true, cwd: "/work/repo" },
  );
  assert.deepEqual({ title: node(m, "T-b").title, state: node(m, "T-b").state, cwd: node(m, "T-b").cwd }, { title: "T-b", state: "unknown", cwd: null });
});

test("cards have no executor: the snapshot has no confirmed executor data", () => {
  const m = graphModel([t("T-a", { executorType: "runner", executor: "orb" })], []);
  assert.equal("executor" in node(m, "T-a"), false);
});

test("navigation: Left = primary parent, Right = first child, Up/Down = previous/next sibling", () => {
  const threads = [
    t("T-a", { updated_at: "2026-01-03T00:00:00.000Z" }),
    t("T-b", { parent_id: "T-a", updated_at: "2026-01-01T00:00:00.000Z" }),
    t("T-c", { parent_id: "T-a", updated_at: "2026-01-02T00:00:00.000Z" }),
    t("T-d", { parent_id: "T-c" }),
    t("T-r", { updated_at: "2026-01-04T00:00:00.000Z" }),
  ];
  const m = graphModel(threads, [link("T-r", "T-b")]);
  assert.equal(navigate(m, "T-d", "ArrowLeft"), "T-c");
  assert.equal(navigate(m, "T-a", "ArrowLeft"), null);
  assert.equal(navigate(m, "T-a", "ArrowRight"), "T-c");
  assert.equal(navigate(m, "T-b", "ArrowRight"), null);
  assert.equal(navigate(m, "T-c", "ArrowDown"), "T-b");
  assert.equal(navigate(m, "T-b", "ArrowDown"), null);
  assert.equal(navigate(m, "T-b", "ArrowUp"), "T-c");
  assert.equal(navigate(m, "T-c", "ArrowUp"), null);
  // Roots are siblings of each other.
  assert.equal(navigate(m, "T-r", "ArrowDown"), "T-a");
  assert.equal(navigate(m, "T-a", "ArrowUp"), "T-r");
  // A secondary link (T-r -> T-b) does not change the navigation.
  assert.equal(navigate(m, "T-b", "ArrowLeft"), "T-a");
  assert.equal(navigate(m, "T-x", "ArrowLeft"), null);
  assert.equal(navigate(m, "T-a", "Enter"), null);
});

test("zoom: starts at 100%, steps by 10%, clamps to 50–200%, resets to 100%", async () => {
  const { ZOOM, zoomStep, zoomClamp } = await import("../web/graph-model.mjs");
  assert.deepEqual(ZOOM, { min: 50, max: 200, step: 10, reset: 100 });
  assert.equal(zoomStep(100, 1), 110);
  assert.equal(zoomStep(100, -1), 90);
  assert.equal(zoomStep(200, 1), 200);
  assert.equal(zoomStep(50, -1), 50);
  assert.equal(zoomStep(55, -1), 50, "an odd value snaps to the step grid");
  assert.equal(zoomStep(55, 1), 60);
  assert.equal(zoomClamp(10), 50);
  assert.equal(zoomClamp(999), 200);
  assert.equal(zoomClamp(Number.NaN), 100);
  let z = ZOOM.reset;
  for (let i = 0; i < 20; i += 1) z = zoomStep(z, 1);
  assert.equal(z, 200);
  for (let i = 0; i < 20; i += 1) z = zoomStep(z, -1);
  assert.equal(z, 50);
});

test("wheel: only Cmd+wheel zooms; small deltas add up to one step; plain wheel scrolls", async () => {
  const { wheelZoom } = await import("../web/graph-model.mjs");
  const wheel = (deltaY, extra = {}) => ({ deltaY, metaKey: true, ctrlKey: false, altKey: false, shiftKey: false, ...extra });
  assert.equal(wheelZoom(0, wheel(-10, { metaKey: false })), null, "no Cmd: normal scroll");
  assert.equal(wheelZoom(0, wheel(-60, { metaKey: false, ctrlKey: true })), null, "Ctrl alone does not zoom");
  assert.equal(wheelZoom(0, wheel(-60, { altKey: true })), null, "Cmd+Option is not the zoom");
  assert.deepEqual(wheelZoom(0, wheel(-60)), { acc: 0, dir: 1 }, "wheel up zooms in");
  assert.deepEqual(wheelZoom(0, wheel(60)), { acc: 0, dir: -1 }, "wheel down zooms out");
  let r = wheelZoom(0, wheel(-15));
  assert.deepEqual(r, { acc: -15, dir: 0 });
  r = wheelZoom(r.acc, wheel(-15));
  r = wheelZoom(r.acc, wheel(-15));
  assert.deepEqual(r, { acc: 0, dir: 1 }, "three small trackpad deltas make one step");
  assert.deepEqual(wheelZoom(-30, wheel(20)), { acc: 20, dir: 0 }, "a change of direction starts again");
});

test("pointer anchoring: the content point under the pointer stays under the pointer", async () => {
  const { anchorScroll } = await import("../web/graph-model.mjs");
  // Pointer at (100, 50) in the viewport, scrolled to (200, 300), 100% -> 150%.
  const s = anchorScroll({ left: 200, top: 300 }, { x: 100, y: 50 }, 100, 150);
  // Content point (300, 350) at 100% is (450, 525) at 150%: minus the pointer offset.
  assert.deepEqual(s, { left: 350, top: 475 });
  const back = anchorScroll(s, { x: 100, y: 50 }, 150, 100);
  assert.deepEqual(back, { left: 200, top: 300 }, "zoom out returns to the same place");
  assert.deepEqual(anchorScroll({ left: 0, top: 0 }, { x: 10, y: 10 }, 100, 50), { left: 0, top: 0 }, "never negative");
  assert.deepEqual(anchorScroll({ left: 0, top: 0 }, { x: 0, y: 0 }, 100, 200), { left: 0, top: 0 });
});
