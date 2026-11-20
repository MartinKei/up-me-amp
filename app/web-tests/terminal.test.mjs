// "Open terminal" detail action: status text per route, and the button wiring.
// Run: node --test app/web-tests/terminal.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { menuItems, terminalMessage } from "../web/model.mjs";

const web = (f) => readFileSync(new URL(`../web/${f}`, import.meta.url), "utf8");

test("each route has a clear status text", () => {
  assert.equal(terminalMessage({ route: "terminal" }), "Opened the folder in the terminal");
  assert.equal(terminalMessage({ route: "focus", workspace_id: "w1" }), "Focused the herdr workspace w1");
  assert.equal(terminalMessage({ route: "open_worktree", path: "/r/wt" }), "Opened the worktree /r/wt in herdr");
});

test("a new managed worktree explains committed files and the parent workspace", () => {
  const text = terminalMessage({ route: "create_worktree", path: "/r/repo-uma-worktrees/T-1", workspace_id: "w9" });
  assert.match(text, /Created the worktree \/r\/repo-uma-worktrees\/T-1/);
  assert.match(text, /committed files only/);
  assert.match(text, /uncommitted changes are not copied/);
  assert.match(text, /parent repository workspace/);
});

test("Open terminal is a row action wired to the IPC command (the bottom bar is gone)", () => {
  const items = menuItems({ id: "T-1", archived: false, agent_state: "idle", cwd: "/w" }, { busy: false });
  assert.ok(items.some((i) => i.id === "terminal" && i.label === "Open terminal"));
  const app = web("app.js");
  assert.match(app, /"open_terminal"/);
  assert.match(app, /terminalMessage/);
});
