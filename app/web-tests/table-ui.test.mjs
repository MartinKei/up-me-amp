// Static checks of the table UI wiring: no bottom action bar, a shared menu module, safe
// Fork/Spawn dialogs, no WebKit context menu anywhere, keyboard wiring.
// Run: node --test app/web-tests/table-ui.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const web = (f) => readFileSync(new URL(`../web/${f}`, import.meta.url), "utf8");

test("the bottom action bar is gone; the status line stays", () => {
  const html = web("index.html");
  assert.doesNotMatch(html, /id="detail"/);
  assert.doesNotMatch(html, /id="action-(open|archive|fork|spawn|terminal)"/);
  assert.match(html, /<footer id="status" role="status"/);
});

test("the table is a tree grid with header columns", () => {
  const html = web("index.html");
  assert.match(html, /id="list"[^>]*role="treegrid"/);
  for (const col of ["Title", "Status", "Folder", "Updated", "Actions"]) {
    assert.match(html, new RegExp(`role="columnheader"[^>]*>${col}<`), col);
  }
});

test("Fork and Spawn use a modal dialog with a labelled task field, Cancel and a confirm", () => {
  const html = web("index.html");
  assert.match(html, /<dialog id="task-dialog"[^>]*aria-labelledby="task-dialog-title"/);
  assert.match(html, /<textarea id="task-input"[^>]*aria-label=/);
  assert.match(html, /id="task-cancel"/);
  assert.match(html, /id="task-confirm"/);
});

test("one shared menu module drives the context menu and the More button", () => {
  const app = web("app.js");
  assert.match(app, /from "\.\/menu\.mjs"/);
  assert.match(app, /openMenu\(/g);
  const menu = web("menu.mjs");
  assert.match(menu, /export function openMenu/);
  assert.match(menu, /role", "menu"/);
  assert.match(menu, /role", "menuitem"/);
  assert.match(menu, /aria-disabled/);
});

test("the WebKit context menu (with Reload) is suppressed everywhere", () => {
  const app = web("app.js");
  assert.match(app, /document\.addEventListener\("contextmenu"[\s\S]{0,200}preventDefault\(\)/);
});

test("keyboard: one keydown handler uses keyAction", () => {
  const app = web("app.js");
  assert.match(app, /keyAction\(/);
  assert.doesNotMatch(app, /e\.key === "\/"/, "the old / shortcut would hijack typing");
});
