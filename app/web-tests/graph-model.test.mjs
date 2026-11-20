// Graph model: which nodes and links the Graph tab shows, and their layout.
// Run: node --test app/web-tests/graph-model.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { graphModel } from "../web/graph-model.mjs";

const t = (id, extra = {}) => ({ id, title: `Title ${id}`, archived: false, parent_id: null, agent_state: "idle", updated_at: "2026-01-01T00:00:00.000Z", ...extra });
const link = (from_id, to_id) => ({ from_id, to_id, kind: "fork", source: "local" });
const edgeSet = (m) => m.edges.map((e) => `${e.source}->${e.target}:${e.kind}`).sort();

test("every active thread is a node, also a disconnected one; archived threads are not", () => {
  const m = graphModel([t("T-a"), t("T-b", { parent_id: "T-a" }), t("T-lone"), t("T-z", { archived: true })], []);
  assert.deepEqual(m.nodes.map((n) => n.id).sort(), ["T-a", "T-b", "T-lone"]);
});

test("Amp parent IDs and local links both become links", () => {
  const m = graphModel([t("T-a"), t("T-b", { parent_id: "T-a" }), t("T-c")], [link("T-a", "T-c")]);
  assert.deepEqual(edgeSet(m), ["T-a->T-b:amp", "T-a->T-c:local"]);
});

test("when both apply to the same pair, one link of kind both", () => {
  const m = graphModel([t("T-a"), t("T-d", { parent_id: "T-a" })], [link("T-a", "T-d")]);
  assert.deepEqual(edgeSet(m), ["T-a->T-d:both"]);
});

test("kind both stays both when more local links repeat the Amp pair", () => {
  const m = graphModel([t("T-a"), t("T-d", { parent_id: "T-a" })], [link("T-a", "T-d"), link("T-a", "T-d"), link("T-a", "T-d")]);
  assert.deepEqual(edgeSet(m), ["T-a->T-d:both"]);
});

test("when both apply to different parents, both links are kept", () => {
  const m = graphModel([t("T-a"), t("T-c"), t("T-d", { parent_id: "T-a" })], [link("T-c", "T-d")]);
  assert.deepEqual(edgeSet(m), ["T-a->T-d:amp", "T-c->T-d:local"]);
});

test("links with a missing or archived endpoint are excluded", () => {
  const threads = [t("T-a"), t("T-b", { parent_id: "T-gone" }), t("T-c", { parent_id: "T-z" }), t("T-z", { archived: true })];
  const links = [link("T-a", "T-z"), link("T-z", "T-a"), link("T-a", "T-missing"), link("T-missing", "T-a")];
  const m = graphModel(threads, links);
  assert.deepEqual(edgeSet(m), []);
  assert.deepEqual(m.nodes.map((n) => n.id).sort(), ["T-a", "T-b", "T-c"]);
});

test("self links and duplicate local links do not add links", () => {
  const m = graphModel([t("T-a", { parent_id: "T-a" }), t("T-b")], [link("T-a", "T-a"), link("T-a", "T-b"), link("T-a", "T-b")]);
  assert.deepEqual(edgeSet(m), ["T-a->T-b:local"]);
});

test("layout gives every node a finite, distinct position, also in a cycle", () => {
  const threads = [t("T-a", { parent_id: "T-c" }), t("T-b", { parent_id: "T-a" }), t("T-c", { parent_id: "T-b" }), t("T-x"), t("T-y")];
  const m = graphModel(threads, []);
  assert.equal(m.nodes.length, 5);
  for (const n of m.nodes) assert.ok(Number.isFinite(n.x) && Number.isFinite(n.y), n.id);
  assert.equal(new Set(m.nodes.map((n) => `${n.x},${n.y}`)).size, 5);
});

test("a child is placed right of its parent", () => {
  const m = graphModel([t("T-a"), t("T-b", { parent_id: "T-a" })], []);
  const pos = Object.fromEntries(m.nodes.map((n) => [n.id, n]));
  assert.ok(pos["T-b"].x > pos["T-a"].x);
});
