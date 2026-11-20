// Table keyboard scrolling in a real WKWebView, without the app: a detached harness serves
// app/web through a custom scheme, stubs window.__TAURI__ with a fixture snapshot (many rows),
// and sends DOM keydown events to the focused row. The window is never shown: no global input,
// no focus change, no installed app.
// Usage: table-scroll-live <app/web directory>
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

// 60 active and 60 archived fixture threads (fake data), newest first.
let stub = """
(() => {
  const t = (i, archived) => ({ id: `T-${String(i).padStart(4, "0")}`, title: `Thread ${i}`, cwd: "/work/repo",
    archived, agent_state: "idle", waiting_on_input: false, status_text: null, parent_id: null, message_count: 1,
    updated_at: new Date(Date.UTC(2026, 0, 1) - i * 60000).toISOString(), creator_user_id: "u-me" });
  const threads = [...Array(60).keys()].map((i) => t(i, false)).concat([...Array(60).keys()].map((i) => t(100 + i, true)));
  const snapshot = { threads, links: [], db_path: "", error: null, syncing: false, me: "u-me" };
  window.__TAURI__ = {
    core: { invoke: async (cmd) => (cmd === "snapshot" ? snapshot : null) },
    event: { listen: async () => () => {} },
  };
})();
"""
let config = WKWebViewConfiguration()
config.setURLSchemeHandler(Files(root), forURLScheme: "uma")
config.userContentController.addUserScript(WKUserScript(source: stub, injectionTime: .atDocumentStart, forMainFrameOnly: true))
let web = WKWebView(frame: NSRect(x: 0, y: 0, width: 720, height: 480), configuration: config)
// A window for layout only; it is never ordered on screen.
let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 720, height: 480), styleMask: [.borderless],
                      backing: .buffered, defer: false)
window.contentView = web
web.load(URLRequest(url: URL(string: "uma://app/index.html")!))

let test = """
// Synchronous on purpose: a never-shown page throttles timers. The key handler, the
// re-render, and the focus change all run synchronously.
const list = document.getElementById("list");
const rows = () => [...document.querySelectorAll("#rows .row")];
const head = () => list.querySelector(".row.head").getBoundingClientRect().bottom;
const visible = (row) => {
  const box = list.getBoundingClientRect();
  const r = row.getBoundingClientRect();
  return r.top >= Math.max(box.top, head()) - 0.5 && r.bottom <= box.top + list.clientHeight + 0.5;
};
const row = (id) => document.querySelector(`#rows [data-thread-id="${id}"]`);
function press(key) {
  document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key, code: key, bubbles: true, cancelable: true }));
}
const report = { overflow: list.scrollHeight > list.clientHeight, views: {} };
for (const view of ["tree", "archive"]) {
  document.querySelector(`[data-view="${view}"]`).click();
  const ids = rows().map((r) => r.dataset.threadId);
  const r = { rows: ids.length, steps: 0, wrong_focus: 0, not_visible: 0, scrolled_when_visible: 0, examples: [] };
  const check = (key, want) => {
    const target = row(want);
    const before = list.scrollTop;
    const wasVisible = target && visible(target);
    press(key);
    r.steps += 1;
    const a = document.activeElement;
    const got = a?.dataset?.threadId;
    if (got !== want) { r.wrong_focus += 1; if (r.examples.length < 4) r.examples.push(`${key}: focus ${got} want ${want}`); return; }
    if (!visible(a)) { r.not_visible += 1; if (r.examples.length < 4) r.examples.push(`${key} -> ${want}: not visible (scrollTop ${list.scrollTop})`); }
    if (wasVisible && list.scrollTop !== before) { r.scrolled_when_visible += 1; if (r.examples.length < 4) r.examples.push(`${key} -> ${want}: scrolled ${before} -> ${list.scrollTop} though visible`); }
  };
  rows()[0].focus();
  list.scrollTop = 0;
  for (let i = 1; i < ids.length; i++) check("ArrowDown", ids[i]);
  for (let i = ids.length - 2; i >= 0; i--) check("ArrowUp", ids[i]);
  check("PageDown", ids[ids.length - 1]);
  check("PageUp", ids[0]);
  check("PageDown", ids[ids.length - 1]);
  r.final_scrollTop = list.scrollTop;
  report.views[view] = r;
}
return report;
"""

var result: Any?
var failure: Error?
var ready = false
var asking = false
var started = false
let deadline = Date().addingTimeInterval(30)
while result == nil && failure == nil && Date() < deadline {
    RunLoop.main.run(until: Date().addingTimeInterval(0.05))
    if !ready && !asking && !web.isLoading {
        // Wait for the first render (120 fixture rows: 60 visible in Threads).
        asking = true
        web.evaluateJavaScript("document.querySelectorAll('#rows .row').length") { value, _ in
            ready = ((value as? Int) ?? 0) >= 60
            asking = false
        }
    }
    if ready && !started {
        started = true
        web.callAsyncJavaScript(test, arguments: [:], in: nil, in: .page) { outcome in
            switch outcome {
            case .success(let value): result = value
            case .failure(let error): failure = error
            }
        }
    }
}
if let failure { print("TABLE SCROLL ERROR: \(failure)"); exit(1) }
guard let report = result as? [String: Any] else { print("TABLE SCROLL ERROR: \(result ?? "timeout")"); exit(1) }
let json = try! JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys])
print(String(decoding: json, as: UTF8.self))
let views = (report["views"] as? [String: [String: Any]]) ?? [:]
let bad = views.values.reduce(0) { $0 + (($1["wrong_focus"] as? Int) ?? 0) + (($1["not_visible"] as? Int) ?? 0) + (($1["scrolled_when_visible"] as? Int) ?? 0) }
guard report["overflow"] as? Bool == true, views.count == 2, bad == 0 else { print("TABLE SCROLL FAIL"); exit(1) }
print("TABLE SCROLL PASS")
