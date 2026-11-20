// Page Up / Page Down: the first or the last visible row or card, in displayed order.
// Run: node --test app/web-tests/page-keys.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { keyAction } from "../web/model.mjs";
import { graphModel, navigate } from "../web/graph-model.mjs";

const web = (f) => readFileSync(new URL(`../web/${f}`, import.meta.url), "utf8");
const key = (k, extra = {}) => ({ key: k, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...extra });

test("table: plain Page Up / Page Down on a row go to the first / last row", () => {
  assert.equal(keyAction(key("PageUp"), { focus: "row" }), "first-row");
  assert.equal(keyAction(key("PageDown"), { focus: "row" }), "last-row");
});

test("table: modifiers, text fields, buttons, and other focus keep the default Page keys", () => {
  for (const mod of ["metaKey", "ctrlKey", "altKey", "shiftKey"]) {
    assert.equal(keyAction(key("PageUp", { [mod]: true }), { focus: "row" }), null, mod);
    assert.equal(keyAction(key("PageDown", { [mod]: true }), { focus: "row" }), null, mod);
  }
  for (const focus of ["editable", "button", "other"]) {
    assert.equal(keyAction(key("PageUp"), { focus }), null, focus);
    assert.equal(keyAction(key("PageDown"), { focus }), null, focus);
  }
  // A graph card handles its Page keys itself (graph.mjs), like its arrows.
  assert.equal(keyAction(key("PageDown"), { focus: "node" }), null);
});

test("graph: Page Up / Page Down go to the first / last card in displayed order", () => {
  const t = (id, extra = {}) => ({ id, title: id, archived: false, parent_id: null, agent_state: "idle", updated_at: "2026-01-01T00:00:00.000Z", ...extra });
  const m = graphModel([
    t("T-a", { updated_at: "2026-01-03T00:00:00.000Z" }),
    t("T-b", { parent_id: "T-a" }),
    t("T-r", { updated_at: "2026-01-02T00:00:00.000Z" }),
    t("T-z", { archived: true }),
  ], []);
  assert.deepEqual(m.order, ["T-a", "T-b", "T-r"]);
  for (const from of m.order) {
    assert.equal(navigate(m, from, "PageUp"), "T-a", from);
    assert.equal(navigate(m, from, "PageDown"), "T-r", from);
  }
  assert.equal(navigate(graphModel([], []), "T-a", "PageDown"), null, "empty graph");
});

test("wiring: the table uses the selection path and scrolls; the graph card handles the Page keys", () => {
  const app = web("app.js");
  assert.match(app, /action === "first-row"\) moveTo\(0\)/);
  assert.match(app, /action === "last-row"\) moveTo\(currentRows\.length - 1\)/);
  assert.match(app, /function moveTo\(index\) \{\s*if \(!currentRows\.length\) return;/);
  // Scrolling is tested in a real WKWebView: bash tests/table-scroll-live.sh
  assert.match(app, /r\.focus\(\{ preventScroll: true \}\);\s*revealRow\(r\);/);
  const graph = web("graph.mjs");
  assert.match(graph, /const ARROWS = new Set\(\["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "PageUp", "PageDown"\]\);/);
  assert.match(graph, /cards\.get\(id\)\?\.scrollIntoView\(\{ block: "nearest", inline: "nearest" \}\)/);
});
