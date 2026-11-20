// Static checks: the graph renderer loads only on the first Graph tab open, it uses no
// third-party library, and nothing in the frontend loads from the network.
// Run: node --test app/web-tests/graph-lazy.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, existsSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

const web = fileURLToPath(new URL("../web/", import.meta.url));
const root = fileURLToPath(new URL("../../", import.meta.url));
const read = (f) => readFileSync(join(web, f), "utf8");
const staticImports = (src) => [...src.matchAll(/^\s*import\s[^;]*?from\s+["']([^"']+)["']/gm)].map((m) => m[1]);

test("index.html has a Graph tab and does not load the renderer", () => {
  const html = read("index.html");
  assert.match(html, /role="tab"[^>]*data-view="graph"/);
  assert.doesNotMatch(html, /graph\.mjs|vendor\/|sigma|graphology/);
});

test("app.js imports the graph renderer only dynamically", () => {
  const app = read("app.js");
  assert.deepEqual(staticImports(app), ["./model.mjs", "./graph-controller.mjs", "./menu.mjs", "./settings.mjs"]);
  assert.match(app, /import\(\s*["']\.\/graph\.mjs["']\s*\)/);
  assert.doesNotMatch(app, /sigma|graphology|vendor\//i);
});

test("the settings module loads nothing by itself", () => {
  const settings = read("settings.mjs");
  assert.deepEqual(staticImports(settings), []);
  assert.doesNotMatch(settings, /import\s*\(|graph\.mjs|sigma|graphology|vendor\//i);
});

test("the shared menu module loads nothing by itself", () => {
  const menu = read("menu.mjs");
  assert.deepEqual(staticImports(menu), []);
  assert.doesNotMatch(menu, /import\s*\(|graph\.mjs|sigma|graphology|vendor\//i);
});

test("the graph controller loads nothing by itself", () => {
  const controller = read("graph-controller.mjs");
  assert.deepEqual(staticImports(controller), []);
  assert.doesNotMatch(controller, /import\s*\(|graph\.mjs|sigma|graphology|vendor\//i);
});

test("graph.mjs is plain DOM and SVG: it imports only the graph model and the shared model", () => {
  const graph = read("graph.mjs");
  assert.deepEqual(staticImports(graph), ["./graph-model.mjs", "./model.mjs"]);
  assert.doesNotMatch(graph, /import\s*\(|loadScript|createElement\(\s*["']script/);
});

test("no Sigma, Graphology, vendor folder, or vendor fetch script is left", () => {
  assert.equal(existsSync(join(web, "vendor")), false, "app/web/vendor");
  assert.equal(existsSync(join(root, "app/fetch-vendor.sh")), false, "app/fetch-vendor.sh");
  const files = [
    ...readdirSync(web).map((f) => join(web, f)),
    ...readdirSync(join(root, "app")).filter((f) => /\.(sh|json|toml)$/.test(f)).map((f) => join(root, "app", f)),
    ...readdirSync(join(root, "docs")).map((f) => join(root, "docs", f)),
  ];
  for (const f of files) assert.doesNotMatch(readFileSync(f, "utf8"), /sigma|graphology|fetch-vendor/i, f);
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
