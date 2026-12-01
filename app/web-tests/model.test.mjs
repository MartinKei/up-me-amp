// Frontend view model at the module boundary that app.js imports.
// Run: node --test app/web-tests/model.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  buildTree, archivedThreads, archiveToast, prunePendingArchive, threadUrl, withPendingArchive,
} from "../web/model.mjs";

const t = (id, extra = {}) => ({ id, title: `Title ${id}`, archived: false, parent_id: null, updated_at: "2026-01-01T00:00:00.000Z", ...extra });

test("tree nests children under their Amp parent and excludes archived threads", () => {
  const threads = [t("T-a"), t("T-b", { parent_id: "T-a" }), t("T-c", { parent_id: "T-b" }), t("T-z", { archived: true })];
  const roots = buildTree(threads, []);
  assert.deepEqual(roots.map((n) => n.thread.id), ["T-a"]);
  assert.deepEqual(roots[0].children.map((n) => n.thread.id), ["T-b"]);
  assert.deepEqual(roots[0].children[0].children.map((n) => n.thread.id), ["T-c"]);
});

test("a child whose parent is archived or unknown becomes a root", () => {
  const threads = [t("T-p", { archived: true }), t("T-b", { parent_id: "T-p" }), t("T-c", { parent_id: "T-gone" })];
  assert.deepEqual(buildTree(threads, []).map((n) => n.thread.id).sort(), ["T-b", "T-c"]);
});

test("local links nest a child when Amp has no parent", () => {
  const threads = [t("T-a"), t("T-f")];
  const roots = buildTree(threads, [{ from_id: "T-a", to_id: "T-f", kind: "fork", source: "local" }]);
  assert.deepEqual(roots.map((n) => n.thread.id), ["T-a"]);
  assert.deepEqual(roots[0].children.map((n) => n.thread.id), ["T-f"]);
});

test("a parent cycle does not loop or drop threads", () => {
  const threads = [t("T-a", { parent_id: "T-b" }), t("T-b", { parent_id: "T-a" })];
  const roots = buildTree(threads, []);
  const all = [];
  const walk = (n) => { all.push(n.thread.id); n.children.forEach(walk); };
  roots.forEach(walk);
  assert.deepEqual(all.sort(), ["T-a", "T-b"]);
});

test("archive view lists only archived threads, newest first", () => {
  const threads = [t("T-a"), t("T-old", { archived: true, updated_at: "2026-01-01T00:00:00.000Z" }), t("T-new", { archived: true, updated_at: "2026-02-01T00:00:00.000Z" })];
  assert.deepEqual(archivedThreads(threads).map((x) => x.id), ["T-new", "T-old"]);
});

test("thread URL is exact", () => {
  assert.equal(threadUrl("T-00000000-0000-0000-0000-0000000000f1"), "https://ampcode.com/threads/T-00000000-0000-0000-0000-0000000000f1");
});

test("an archive result hides the thread before the sync writes it to the cache", () => {
  const threads = [t("a"), t("b", { archived: true })];
  const pending = new Map([["a", true], ["b", false]]);
  const shown = withPendingArchive(threads, pending);
  assert.deepEqual(shown.map((x) => x.archived), [true, false]);
  assert.equal(threads[0].archived, false, "the cached threads stay unchanged");
  assert.equal(withPendingArchive(threads, new Map()), threads);
});

test("a pending archive result goes when the cache agrees or the thread is gone", () => {
  const pending = new Map([["a", true], ["b", true], ["gone", true]]);
  const left = prunePendingArchive([t("a", { archived: true }), t("b")], pending);
  assert.deepEqual([...left], [["b", true]]);
});

test("the archive toast names the thread and the view it went to", () => {
  assert.equal(archiveToast(t("a"), true), "Archived “Title a”. It is now in the Archive view.");
  assert.equal(archiveToast(t("a", { title: "" }), false), "Unarchived “a”. It is back in the Threads view.");
});
