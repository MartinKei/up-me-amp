// Threads/Archive table, row actions, keys, and the owner default (pure model).
// Run: node --test app/web-tests/table.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { dotClass, folderName, initialOwner, keyAction, menuItems, threadRows } from "../web/model.mjs";

const t = (id, updated_at, extra = {}) => ({
  id, title: `Title ${id}`, archived: false, parent_id: null, agent_state: "idle",
  cwd: `/work/${id}`, updated_at, ...extra,
});

// ---- Table rows ----
test("Threads rows: newest roots first, each child right after its parent, depth for indentation", () => {
  const threads = [
    t("old", "2026-01-01"), t("new", "2026-01-05"),
    t("c1", "2026-01-02", { parent_id: "new" }), t("c2", "2026-01-04", { parent_id: "new" }),
    t("gc", "2026-01-03", { parent_id: "c2" }), t("z", "2026-01-09", { archived: true }),
  ];
  const rows = threadRows(threads, [], "tree", "");
  assert.deepEqual(rows.map((r) => `${r.thread.id}@${r.depth}`), ["new@0", "c2@1", "gc@2", "c1@1", "old@0"]);
});

test("Archive rows use the same hierarchy and order among archived threads only", () => {
  const threads = [
    t("a", "2026-01-01"), t("p", "2026-01-03", { archived: true }),
    t("k", "2026-01-02", { archived: true, parent_id: "p" }), t("q", "2026-01-04", { archived: true }),
  ];
  const rows = threadRows(threads, [], "archive", "");
  assert.deepEqual(rows.map((r) => `${r.thread.id}@${r.depth}`), ["q@0", "p@0", "k@1"]);
});

test("the filter keeps matching rows with their ancestors", () => {
  const threads = [t("p", "2026-01-02"), t("k", "2026-01-01", { parent_id: "p", title: "needle" }), t("o", "2026-01-03")];
  assert.deepEqual(threadRows(threads, [], "tree", "needle").map((r) => r.thread.id), ["p", "k"]);
});

test("an archived thread has the grey archive dot, whatever its agent state", () => {
  assert.equal(dotClass(t("a", "x", { archived: true, agent_state: "idle" })), "dot state-archived");
  assert.equal(dotClass(t("b", "x", { agent_state: "running_tools" })), "dot state-running_tools");
  assert.equal(dotClass(t("c", "x", { agent_state: null })), "dot state-unknown");
});

test("the folder column shows the last folder name; no folder shows a dash", () => {
  assert.equal(folderName("/work/repo/sub/"), "sub");
  assert.equal(folderName(null), "—");
});

// ---- Row actions (context menu, More button) ----
const ids = (items) => items.map((i) => `${i.id}:${i.enabled ? "on" : "off"}`);

test("an active idle thread with a folder: all actions available", () => {
  const items = menuItems(t("a", "x"), { busy: false });
  assert.deepEqual(ids(items), ["open:on", "fork:on", "spawn:on", "archive:on", "terminal:on"]);
  assert.equal(items.find((i) => i.id === "archive").label, "Archive");
});

test("Spawn needs an idle thread and says why", () => {
  const spawn = menuItems(t("a", "x", { agent_state: "running_tools" }), { busy: false }).find((i) => i.id === "spawn");
  assert.equal(spawn.enabled, false);
  assert.match(spawn.reason, /idle/);
  assert.match(spawn.reason, /running_tools/);
});

test("an archived thread: Unarchive, and Fork/Spawn disabled (never auto-unarchive)", () => {
  const items = menuItems(t("a", "x", { archived: true }), { busy: false });
  assert.equal(items.find((i) => i.id === "archive").label, "Unarchive");
  for (const id of ["fork", "spawn"]) {
    const item = items.find((i) => i.id === id);
    assert.equal(item.enabled, false, id);
    assert.match(item.reason, /Unarchive the thread first/, id);
  }
  assert.equal(items.find((i) => i.id === "open").enabled, true);
});

test("no local folder disables Open terminal with a reason; busy disables everything", () => {
  const term = menuItems(t("a", "x", { cwd: null }), { busy: false }).find((i) => i.id === "terminal");
  assert.equal(term.enabled, false);
  assert.match(term.reason, /no local folder/);
  for (const item of menuItems(t("a", "x"), { busy: true })) {
    assert.equal(item.enabled, false, item.id);
    assert.match(item.reason, /Another action is running/);
  }
});

// ---- Keys ----
const ev = (key, extra = {}) => ({ key, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...extra });
const ctx = (focus) => ({ focus }); // focus: "row" | "editable" | "button" | "other"

test("rows: Up/Down navigate, Enter opens in Amp, Shift+F10 or the menu key opens the menu", () => {
  assert.equal(keyAction(ev("ArrowDown"), ctx("row")), "next-row");
  assert.equal(keyAction(ev("ArrowUp"), ctx("row")), "previous-row");
  assert.equal(keyAction(ev("Enter"), ctx("row")), "open");
  assert.equal(keyAction(ev("F10", { shiftKey: true }), ctx("row")), "menu");
  assert.equal(keyAction(ev("ContextMenu"), ctx("row")), "menu");
});

test("Cmd+F focuses the search everywhere; Escape closes", () => {
  for (const f of ["row", "editable", "button", "other"]) {
    assert.equal(keyAction(ev("f", { metaKey: true }), ctx(f)), "focus-search", f);
  }
  assert.equal(keyAction(ev("Escape"), ctx("row")), "escape");
});

test("editable fields keep their standard shortcuts and keys", () => {
  for (const e of [ev("a", { metaKey: true }), ev("c", { metaKey: true }), ev("v", { metaKey: true }), ev("z", { metaKey: true }), ev("ArrowUp"), ev("ArrowDown"), ev("Enter"), ev("/")]) {
    assert.equal(keyAction(e, ctx("editable")), null, `${e.metaKey ? "Cmd+" : ""}${e.key}`);
  }
});

test("Enter on a button is the button's own action, not Open in Amp", () => {
  assert.equal(keyAction(ev("Enter"), ctx("button")), null);
  assert.equal(keyAction(ev("ArrowDown"), ctx("button")), null);
});

// ---- Owner default ----
test("Mine is the default on first run; an explicit All is kept", () => {
  assert.equal(initialOwner(null), "mine");
  assert.equal(initialOwner(undefined), "mine");
  assert.equal(initialOwner("garbage"), "mine");
  assert.equal(initialOwner("all"), "all");
  assert.equal(initialOwner("mine"), "mine");
});
