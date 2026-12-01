// Settings: theme, preferred executor, configurable shortcuts (pure model).
// Run: node --test app/web-tests/settings.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import {
  defaultSettings, formatShortcut, loadSettings, resetShortcut, resetShortcuts, resolveTheme,
  setShortcut, shortcutAction, shortcutFromEvent,
} from "../web/settings.mjs";

const ev = (code, mods = {}) => ({ code, key: "x", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...mods });

test("defaults: System theme, Orb preferred, the suggested shortcuts", () => {
  const d = defaultSettings();
  assert.equal(d.theme, "system");
  assert.equal(d.executor, "orb");
  assert.deepEqual(d.shortcuts, {
    open: "Meta+Alt+KeyO", fork: "Meta+Alt+KeyF", spawn: "Meta+Alt+KeyS",
    archive: "Meta+Alt+KeyA", terminal: "Meta+Alt+KeyT", menu: "Ctrl+KeyB", search: "Meta+KeyF",
    "view-tree": "F1", "view-graph": "F2", "view-archive": "F3",
  });
});

test("stored settings are validated; anything invalid falls back to the default", () => {
  assert.deepEqual(loadSettings(null), defaultSettings());
  assert.deepEqual(loadSettings("not json"), defaultSettings());
  const s = loadSettings(JSON.stringify({ theme: "light", executor: "runner", shortcuts: { open: "Meta+Alt+KeyP", fork: 7, nope: "Meta+KeyX" } }));
  assert.equal(s.theme, "light");
  assert.equal(s.executor, "runner");
  assert.equal(s.shortcuts.open, "Meta+Alt+KeyP");
  assert.equal(s.shortcuts.fork, "Meta+Alt+KeyF", "a wrong type keeps the default");
  assert.equal(s.shortcuts.nope, undefined, "unknown actions are dropped");
  assert.equal(loadSettings(JSON.stringify({ theme: "blue", executor: "rocket" })).theme, "system");
  assert.equal(loadSettings(JSON.stringify({ executor: "rocket" })).executor, "orb");
  // A stored set with a conflict (two actions on one key) keeps the defaults for both.
  const clash = loadSettings(JSON.stringify({ shortcuts: { open: "Meta+Alt+KeyF" } }));
  assert.equal(clash.shortcuts.open, "Meta+Alt+KeyO");
});

test("a shortcut is recorded by the physical key (Option changes the typed character)", () => {
  assert.equal(shortcutFromEvent(ev("KeyO", { metaKey: true, altKey: true, key: "ø" })), "Meta+Alt+KeyO");
  assert.equal(shortcutFromEvent(ev("KeyF", { metaKey: true })), "Meta+KeyF");
  assert.equal(shortcutFromEvent(ev("KeyK", { ctrlKey: true, shiftKey: true })), "Ctrl+Shift+KeyK");
  assert.equal(shortcutFromEvent(ev("AltLeft", { altKey: true })), null, "a modifier alone is no shortcut");
  assert.equal(formatShortcut("Meta+Alt+KeyO"), "⌘⌥O");
  assert.equal(formatShortcut("Ctrl+Shift+Digit1"), "⌃⇧1");
});

test("conflicts are rejected and the old shortcut stays", () => {
  const d = defaultSettings();
  const dup = setShortcut(d, "open", "Meta+Alt+KeyF");
  assert.equal(dup.ok, false);
  assert.match(dup.reason, /Fork/);
  for (const [combo, why] of [
    ["Meta+Alt+KeyU", /show the window/],
    ["Meta+KeyC", /text editing/],
    ["Meta+KeyV", /text editing/],
    ["Meta+KeyQ", /reserved/],
    ["Alt+KeyO", /Cmd or Ctrl/],
    ["KeyO", /Cmd or Ctrl/],
  ]) {
    const r = setShortcut(d, "open", combo);
    assert.equal(r.ok, false, combo);
    assert.match(r.reason, why, combo);
  }
  assert.equal(d.shortcuts.open, "Meta+Alt+KeyO", "the input object is not changed");
  const ok = setShortcut(d, "open", "Meta+Alt+KeyP");
  assert.equal(ok.ok, true);
  assert.equal(ok.settings.shortcuts.open, "Meta+Alt+KeyP");
  assert.equal(setShortcut(d, "open", "Meta+Alt+KeyO").ok, true, "keeping the own shortcut is no conflict");
});

test("reset one shortcut or all of them", () => {
  const changed = setShortcut(setShortcut(defaultSettings(), "open", "Meta+Alt+KeyP").settings, "fork", "Meta+Alt+KeyG").settings;
  assert.equal(resetShortcut(changed, "open").shortcuts.open, "Meta+Alt+KeyO");
  assert.equal(resetShortcut(changed, "open").shortcuts.fork, "Meta+Alt+KeyG");
  assert.deepEqual(resetShortcuts(changed).shortcuts, defaultSettings().shortcuts);
});

test("the shortcut action honors text editing", () => {
  const s = defaultSettings();
  const open = ev("KeyO", { metaKey: true, altKey: true });
  assert.equal(shortcutAction(open, s, "row"), "open");
  assert.equal(shortcutAction(open, s, "other"), "open");
  assert.equal(shortcutAction(open, s, "editable"), null, "context actions do not run from a text field");
  assert.equal(shortcutAction(ev("KeyF", { metaKey: true }), s, "editable"), "search");
  assert.equal(shortcutAction(ev("KeyC", { metaKey: true }), s, "editable"), null);
  assert.equal(shortcutAction(ev("KeyA", { metaKey: true }), s, "row"), null, "Cmd+A is not Archive");
  assert.equal(shortcutAction(ev("KeyA", { metaKey: true, altKey: true }), s, "row"), "archive");
});

test("the theme: System follows the system, Dark and Light are fixed", () => {
  assert.equal(resolveTheme("system", true), "dark");
  assert.equal(resolveTheme("system", false), "light");
  assert.equal(resolveTheme("dark", false), "dark");
  assert.equal(resolveTheme("light", true), "light");
});

// ---- Light palette and Settings markup (static) ----
import { readFileSync } from "node:fs";
const web = (f) => readFileSync(new URL(`../web/${f}`, import.meta.url), "utf8");
const lum = (hex) => {
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
};
const contrast = (a, b) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05);

test("a light palette with the same tokens and readable contrast (the graph reads the same tokens)", () => {
  const css = web("shell.css");
  const block = css.match(/:root\[data-theme="light"\]\s*\{([^}]*)\}/);
  assert.ok(block, ':root[data-theme="light"] block');
  const p = Object.fromEntries([...block[1].matchAll(/--([\w-]+)\s*:\s*(#[0-9a-fA-F]{6})/g)].map((m) => [m[1], m[2].toLowerCase()]));
  assert.ok(lum(p.bg) > 0.8, `light --bg (${p.bg})`);
  assert.ok(contrast(p.text, p.bg) >= 7, "text on bg");
  assert.ok(contrast(p.muted, p.bg) >= 4.5, "muted on bg");
  for (const k of ["link-amp", "link-local", "link-both", "state-idle", "state-busy", "state-waiting", "state-error", "state-archived"]) {
    assert.ok(p[k], `--${k}`);
    assert.ok(contrast(p[k], p.bg) >= 3, `--${k} on light bg`);
  }
});

test("the Settings page is reachable and labelled; the executor is only a preference", () => {
  const html = web("index.html");
  assert.match(html, /<button id="open-settings"[^>]*aria-label="Settings"/);
  assert.match(html, /<section id="settings"[^>]*aria-labelledby="settings-title"/);
  for (const v of ["system", "dark", "light"]) assert.match(html, new RegExp(`name="theme" value="${v}"`));
  for (const v of ["orb", "runner", "local"]) assert.match(html, new RegExp(`name="executor" value="${v}"`));
  assert.match(html, /does not start an orb/);
  assert.match(html, /id="reset-shortcuts"/);
  const app = web("app.js");
  assert.match(app, /from "\.\/settings\.mjs"/);
  assert.match(app, /shortcutAction\(/);
  assert.match(app, /graph\.unmount\(\)/, "a theme change remounts the graph with the new tokens");
});

test("Ctrl+B opens the context menu, but not in a text field", () => {
  const d = defaultSettings();
  const e = ev("KeyB", { ctrlKey: true });
  assert.equal(shortcutAction(e, d, "row"), "menu");
  assert.equal(shortcutAction(e, d, "node"), "menu");
  assert.equal(shortcutAction(e, d, "editable"), null);
});
