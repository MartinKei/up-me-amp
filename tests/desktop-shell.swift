// Desktop shell acceptance check. Usage: verify <bundle> cold|login
// Latency = from the post of the real input event to the moment WindowServer
// reports the app window on screen. Acceptance (user decision, 2026-11-20):
// cold start to visible window at most 600 ms, each warm show at most 80 ms.
import AppKit
import ApplicationServices

let repeats = 5
let warmBudgetMs = 80.0
let coldBudgetMs = 600.0

func require(_ condition: @autoclosure () -> Bool, _ message: String) {
    if !condition() { FileHandle.standardError.write(Data("\(message)\n".utf8)); exit(1) }
}

func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }

func until(_ seconds: Double, _ condition: () -> Bool) -> Bool {
    let deadline = now() + seconds * 1000
    repeat {
        if condition() { return true }
        usleep(250)
    } while now() < deadline
    return false
}

func attr<T>(_ item: AXUIElement, _ name: String) -> T? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(item, name as CFString, &value) == .success else { return nil }
    return value as? T
}

func descendants(_ root: AXUIElement, _ depth: Int) -> [AXUIElement] {
    guard depth > 0 else { return [root] }
    let children: [AXUIElement] = attr(root, kAXChildrenAttribute) ?? []
    return [root] + children.flatMap { descendants($0, depth - 1) }
}

/// AppKit and the Dock report /private/var paths. Compare canonical paths only.
func canonical(_ path: String) -> String {
    guard let resolved = realpath(path, nil) else { return path }
    defer { free(resolved) }
    return String(cString: resolved)
}

let bundlePath = canonical(CommandLine.arguments[1])
let id = "dev.up-me-amp.desktop"
let cold = CommandLine.arguments[2] == "cold"
require(AXIsProcessTrusted() && CGPreflightPostEventAccess(), "Grant Accessibility and input event access to the test terminal.")

func app() -> NSRunningApplication? {
    NSRunningApplication.runningApplications(withBundleIdentifier: id).first {
        $0.bundleURL.map { canonical($0.path) } == bundlePath
    }
}

let launchStart = now()
if cold {
    let open = Process()
    open.executableURL = URL(fileURLWithPath: "/usr/bin/open")
    open.arguments = [bundlePath]
    try open.run()
    open.waitUntilExit()
    require(open.terminationStatus == 0, "Could not open the app bundle")
}
require(until(10) { app() != nil }, "The desktop process did not start")
let running = app()!
let pid = running.processIdentifier
let ax = AXUIElementCreateApplication(pid)

// A full window list costs about 30 ms on a busy desktop, which would add that much
// detection lag. Find the window ID once, then query only that window (about 0.3 ms).
// The app also owns hidden helper windows on layer 0 (menu bar, offscreen). The main
// window is the one with the configured 720x480 size. It is hidden in login mode, so
// "on screen" cannot select it.
func mainWindowID() -> CGWindowID? {
    let all = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as? [[String: Any]] ?? []
    return all.first {
        guard ($0[kCGWindowOwnerPID as String] as? Int32) == pid, ($0[kCGWindowLayer as String] as? Int) == 0,
              let b = ($0[kCGWindowBounds as String] as? NSDictionary).flatMap({ CGRect(dictionaryRepresentation: $0 as CFDictionary) })
        else { return false }
        return b.width == 720 && b.height >= 480 && b.height <= 540
    }?[kCGWindowNumber as String] as? CGWindowID
}
var windowID: CGWindowID = 0
func visible() -> Bool {
    if windowID == 0 {
        guard let found = mainWindowID() else { return false }
        windowID = found
    }
    let info = CGWindowListCopyWindowInfo([.optionIncludingWindow], windowID) as? [[String: Any]] ?? []
    return (info.first?[kCGWindowIsOnscreen as String] as? Bool) == true
}

func hide() {
    let windows: [AXUIElement] = attr(ax, kAXWindowsAttribute) ?? []
    guard let window = windows.first, let close: AXUIElement = attr(window, kAXCloseButtonAttribute) else {
        require(false, "No native close button"); return
    }
    require(AXUIElementPerformAction(close, kAXPressAction as CFString) == .success, "Close click failed")
    require(until(2) { !visible() }, "Close did not hide the window")
    require(app() != nil, "Close quit the app")
}

var samples: [String: [Double]] = [:]
/// One warm show through a real input route.
/// `prepare` is the user resting on the input, like a hand on the keys (not timed).
/// The timer starts right before `trigger` posts the one event that causes the show,
/// and ends when WindowServer reports the window on screen. The full dispatch of that
/// event is in the measurement. `release` always runs before any check, so a failure
/// never leaves a key or a mouse button pressed.
func show(_ name: String, prepare: () -> Void, trigger: () -> Void, release: () -> Void) {
    usleep(300_000)  // let the hidden app go idle, like a real warm show
    prepare()
    let start = now()
    trigger()
    let shown = until(2, visible)
    let elapsed = now() - start
    release()
    require(shown, "\(name) did not show the existing window")
    samples[name, default: []].append(elapsed)
    print(String(format: "%@: %.1f ms", name, elapsed))
    require(elapsed <= warmBudgetMs, "\(name) did not meet the 80 ms warm-show target")
}

require(until(5) {
    guard let bar: AXUIElement = attr(ax, "AXExtrasMenuBar") else { return false }
    let items: [AXUIElement] = attr(bar, kAXChildrenAttribute) ?? []
    return !items.isEmpty
}, "The app has no menu bar item")
print("Menu bar item: present")

if cold {
    require(until(10, visible), "The native shell did not show without a database")
    let coldMs = now() - launchStart
    print(String(format: "Cold start to visible window: %.1f ms", coldMs))
    require(coldMs <= coldBudgetMs, "The cold start did not meet the 600 ms target")
    require(until(5) {
        descendants(ax, 9).contains { element in
            let value: String? = attr(element, kAXValueAttribute)
            return value == "up-me-amp"
        }
    }, "The static shell did not render")
    print("Static shell: rendered")
} else {
    // A CLI process has no run loop, so a captured NSRunningApplication never updates.
    require(until(10) { app()?.isFinishedLaunching == true }, "Login instance did not finish launch")
    require(!visible(), "The login instance opened a window")
    print("Login instance: running without a window")
}

// Real input through the HID system state.
let source = CGEventSource(stateID: .hidSystemState)
func key(_ code: CGKeyCode, _ down: Bool, _ flags: CGEventFlags) {
    let event = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: down)!
    event.flags = flags
    event.post(tap: .cghidEventTap)
}
func releaseHotkeyKeys() {
    key(32, false, [.maskCommand, .maskAlternate])
    key(58, false, [.maskCommand])
    key(55, false, [])
}
// Failsafe: never leave Command or Option down after an exit.
atexit { releaseHotkeyKeys() }
func showByHotkey() {
    show("Hotkey", prepare: {
        key(55, true, [.maskCommand])
        usleep(15_000)
        key(58, true, [.maskCommand, .maskAlternate])
        usleep(15_000)
    }, trigger: {
        key(32, true, [.maskCommand, .maskAlternate])
    }, release: releaseHotkeyKeys)
}

// A real left click on the Dock item, then the pointer goes back to its old position.
func dockItem() -> AXUIElement? {
    let dock = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.dock").first!
    return descendants(AXUIElementCreateApplication(dock.processIdentifier), 5).first { element in
        let title: String? = attr(element, kAXTitleAttribute)
        let url: URL? = attr(element, kAXURLAttribute)
        return title == "up-me-amp" && (url == nil || canonical(url!.path) == bundlePath)
    }
}
func center(_ element: AXUIElement) -> CGPoint? {
    guard let p: AXValue = attr(element, kAXPositionAttribute), let s: AXValue = attr(element, kAXSizeAttribute) else { return nil }
    var origin = CGPoint.zero, size = CGSize.zero
    AXValueGetValue(p, .cgPoint, &origin)
    AXValueGetValue(s, .cgSize, &size)
    return CGPoint(x: origin.x + size.width / 2, y: origin.y + size.height / 2)
}
func mouse(_ type: CGEventType, _ point: CGPoint) {
    let event = CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: point, mouseButton: .left)!
    // Each Dock click is a single click, never part of a double click.
    event.setIntegerValueField(.mouseEventClickState, value: 1)
    event.post(tap: .cghidEventTap)
}
func showByDockClick(_ point: CGPoint) {
    // The Dock acts on mouse-up. The pointer rests on the icon and the button goes down first.
    show("Dock click", prepare: {
        // Clicks closer than the double-click interval count as a double click.
        usleep(useconds_t(NSEvent.doubleClickInterval * 1_000_000))
        mouse(.mouseMoved, point)
        usleep(50_000)
        mouse(.leftMouseDown, point)
        usleep(60_000)
    }, trigger: {
        mouse(.leftMouseUp, point)
    }, release: {})
}
let screens = NSScreen.screens.map { s -> CGRect in
    // AX uses top-left origin coordinates; NSScreen uses bottom-left.
    let h = NSScreen.screens[0].frame.height
    return CGRect(x: s.frame.minX, y: h - s.frame.maxY, width: s.frame.width, height: s.frame.height)
}

// The first CGEventPost of a new process sets up its event connection (about 30 ms).
// A physical keyboard has no such cost, so post one harmless mouse move first.
// Each measured show still goes through the full HID -> WindowServer -> app dispatch.
// The same applies to the keyboard path: one Shift press, which has no effect.
CGEvent(mouseEventSource: source, mouseType: .mouseMoved, mouseCursorPosition: CGEvent(source: nil)!.location, mouseButton: .left)!.post(tap: .cghidEventTap)
key(56, true, [.maskShift])
key(56, false, [])
usleep(100_000)

if visible() { hide() }
for _ in 1...repeats {
    showByHotkey()
    hide()
}
guard let item = dockItem(), let point = center(item) else { require(false, "The app has no Dock item"); exit(1) }
require(screens.contains { $0.contains(point) }, "The Dock item is not on screen (is the Dock hidden?)")
let pointer = CGEvent(source: nil)!.location
for _ in 1...repeats {
    showByDockClick(point)
    hide()
}
CGWarpMouseCursorPosition(pointer)

for (name, values) in samples.sorted(by: { $0.key < $1.key }) {
    print(String(format: "%@ summary: n=%d min=%.1f max=%.1f ms", name, values.count, values.min()!, values.max()!))
}
if cold {
    require(running.terminate(), "Could not stop the test app")
    require(until(5) { app() == nil }, "The test app did not stop")
}
