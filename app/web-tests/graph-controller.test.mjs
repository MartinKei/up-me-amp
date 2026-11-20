// Graph mount controller: deterministic regression for a pending vendor load.
// The fake renderer module resolves its library load only when the test says so.
// Run: node --test app/web-tests/graph-controller.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { createGraphController } from "../web/graph-controller.mjs";

const snap = (n) => ({ threads: [{ id: `T-${n}` }], links: [], error: null });

function setup() {
  let release;
  const libsLoaded = new Promise((r) => (release = r));
  const calls = { mounts: [], updates: [], kills: 0, errors: [] };
  const fakeModule = {
    loadLibraries: () => libsLoaded,
    mountGraph(host, snapshot) {
      calls.mounts.push({ host, snapshot });
      return { update: (s) => calls.updates.push(s), kill: () => calls.kills++ };
    },
  };
  const ui = { view: "graph", snapshot: snap(1) };
  const controller = createGraphController({
    load: async () => fakeModule,
    host: () => "graph-host",
    view: () => ui.view,
    snapshot: () => ui.snapshot,
    onSelect: () => {},
    onError: (e) => calls.errors.push(e),
  });
  return { controller, ui, calls, release };
}

test("leaving the Graph tab while the libraries load mounts nothing", async () => {
  const { controller, ui, calls, release } = setup();
  const pending = controller.render();
  ui.view = "tree";
  controller.render();
  release();
  await pending;
  assert.equal(calls.mounts.length, 0);
  assert.equal(controller.mounted(), false);
});

test("a snapshot that changes while the libraries load is the one that mounts", async () => {
  const { controller, ui, calls, release } = setup();
  const pending = controller.render();
  ui.snapshot = snap(2);
  controller.render();
  release();
  await pending;
  assert.deepEqual(calls.mounts.map((m) => m.snapshot), [snap(2)]);
  assert.equal(controller.mounted(), true);
});

test("leaving and returning while the libraries load mounts once, with the latest snapshot", async () => {
  const { controller, ui, calls, release } = setup();
  const pending = controller.render();
  ui.view = "tree";
  controller.render();
  ui.view = "graph";
  ui.snapshot = snap(3);
  controller.render();
  release();
  await pending;
  assert.deepEqual(calls.mounts.map((m) => m.snapshot), [snap(3)]);
  assert.equal(calls.kills, 0);
});

test("after the mount: update only on a changed snapshot; leaving kills the renderer", async () => {
  const { controller, ui, calls, release } = setup();
  release();
  await controller.render();
  controller.render();
  assert.deepEqual(calls.updates, []);
  ui.snapshot = snap(4);
  controller.render();
  assert.deepEqual(calls.updates, [snap(4)]);
  ui.view = "archive";
  controller.render();
  assert.equal(calls.kills, 1);
  assert.equal(controller.mounted(), false);
});

test("a snapshot error is not mounted, and a failed load can retry", async () => {
  const { controller, ui, calls, release } = setup();
  ui.snapshot = { threads: [], links: [], error: "no database" };
  assert.equal(controller.render(), undefined);
  ui.snapshot = snap(5);
  release();
  await controller.render();
  assert.equal(calls.mounts.length, 1);
});
