// Settings model: theme, preferred executor, and configurable shortcuts. Pure: no DOM and
// no storage; app.js reads and writes the stored JSON.

export const THEMES = ["system", "dark", "light"];
/** A preference only: it never starts an orb or a runner (the executor picker is separate). */
export const EXECUTORS = ["orb", "runner", "local"];

export const ACTIONS = [
  { id: "open", label: "Open in Amp" },
  { id: "fork", label: "Fork" },
  { id: "spawn", label: "Spawn" },
  { id: "archive", label: "Archive or Unarchive" },
  { id: "terminal", label: "Open terminal" },
  { id: "menu", label: "Context menu" },
  { id: "search", label: "Search" },
  // In the order of the visible tabs.
  { id: "view-tree", label: "Show Threads" },
  { id: "view-graph", label: "Show Graph" },
  { id: "view-archive", label: "Show Archive" },
];

const DEFAULT_SHORTCUTS = {
  open: "Meta+Alt+KeyO",
  fork: "Meta+Alt+KeyF",
  spawn: "Meta+Alt+KeyS",
  archive: "Meta+Alt+KeyA",
  terminal: "Meta+Alt+KeyT",
  menu: "Ctrl+KeyB",
  search: "Meta+KeyF",
  // Plain function keys: the app window handles them in its DOM keydown only; they are
  // never registered as global shortcuts.
  "view-tree": "F1",
  "view-graph": "F2",
  "view-archive": "F3",
};

/** Combinations that a shortcut can never take, with the reason. */
const RESERVED = new Map([
  ["Meta+Alt+KeyU", "Cmd+Option+U is reserved to show the window from anywhere"],
  ...["KeyA", "KeyC", "KeyV", "KeyX", "KeyZ"].map((k) => [`Meta+${k}`, "used for text editing"]),
  ["Meta+Shift+KeyZ", "used for text editing"],
  ...["KeyQ", "KeyW", "KeyH", "KeyM", "Comma"].map((k) => [`Meta+${k}`, "reserved by macOS or by the app"]),
]);

const MODIFIER_CODES = new Set([
  "MetaLeft", "MetaRight", "AltLeft", "AltRight", "ShiftLeft", "ShiftRight",
  "ControlLeft", "ControlRight", "CapsLock", "Fn",
]);

export function defaultSettings() {
  return { theme: "system", executor: "orb", shortcuts: { ...DEFAULT_SHORTCUTS } };
}

const labelOf = (id) => ACTIONS.find((a) => a.id === id)?.label ?? id;

/** Unmodified keys that only the view actions can take. */
const PLAIN_VIEW_KEYS = new Set(["F1", "F2", "F3"]);
const isView = (action) => typeof action === "string" && action.startsWith("view-");

/** Why `combo` cannot be the shortcut of `action` (null when it can). */
function invalidReason(combo, action) {
  if (typeof combo !== "string" || !combo) return "empty";
  if (isView(action) && PLAIN_VIEW_KEYS.has(combo)) return null;
  const parts = combo.split("+");
  if (!parts.includes("Meta") && !parts.includes("Ctrl")) {
    return isView(action) ? "a view shortcut needs Cmd or Ctrl, or is F1, F2, or F3" : "a shortcut needs Cmd or Ctrl";
  }
  return RESERVED.get(combo) ?? null;
}

/**
 * Sets the shortcut of `action`. Returns { ok: true, settings } with a new object, or
 * { ok: false, reason } and leaves the old shortcut in place.
 */
export function setShortcut(settings, action, combo) {
  const why = invalidReason(combo, action);
  if (why) return { ok: false, reason: `${formatShortcut(combo)} cannot be used: ${why}` };
  const other = Object.entries(settings.shortcuts).find(([id, c]) => id !== action && c === combo);
  if (other) return { ok: false, reason: `${formatShortcut(combo)} is already used by ${labelOf(other[0])}` };
  return { ok: true, settings: { ...settings, shortcuts: { ...settings.shortcuts, [action]: combo } } };
}

export function resetShortcut(settings, action) {
  const combo = DEFAULT_SHORTCUTS[action];
  const shortcuts = { ...settings.shortcuts, [action]: combo };
  // A custom shortcut of another action that now clashes with this default goes back too.
  for (const [id, c] of Object.entries(shortcuts)) {
    if (id !== action && c === combo) shortcuts[id] = DEFAULT_SHORTCUTS[id];
  }
  return { ...settings, shortcuts };
}

export function resetShortcuts(settings) {
  return { ...settings, shortcuts: { ...DEFAULT_SHORTCUTS } };
}

/** Validates stored JSON; anything invalid or conflicting falls back to the default. */
export function loadSettings(json) {
  const settings = defaultSettings();
  let stored;
  try {
    stored = JSON.parse(json);
  } catch {
    return settings;
  }
  if (!stored || typeof stored !== "object") return settings;
  if (THEMES.includes(stored.theme)) settings.theme = stored.theme;
  if (EXECUTORS.includes(stored.executor)) settings.executor = stored.executor;
  const wanted = stored.shortcuts && typeof stored.shortcuts === "object" ? stored.shortcuts : {};
  for (const { id } of ACTIONS) {
    if (typeof wanted[id] === "string" && !invalidReason(wanted[id], id)) settings.shortcuts[id] = wanted[id];
  }
  // Every action in a clash goes back to its default; if defaults still clash, all reset.
  for (let pass = 0; pass < 2; pass += 1) {
    const seen = new Map();
    const clashing = new Set();
    for (const [id, c] of Object.entries(settings.shortcuts)) {
      if (seen.has(c)) clashing.add(id).add(seen.get(c));
      else seen.set(c, id);
    }
    if (!clashing.size) return settings;
    for (const id of clashing) settings.shortcuts[id] = DEFAULT_SHORTCUTS[id];
  }
  settings.shortcuts = { ...DEFAULT_SHORTCUTS };
  return settings;
}

/** The combination of a key event, by the physical key (Option changes the typed text). */
export function shortcutFromEvent(e) {
  if (!e.code || MODIFIER_CODES.has(e.code)) return null;
  const parts = [];
  if (e.metaKey) parts.push("Meta");
  if (e.ctrlKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");
  parts.push(e.code);
  return parts.join("+");
}

const SYMBOLS = { Meta: "⌘", Ctrl: "⌃", Alt: "⌥", Shift: "⇧" };
const KEY_NAMES = { Comma: ",", Period: ".", Slash: "/", Space: "Space", Enter: "↩", Escape: "Esc", Backspace: "⌫" };

export function formatShortcut(combo) {
  if (!combo) return "";
  return combo
    .split("+")
    .map((p) => SYMBOLS[p] ?? KEY_NAMES[p] ?? p.replace(/^Key/, "").replace(/^Digit/, ""))
    .join("");
}

/**
 * The configured action for a key event, or null. In a text field only Search and the
 * view shortcuts work (they need Cmd or Ctrl), so text editing keeps all its keys.
 */
export function shortcutAction(e, settings, focus) {
  const combo = shortcutFromEvent(e);
  if (!combo) return null;
  const hit = Object.entries(settings.shortcuts).find(([, c]) => c === combo)?.[0] ?? null;
  if (!hit) return null;
  if (hit === "search" || hit.startsWith("view-")) return hit;
  return focus === "editable" ? null : hit;
}

export function resolveTheme(setting, prefersDark) {
  if (setting === "dark" || setting === "light") return setting;
  return prefersDark ? "dark" : "light";
}

const ARIA_MODIFIERS = { Meta: "Meta", Ctrl: "Control", Alt: "Alt", Shift: "Shift" };
const ARIA_KEYS = { Comma: ",", Period: ".", Slash: "/", Space: "Space", Enter: "Enter", Escape: "Escape", Backspace: "Backspace" };

/** A combination in the aria-keyshortcuts syntax: "Meta+Alt+KeyO" -> "Meta+Alt+O". */
export function ariaShortcut(combo) {
  if (!combo) return "";
  return combo
    .split("+")
    .map((p) => ARIA_MODIFIERS[p] ?? ARIA_KEYS[p] ?? p.replace(/^Key/, "").replace(/^Digit/, ""))
    .join("+");
}

const TAB_LABELS = { tree: "Threads", graph: "Graph", archive: "Archive" };

/** The title tooltip and the aria-keyshortcuts of each view tab, from the view shortcuts. */
export function tabShortcuts(settings) {
  return Object.fromEntries(
    Object.entries(TAB_LABELS).map(([view, label]) => {
      const combo = settings.shortcuts[`view-${view}`];
      return [view, { title: `${label} (${formatShortcut(combo)})`, keys: ariaShortcut(combo) }];
    }),
  );
}
