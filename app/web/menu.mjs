// Shared accessible context menu (table rows now; graph nodes and settings can call the
// same function). Items: { id, label, enabled, reason }. A disabled item stays visible,
// focusable, and announced with its reason, but it cannot run.

let current = null;

export function closeMenu({ restoreFocus = true } = {}) {
  if (!current) return;
  const { menu, returnFocus, onOutside } = current;
  current = null;
  document.removeEventListener("pointerdown", onOutside, true);
  menu.remove();
  if (restoreFocus && returnFocus?.isConnected) returnFocus.focus();
}

export function menuIsOpen() {
  return current !== null;
}

/**
 * Opens the menu at the viewport point { x, y }. `onChoose(id)` runs for an enabled item.
 * `returnFocus` gets the focus back when the menu closes without a choice. Returns a
 * handle for appendMenuItem.
 */
export function openMenu({ x, y, label, items, onChoose, returnFocus }) {
  closeMenu({ restoreFocus: false });
  items = [...items];
  const menu = document.createElement("div");
  menu.className = "menu";
  menu.setAttribute("role", "menu");
  menu.setAttribute("aria-label", label);
  const entry = (item) => {
    const entry = document.createElement("div");
    entry.className = "menu-item";
    entry.setAttribute("role", "menuitem");
    entry.tabIndex = -1;
    entry.dataset.id = item.id;
    const name = document.createElement("span");
    name.textContent = item.label;
    entry.append(name);
    if (!item.enabled) {
      entry.setAttribute("aria-disabled", "true");
      const why = document.createElement("span");
      why.className = "menu-reason";
      why.textContent = item.reason;
      entry.append(why);
      entry.setAttribute("aria-description", item.reason);
    }
    entry.addEventListener("click", () => choose(item));
    menu.append(entry);
    return entry;
  };
  const entries = items.map(entry);

  function choose(item) {
    if (!item.enabled) return;
    closeMenu({ restoreFocus: false });
    onChoose(item.id);
  }
  function move(step) {
    const i = entries.indexOf(document.activeElement);
    entries[(i + step + entries.length) % entries.length].focus();
  }
  menu.addEventListener("keydown", (e) => {
    const i = entries.indexOf(document.activeElement);
    if (e.key === "ArrowDown") move(1);
    else if (e.key === "ArrowUp") move(-1);
    else if (e.key === "Home") entries[0].focus();
    else if (e.key === "End") entries[entries.length - 1].focus();
    else if ((e.key === "Enter" || e.key === " ") && i >= 0) choose(items[i]);
    else if (e.key === "Escape" || e.key === "Tab") closeMenu();
    else return;
    e.preventDefault();
    e.stopPropagation();
  });

  const onOutside = (e) => {
    if (!menu.contains(e.target)) closeMenu({ restoreFocus: false });
  };
  document.addEventListener("pointerdown", onOutside, true);
  // Keep the whole menu inside the window.
  const place = () => {
    const { innerWidth: w, innerHeight: h } = window;
    const r = menu.getBoundingClientRect();
    menu.style.left = `${Math.max(4, Math.min(x, w - r.width - 4))}px`;
    menu.style.top = `${Math.max(4, Math.min(y, h - r.height - 4))}px`;
  };
  const add = (item) => {
    items.push(item);
    entries.push(entry(item));
    place();
  };
  current = { menu, returnFocus, onOutside, add };
  document.body.append(menu);
  place();
  (entries.find((_, k) => items[k].enabled) ?? entries[0])?.focus();
  return current;
}

/**
 * Adds an item at the end of the menu that `handle` names, only while that same menu is
 * open: a late answer never reaches a closed or a newer menu. The focus does not move.
 */
export function appendMenuItem(handle, item) {
  if (current !== handle) return false;
  handle.add(item);
  return true;
}
