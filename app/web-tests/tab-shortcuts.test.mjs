// Tab buttons show their configured view shortcut: title tooltip and aria-keyshortcuts.
// Run: node --test app/web-tests/tab-shortcuts.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { ariaShortcut, defaultSettings, resetShortcut, resetShortcuts, setShortcut, tabShortcuts } from "../web/settings.mjs";

const web = (f) => readFileSync(new URL(`../web/${f}`, import.meta.url), "utf8");

test("initial: Threads (F1), Graph (F2), Archive (F3) with matching aria-keyshortcuts", () => {
  assert.deepEqual(tabShortcuts(defaultSettings()), {
    tree: { title: "Threads (F1)", keys: "F1" },
    graph: { title: "Graph (F2)", keys: "F2" },
    archive: { title: "Archive (F3)", keys: "F3" },
  });
});

test("changed, swapped, and reset shortcuts update the titles and the keys", () => {
  let s = setShortcut(defaultSettings(), "view-graph", "Meta+Digit2").settings;
  assert.deepEqual(tabShortcuts(s).graph, { title: "Graph (⌘2)", keys: "Meta+2" });
  s = setShortcut(s, "view-archive", "Ctrl+Alt+Shift+KeyA").settings;
  assert.deepEqual(tabShortcuts(s).archive, { title: "Archive (⌃⌥⇧A)", keys: "Control+Alt+Shift+A" });
  s = setShortcut(s, "view-tree", "F2").settings;
  assert.deepEqual(tabShortcuts(s).tree, { title: "Threads (F2)", keys: "F2" });
  assert.deepEqual(tabShortcuts(resetShortcut(s, "view-graph")).graph, { title: "Graph (F2)", keys: "F2" });
  assert.deepEqual(tabShortcuts(resetShortcut(s, "view-graph")).tree, { title: "Threads (F1)", keys: "F1" }, "a clash with the reset default resets too");
  assert.deepEqual(tabShortcuts(resetShortcuts(s)), tabShortcuts(defaultSettings()));
});

test("aria-keyshortcuts uses the ARIA key names", () => {
  assert.equal(ariaShortcut("Meta+Alt+KeyO"), "Meta+Alt+O");
  assert.equal(ariaShortcut("Ctrl+Digit1"), "Control+1");
  assert.equal(ariaShortcut("Meta+Comma"), "Meta+,");
  assert.equal(ariaShortcut("F3"), "F3");
  assert.equal(ariaShortcut(""), "");
});

test("app.js applies the tab shortcuts on load and on every settings save; labels stay", () => {
  const app = web("app.js");
  assert.match(app, /function applyTabShortcuts\(\)/);
  assert.match(app, /tab\.title = info\.title;/);
  assert.match(app, /tab\.setAttribute\("aria-keyshortcuts", info\.keys\)/);
  // saveSettings is the one path of a rebind and a reset.
  assert.match(app, /function saveSettings\(next\) \{\s*settings = next;\s*applyTabShortcuts\(\);/);
  assert.match(app, /^applyTabShortcuts\(\);$/m);
  assert.doesNotMatch(app, /tab\.textContent =/);
  const html = web("index.html");
  for (const [view, text] of [["tree", "Threads"], ["graph", "Graph"], ["archive", "Archive"]]) {
    assert.match(html, new RegExp(`data-view="${view}"[^>]*>${text}</button>`), text);
  }
});
