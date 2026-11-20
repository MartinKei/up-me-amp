// Static checks: the graph renderer and Sigma.js load only on the first Graph tab
// open, from local files, and nothing in the frontend loads from the network.
// Run: node --test app/web-tests/graph-lazy.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, existsSync, readdirSync } from "node:fs";
import { createHash } from "node:crypto";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

const web = fileURLToPath(new URL("../web/", import.meta.url));
const read = (f) => readFileSync(join(web, f), "utf8");
const staticImports = (src) => [...src.matchAll(/^\s*import\s[^;]*?from\s+["']([^"']+)["']/gm)].map((m) => m[1]);
const VENDOR = ["vendor/graphology.umd.min.js", "vendor/sigma.min.js"];

test("index.html has a Graph tab and loads neither the renderer nor the vendor files", () => {
  const html = read("index.html");
  assert.match(html, /role="tab"[^>]*data-view="graph"/);
  assert.doesNotMatch(html, /graph\.mjs|vendor\/|sigma|graphology/);
});

test("app.js imports the graph renderer only dynamically", () => {
  const app = read("app.js");
  assert.deepEqual(staticImports(app), ["./model.mjs", "./graph-controller.mjs"]);
  assert.match(app, /import\(\s*["']\.\/graph\.mjs["']\s*\)/);
  assert.doesNotMatch(app, /sigma|graphology|vendor\//i);
});

test("the graph controller loads nothing by itself", () => {
  const controller = read("graph-controller.mjs");
  assert.deepEqual(staticImports(controller), []);
  assert.doesNotMatch(controller, /import\s*\(|graph\.mjs|sigma|graphology|vendor\//i);
});

test("only graph.mjs loads the vendor files, from local paths", () => {
  const graph = read("graph.mjs");
  for (const f of VENDOR) assert.ok(graph.includes(`./${f}`), f);
  for (const f of readdirSync(web).filter((f) => /\.(mjs|js|html)$/.test(f) && f !== "graph.mjs")) {
    assert.doesNotMatch(read(f), /vendor\/(sigma|graphology)/, f);
  }
});

test("vendor files exist and match the pinned SHA-256 sums", () => {
  const sums = read("vendor/SHA256SUMS").trim().split("\n").map((l) => l.split(/\s+/));
  assert.deepEqual(sums.map(([, f]) => `vendor/${f}`).sort(), [...VENDOR].sort());
  for (const [hash, file] of sums) {
    const p = join(web, "vendor", file);
    assert.ok(existsSync(p), file);
    assert.equal(createHash("sha256").update(readFileSync(p)).digest("hex"), hash, file);
  }
});

test("no frontend file references a remote script, style, or fetch", () => {
  for (const f of readdirSync(web).filter((f) => /\.(mjs|js|html|css)$/.test(f))) {
    const src = read(f);
    assert.doesNotMatch(src, /(src|href)\s*=\s*["']https?:/i, f);
    assert.doesNotMatch(src, /import\s*\(?\s*["']https?:/i, f);
    assert.doesNotMatch(src, /fetch\s*\(/, f);
    assert.doesNotMatch(src, /@import\s+url\(\s*["']?https?:/i, f);
  }
});

test("the CSP allows no remote origin", () => {
  const conf = JSON.parse(readFileSync(new URL("../tauri.conf.json", import.meta.url), "utf8"));
  const csp = conf.app.security.csp;
  const remote = csp.match(/https?:\/\/[^\s;]+/g) ?? [];
  assert.deepEqual(remote.filter((o) => o !== "http://ipc.localhost"), []);
  assert.doesNotMatch(csp, /\*|unsafe-eval|unsafe-inline/);
});
