// Find in Herdr: the menu item, the late-result guard, and the opt-in Amp plugin that
// reports the active thread to Herdr. Run: node --test app/web-tests/herdr-find.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { menuItems } from "../web/model.mjs";

const web = (f) => readFileSync(new URL(`../web/${f}`, import.meta.url), "utf8");
const thread = { id: "T-a", title: "A", archived: false, agent_state: "idle", cwd: "/work" };

test("menu: Find in Herdr only with a verified match, at the end", () => {
  assert.equal(menuItems(thread, { busy: false }).some((i) => i.id === "herdr"), false);
  assert.equal(menuItems(thread, { busy: false, herdr: false }).some((i) => i.id === "herdr"), false);
  const items = menuItems(thread, { busy: false, herdr: true });
  assert.deepEqual(items.at(-1), { id: "herdr", label: "Find in Herdr", enabled: true, reason: null });
  assert.deepEqual(items.map((i) => i.id), ["open", "fork", "spawn", "archive", "terminal", "herdr"]);
  assert.equal(menuItems(thread, { busy: true, herdr: true }).at(-1).enabled, false);
});

test("wiring: a late match result reaches only the same open menu; the click revalidates", () => {
  const menu = web("menu.mjs");
  assert.match(menu, /export function appendMenuItem\(handle, item\)/);
  assert.match(menu, /if \(current !== handle\) return false;/);
  const app = web("app.js");
  assert.match(app, /const handle = openMenu\(/);
  assert.match(app, /invoke\("herdr_match", \{ id \}\)/);
  assert.match(app, /appendMenuItem\(handle, /);
  assert.match(app, /invoke\("find_in_herdr", \{ id \}\)/);
});

// ---- The opt-in Amp plugin ----

/** Loads the plugin with a fake Amp API. `hold` makes each report wait until released. */
async function loadPlugin({ env, kind = "local", current = null, hold = false }) {
  const calls = [];
  const timers = [];
  const held = [];
  let observer = null;
  const amp = {
    system: { executor: { kind } },
    activeThread: { current, subscribe: (fn) => ((observer = fn), { unsubscribe() {} }) },
    logger: { log() {} },
    $: (strings, ...values) => {
      calls.push({ strings: [...strings], values });
      const result = { exitCode: 0, stdout: "", stderr: "" };
      return hold ? new Promise((resolve) => held.push(() => resolve(result))) : Promise.resolve(result);
    },
  };
  const saved = { env: process.env, setInterval: globalThis.setInterval };
  process.env = env;
  globalThis.setInterval = (fn, ms) => (timers.push({ fn, ms }), 0);
  try {
    const mod = await import(`../../integrations/amp/up-me-amp-herdr.js?${Math.random()}`);
    mod.default(amp);
  } finally {
    process.env = saved.env;
    globalThis.setInterval = saved.setInterval;
  }
  const settle = () => new Promise((r) => setImmediate(r));
  const emit = async (value) => {
    observer?.(value);
    await settle();
  };
  const release = async () => {
    held.shift()?.();
    await settle();
  };
  return { calls, timers, emit, release, settle, held, observer: () => observer };
}

const argv = (call) => call.values.map(String);
const ID = (n) => `T-0123abcd-0000-0000-0000-00000000000${n}`;
const PANE = { HERDR_PANE_ID: "w1:p1" };

test("plugin: nothing outside a local Herdr pane", async () => {
  const outside = await loadPlugin({ env: {} });
  const remote = await loadPlugin({ env: PANE, kind: "remote", current: { id: ID(1) } });
  assert.equal(outside.observer(), null);
  assert.equal(remote.observer(), null);
  assert.deepEqual([...outside.calls, ...remote.calls], []);
});

test("plugin: reports the current thread at load, then changes; clears; ignores bad IDs", async () => {
  // A reload with a thread already selected: subscribe() promises only later values.
  const p = await loadPlugin({ env: PANE, current: { id: ID(1) } });
  await p.settle();
  assert.deepEqual(argv(p.calls[0]), ["herdr", "w1:p1", "up-me-amp", `amp_thread=${ID(1)}`, "60000"]);
  assert.equal(p.calls[0].strings.join("|"), "| pane report-metadata | --source | --token | --ttl-ms |");
  await p.emit({ id: ID(2) });
  assert.equal(argv(p.calls.at(-1))[3], `amp_thread=${ID(2)}`);
  await p.emit(null);
  assert.deepEqual(argv(p.calls.at(-1)), ["herdr", "w1:p1", "up-me-amp", "amp_thread"]);
  assert.equal(p.calls.at(-1).strings.join("|"), "| pane report-metadata | --source | --clear-token |");
  await p.emit({ id: "T-x; rm -rf /" });
  assert.deepEqual(argv(p.calls.at(-1)), ["herdr", "w1:p1", "up-me-amp", "amp_thread"], "an invalid ID clears");
  // A refresh well before the 60 s TTL ends keeps a live pane's token.
  assert.equal(p.timers.length, 1);
  assert.ok(p.timers[0].ms <= 20000, `refresh every ${p.timers[0].ms} ms`);
  await p.emit({ id: ID(3) });
  const n = p.calls.length;
  p.timers[0].fn();
  await p.settle();
  assert.equal(p.calls.length, n + 1);
  assert.equal(argv(p.calls.at(-1))[3], `amp_thread=${ID(3)}`);
});

test("plugin: HERDR_BIN_PATH is preferred and stays one argument", async () => {
  const p = await loadPlugin({ env: { ...PANE, HERDR_BIN_PATH: "/opt/herdr bin/herdr" }, current: { id: ID(1) } });
  await p.settle();
  assert.equal(argv(p.calls[0])[0], "/opt/herdr bin/herdr");
  assert.equal(p.calls[0].strings[0], "", "the binary is an interpolated value, not template text");
});

test("plugin: reports never overlap or go out of order (A held while B and C come)", async () => {
  const p = await loadPlugin({ env: PANE, current: { id: ID(1) }, hold: true });
  await p.settle();
  assert.equal(p.calls.length, 1, "A is being published");
  await p.emit({ id: ID(2) });
  await p.emit({ id: ID(3) });
  p.timers[0].fn();
  await p.settle();
  assert.equal(p.calls.length, 1, "no second report while A is in flight");
  await p.release();
  assert.equal(p.calls.length, 2, "then one report of the latest state");
  assert.equal(argv(p.calls[1])[3], `amp_thread=${ID(3)}`, "C, never B after C");
  await p.release();
  assert.equal(p.calls.length, 2, "nothing more when nothing changed");
  await p.emit(null);
  await p.release();
  assert.deepEqual(argv(p.calls.at(-1)), ["herdr", "w1:p1", "up-me-amp", "amp_thread"]);
  const sent = p.calls.map((c) => argv(c)[3] ?? "clear");
  assert.deepEqual(sent, [`amp_thread=${ID(1)}`, `amp_thread=${ID(3)}`, "amp_thread"]);
});
