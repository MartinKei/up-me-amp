// View activation and focus: first row or card on activation, cold-open focus that never
// steals, selection kept on refresh with a sensible fallback, view keys F1/F2/F3 in Settings.
// Run: node --test app/web-tests/focus.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fallbackSelection, initialFocusAllowed } from "../web/model.mjs";
import { ACTIONS, defaultSettings, formatShortcut, loadSettings, setShortcut, shortcutAction, shortcutFromEvent } from "../web/settings.mjs";

const web = (f) => readFileSync(new URL(`../web/${f}`, import.meta.url), "utf8");
const key = (code, extra = {}) => ({ code, key: "", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...extra });

test("refresh: the selection stays while its row is visible", () => {
  assert.equal(fallbackSelection("b", ["a", "b", "c"], ["c", "a", "b"]), "b");
});

test("refresh: an invalidated selection falls back to the row at the same position", () => {
  assert.equal(fallbackSelection("b", ["a", "b", "c"], ["a", "c"]), "c");
  assert.equal(fallbackSelection("c", ["a", "b", "c"], ["a", "b"]), "b", "the last row falls back to the new last row");
  assert.equal(fallbackSelection("x", [], ["a", "b"]), "a", "unknown position: the first row");
  assert.equal(fallbackSelection(null, ["a"], ["a", "b"]), "a", "no selection: the first row");
  assert.equal(fallbackSelection("a", ["a"], []), null, "empty view: no selection");
});

test("cold open: focus goes to the first row only when nobody has the focus yet", () => {
  assert.equal(initialFocusAllowed({ active: "body", dialogOpen: false, view: "tree" }), true);
  assert.equal(initialFocusAllowed({ active: "none", dialogOpen: false, view: "tree" }), true);
  assert.equal(initialFocusAllowed({ active: "editable", dialogOpen: false, view: "tree" }), false, "Search is in use");
  assert.equal(initialFocusAllowed({ active: "button", dialogOpen: false, view: "tree" }), false, "a button has the focus");
  assert.equal(initialFocusAllowed({ active: "body", dialogOpen: true, view: "tree" }), false, "a dialog is open");
  assert.equal(initialFocusAllowed({ active: "body", dialogOpen: false, view: "settings" }), false, "Settings is open");
});

test("Settings: view shortcuts F1/F2/F3 in the tab order, after the thread actions", () => {
  const ids = ACTIONS.map((a) => a.id);
  assert.deepEqual(ids.slice(-3), ["view-tree", "view-graph", "view-archive"]);
  assert.deepEqual(ACTIONS.slice(-3).map((a) => a.label), ["Show Threads", "Show Graph", "Show Archive"]);
  const s = defaultSettings().shortcuts;
  assert.deepEqual([s["view-tree"], s["view-graph"], s["view-archive"]], ["F1", "F2", "F3"]);
  assert.equal(formatShortcut("F2"), "F2");
});

test("exact keys: plain F1/F2/F3 only; a modifier makes another combination", () => {
  const s = defaultSettings();
  assert.equal(shortcutFromEvent(key("F1")), "F1");
  assert.equal(shortcutAction(key("F1"), s, "row"), "view-tree");
  assert.equal(shortcutAction(key("F2"), s, "node"), "view-graph");
  assert.equal(shortcutAction(key("F3"), s, "other"), "view-archive");
  for (const mod of ["metaKey", "ctrlKey", "altKey", "shiftKey"]) {
    assert.equal(shortcutAction(key("F1", { [mod]: true }), s, "row"), null, mod);
  }
  assert.equal(shortcutAction(key("F4"), s, "row"), null);
  assert.equal(shortcutAction(key("Digit1", { metaKey: true }), s, "row"), null, "Cmd+1 is not a default");
});

test("the recorder: plain F1–F3 only for views; thread actions still need Cmd or Ctrl", () => {
  const s = defaultSettings();
  assert.deepEqual(setShortcut(s, "fork", "F1"), { ok: false, reason: "F1 cannot be used: a shortcut needs Cmd or Ctrl" });
  assert.deepEqual(setShortcut(s, "open", "F4"), { ok: false, reason: "F4 cannot be used: a shortcut needs Cmd or Ctrl" });
  assert.deepEqual(setShortcut(s, "view-graph", "F4"), { ok: false, reason: "F4 cannot be used: a view shortcut needs Cmd or Ctrl, or is F1, F2, or F3" });
  assert.deepEqual(setShortcut(s, "view-graph", "KeyG"), { ok: false, reason: "G cannot be used: a view shortcut needs Cmd or Ctrl, or is F1, F2, or F3" });
  assert.deepEqual(setShortcut(s, "view-graph", "F1"), { ok: false, reason: "F1 is already used by Show Threads" });
  assert.deepEqual(setShortcut(s, "view-graph", "Meta+KeyC"), { ok: false, reason: "⌘C cannot be used: used for text editing" });
  assert.deepEqual(setShortcut(s, "view-graph", "Meta+Alt+KeyU"), { ok: false, reason: "⌘⌥U cannot be used: Cmd+Option+U is reserved to show the window from anywhere" });
  assert.equal(setShortcut(s, "view-graph", "Meta+Digit2").ok, true, "a view can take Cmd+2");
  // Swap: free F3 first, then Graph can take it.
  const freed = setShortcut(s, "view-archive", "Meta+Digit3").settings;
  assert.equal(setShortcut(freed, "view-graph", "F3").ok, true);
});

test("view shortcuts conflict with the thread actions both ways; stored clashes reset", () => {
  const s = defaultSettings();
  assert.deepEqual(setShortcut(s, "view-graph", "Meta+Alt+KeyO"), { ok: false, reason: "⌘⌥O is already used by Open in Amp" });
  const moved = setShortcut(s, "view-archive", "Meta+Digit3").settings;
  assert.deepEqual(setShortcut(moved, "fork", "Meta+Digit3"), { ok: false, reason: "⌘3 is already used by Show Archive" });
  const stored = loadSettings(JSON.stringify({ shortcuts: { "view-tree": "Meta+Alt+KeyF", fork: "F2" } }));
  assert.equal(stored.shortcuts["view-tree"], "F1", "a clash with Fork resets the view");
  assert.equal(stored.shortcuts.fork, "Meta+Alt+KeyF", "a stored plain F2 for Fork is invalid");
  // Settings from before this change (no view shortcuts) get the defaults.
  assert.equal(loadSettings(JSON.stringify({ shortcuts: { open: "Meta+Alt+KeyP" } })).shortcuts["view-archive"], "F3");
});

test("view shortcuts work everywhere, also in Search; thread actions stay off in text fields", () => {
  const s = defaultSettings();
  assert.equal(shortcutAction(key("F1"), s, "editable"), "view-tree");
  assert.equal(shortcutAction(key("KeyO", { metaKey: true, altKey: true }), s, "editable"), null);
});

test("no global registration: the only global hotkey is Cmd+Option+U; F1–F3 stay in the DOM", () => {
  const lib = readFileSync(new URL("../src/lib.rs", import.meta.url), "utf8");
  assert.equal((lib.match(/HotKey::new\(/g) ?? []).length, 1);
  assert.match(lib, /HotKey::new\(Some\(Modifiers::SUPER \| Modifiers::ALT\), Code::KeyU\)/);
  assert.equal((lib.match(/\.register\(/g) ?? []).length, 1);
  assert.doesNotMatch(lib, /Code::F[0-9]/);
  const cargo = readFileSync(new URL("../Cargo.toml", import.meta.url), "utf8");
  assert.doesNotMatch(cargo, /global-shortcut/);
  const app = web("app.js");
  assert.match(app, /document\.addEventListener\("keydown"/);
  assert.doesNotMatch(app, /globalShortcut|global_shortcut|register\(/);
});

test("app.js: one activation path for click, tab keys, and shortcuts; the Graph focus waits for the mount", () => {
  const app = web("app.js");
  assert.match(app, /function activateView\(view\)/);
  assert.match(app, /tab\.addEventListener\("click", \(\) => activateView\(tab\.dataset\.view\)\)/);
  assert.match(app, /configured\?\.startsWith\("view-"\)\) \{\s*e\.preventDefault\(\);\s*return activateView\(configured\.slice\(5\)\);/);
  assert.match(app, /Promise\.resolve\(graph\.render\(\)\)\.then\(/);
  assert.match(app, /initialFocusAllowed\(/);
  assert.match(app, /fallbackSelection\(/);
});

test("cold open: any interaction before the first rows ends the automatic first-row focus", () => {
  const app = web("app.js");
  assert.match(app, /for \(const type of \["focusin", "pointerdown", "keydown"\]\) \{\s*document\.addEventListener\(type, \(\) => \{ state\.initialFocusDone = true; \}, \{ capture: true, once: true \}\);/);
  // The first-row focus marks itself done before it focuses, so its own focusin is harmless.
  assert.match(app, /state\.initialFocusDone = true;\s*focusFirstVisible\(\);/);
});

test("Sync keeps its focus during a sync: aria-disabled and a click guard, not disabled", () => {
  const app = web("app.js");
  assert.doesNotMatch(app, /\$\("sync"\)\.disabled = /);
  assert.match(app, /\$\("sync"\)\.setAttribute\("aria-disabled", String\(syncing\)\)/);
  assert.match(app, /if \(\$\("sync"\)\.getAttribute\("aria-disabled"\) === "true"\) return;/);
  assert.match(web("shell.css"), /button\[aria-disabled="true"\]/);
});
