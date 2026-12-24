import { useEffect, useRef } from "react";

/** Keys (KeyboardEvent.key: "f", "/", "Backspace", "Escape", "1"…) and what they do. */
export type Shortcuts = Record<string, () => void>;

/** Fields where a key is typed text. */
const TYPING = "input:not([type=checkbox]):not([type=radio]), textarea, select, [contenteditable=''], [contenteditable=true]";
/** Open menus, which handle every key themselves. */
const MENU = "[role=listbox], [role=menu]";
/** Controls that Enter and Space already activate. */
const CONTROL = "button, a[href], [role=button], [role=radio], [role=checkbox], [role=combobox], [role=tab]";

/** Single-key shortcuts of a screen while `enabled`; ignored while typing in a field or with a modifier key. Escape
 *  works in fields too; Enter and Space leave a focused button to its own click; an open menu keeps every key. */
export function useShortcuts(shortcuts: Shortcuts, enabled = true) {
  const ref = useRef(shortcuts);
  ref.current = shortcuts;
  useEffect(() => {
    if (!enabled) return;
    function onKey(e: KeyboardEvent) {
      if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
      const at = (selector: string) => e.target instanceof Element && e.target.closest(selector) !== null;
      if (at(MENU)) return;
      if (at(TYPING) && e.key !== "Escape") return;
      if ((e.key === "Enter" || e.key === " ") && at(CONTROL)) return;
      const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
      const run = ref.current[key];
      if (!run) return;
      e.preventDefault();
      run();
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [enabled]);
}
