// "Find in Herdr" menu races in a real WKWebView, without the app: a detached harness serves
// app/web through a custom scheme and stubs window.__TAURI__. Each `herdr_match` answer waits
// until the test releases it, so a late answer is deterministic. The window is never shown:
// no global input, no focus change, no installed app.
// Usage: herdr-menu-live <app/web directory>
import AppKit
import WebKit

final class Files: NSObject, WKURLSchemeHandler {
    let root: URL
    init(_ root: URL) { self.root = root }
    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        let path = task.request.url!.path
        let file = root.appendingPathComponent(path == "/" ? "index.html" : String(path.dropFirst()))
        let types = ["html": "text/html", "js": "text/javascript", "mjs": "text/javascript", "css": "text/css"]
        guard let data = try? Data(contentsOf: file) else {
            task.didFailWithError(NSError(domain: "missing", code: 404)); return
        }
        task.didReceive(URLResponse(url: task.request.url!, mimeType: types[file.pathExtension] ?? "application/octet-stream",
                                    expectedContentLength: data.count, textEncodingName: "utf-8"))
        task.didReceive(data)
        task.didFinish()
    }
    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}

let root = URL(fileURLWithPath: CommandLine.arguments[1])
NSApplication.shared.setActivationPolicy(.prohibited)
let stub = """
(() => {
  const t = (i) => ({ id: `T-${String(i).padStart(4, "0")}`, title: `Thread ${i}`, cwd: "/work/repo", archived: false,
    agent_state: "idle", waiting_on_input: false, status_text: null, parent_id: null, message_count: 1,
    updated_at: new Date(Date.UTC(2026, 0, 1) - i * 60000).toISOString(), creator_user_id: "u-me" });
  const snapshot = { threads: [t(1), t(2), t(3)], links: [], db_path: "", error: null, syncing: false, me: "u-me" };
  window.__calls = [];
  window.__pending = [];
  window.__TAURI__ = {
    core: { invoke: async (cmd, args) => {
      window.__calls.push([cmd, args ?? null]);
      if (cmd === "snapshot") return snapshot;
      if (cmd === "herdr_match") return new Promise((resolve) => window.__pending.push({ id: args.id, resolve }));
      if (cmd === "find_in_herdr") return { pane_id: "w1:p3" };
      return null;
    } },
    event: { listen: async () => () => {} },
  };
})();
"""
let config = WKWebViewConfiguration()
config.setURLSchemeHandler(Files(root), forURLScheme: "uma")
config.userContentController.addUserScript(WKUserScript(source: stub, injectionTime: .atDocumentStart, forMainFrameOnly: true))
let web = WKWebView(frame: NSRect(x: 0, y: 0, width: 720, height: 480), configuration: config)
let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 720, height: 480), styleMask: [.borderless],
                      backing: .buffered, defer: false)
window.contentView = web // never ordered on screen
web.load(URLRequest(url: URL(string: "uma://app/index.html")!))

/// Runs `body` as an async function in the page and returns its result (spins the run loop).
func js(_ body: String, _ secs: Double = 20) -> Any? {
    var out: Any?
    var done = false
    web.callAsyncJavaScript(body, arguments: [:], in: nil, in: .page) { r in
        if case .success(let v) = r { out = v } else if case .failure(let e) = r { out = "JS ERROR: \(e)" }
        done = true
    }
    let deadline = Date().addingTimeInterval(secs)
    while !done && Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
    return out
}
func waitFor(_ what: String, _ expr: String, _ secs: Double = 20) {
    let deadline = Date().addingTimeInterval(secs)
    while Date() < deadline {
        if web.isLoading { RunLoop.main.run(until: Date().addingTimeInterval(0.05)); continue }
        if (js("return Boolean(\(expr));") as? Bool) == true { return }
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
    }
    print("HERDR MENU FAIL: timeout: \(what)"); exit(1)
}

// Shared page helpers (no timers: a never-shown page throttles them).
let helpers = """
const flush = async () => { for (let i = 0; i < 30; i++) await Promise.resolve(); };
const labels = () => [...document.querySelectorAll('.menu [role="menuitem"]')].map((e) => e.firstChild.textContent);
const open = (el) => el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 40 }));
const row = (id) => document.querySelector(`#rows [data-thread-id="${id}"]`);
const fails = [];
const expect = (ok, what) => { if (!ok) fails.push(what); };
"""

waitFor("rows", "document.querySelectorAll('#rows .row').length === 3")
let tableRaw = js(helpers + """
// 1. The item appears only when the match arrives, at the end; the focus stays put.
open(row("T-0001"));
expect(labels().length === 5 && !labels().includes("Find in Herdr"), `before the answer: ${labels()}`);
const first = document.activeElement;
const p1 = window.__pending.shift();
expect(p1?.id === "T-0001", `match asked for ${p1?.id}`);
p1.resolve(true); await flush();
expect(labels().at(-1) === "Find in Herdr", `after a match: ${labels()}`);
expect(document.activeElement === first, "the late item did not move the focus");
// 2. The click asks the app to revalidate and focus, for exactly this thread.
document.querySelector('.menu [data-id="herdr"]').click(); await flush();
const finds = window.__calls.filter((c) => c[0] === "find_in_herdr");
expect(finds.length === 1 && finds[0][1].id === "T-0001", `find calls: ${JSON.stringify(finds)}`);
// 3. A menu closed before its answer never gets the item; neither does the next menu.
open(row("T-0001"));
const p2 = window.__pending.shift();
document.querySelector('.menu [role="menuitem"]').dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
expect(!document.querySelector(".menu"), "Escape closed the menu");
open(row("T-0002"));
const p3 = window.__pending.shift();
p2.resolve(true); await flush();
expect(!labels().includes("Find in Herdr"), `late answer for T-0001 reached the T-0002 menu: ${labels()}`);
// 4. A replaced menu: the old answer is ignored, the own answer counts; no match adds nothing.
open(row("T-0003"));
const p4 = window.__pending.shift();
p3.resolve(true); await flush();
expect(!labels().includes("Find in Herdr"), `late answer for T-0002 reached the T-0003 menu: ${labels()}`);
p4.resolve(false); await flush();
expect(!labels().includes("Find in Herdr"), `no match: ${labels()}`);
return { fails, finds: finds.length };
""")
guard let table = tableRaw as? [String: Any] else { print("HERDR MENU FAIL: table phase: \(tableRaw ?? "no result")"); exit(1) }

// 5. Graph cards share the menu (the graph module loads lazily).
_ = js("document.querySelector('[data-view=\"graph\"]').click(); return true;")
waitFor("graph cards", "document.querySelectorAll('#graph [role=\"treeitem\"]').length === 3")
let graphRaw = js(helpers + """
while (window.__pending.length) window.__pending.shift().resolve(false);
await flush();
open(document.querySelector('#graph [data-thread-id="T-0002"]'));
expect(!labels().includes("Find in Herdr"), `graph before the answer: ${labels()}`);
const p = window.__pending.shift();
expect(p?.id === "T-0002", `graph match asked for ${p?.id}`);
p.resolve(true); await flush();
expect(labels().at(-1) === "Find in Herdr", `graph after a match: ${labels()}`);
return { fails };
""")
guard let graph = graphRaw as? [String: Any] else { print("HERDR MENU FAIL: graph phase: \(graphRaw ?? "no result")"); exit(1) }

let fails = ((table["fails"] as? [String]) ?? []) + ((graph["fails"] as? [String]) ?? [])
for f in fails { print("HERDR MENU FAIL: \(f)") }
if !fails.isEmpty { exit(1) }
print("Table: item only after a match, at the end, focus kept; click -> find_in_herdr(T-0001); closed and replaced menus ignore late answers; no match adds nothing")
print("Graph: card menu gets the item after its own match")
print("HERDR MENU PASS")
