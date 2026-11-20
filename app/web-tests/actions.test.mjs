// Fork and Spawn UI helpers. Run: node --test app/web-tests/actions.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { canSpawn, forkMessage, spawnMessage } from "../web/model.mjs";

test("Spawn is enabled only for an active idle thread", () => {
  assert.equal(canSpawn({ agent_state: "idle", archived: false }), true);
  for (const t of [null, { agent_state: "running_tools", archived: false }, { agent_state: null, archived: false }, { agent_state: "idle", archived: true }]) {
    assert.equal(canSpawn(t), false, JSON.stringify(t));
  }
});

test("fork messages show full success, partial success with the child, and reuse", () => {
  assert.equal(forkMessage({ child_id: "T-c", link_recorded: true, reused: false, first_turn_ok: true }), "Forked to T-c; first turn done");
  const partial = forkMessage({ child_id: "T-c", link_recorded: true, reused: false, first_turn_ok: false, first_turn_error: "timed out" });
  assert.match(partial, /^Forked to T-c, but the first turn failed: timed out/);
  assert.match(partial, /Fork again with the same task to retry in T-c/);
  assert.match(forkMessage({ child_id: "T-c", link_recorded: true, reused: true, first_turn_ok: true }), /^Retried in T-c/);
});

test("spawn messages report only Amp-recorded children", () => {
  assert.equal(spawnMessage({ children: ["T-s"] }), "Amp recorded child T-s");
  assert.equal(spawnMessage({ children: ["T-s", "T-t"] }), "Amp recorded children T-s, T-t");
  assert.equal(spawnMessage({ children: [] }), "The parent ran, but Amp recorded no new child thread");
});
