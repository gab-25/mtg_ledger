// Light / dark theme: the choice is kept per browser (localStorage) and shown as <html data-theme="light|dark">.
// index.html applies it before the first paint with the same rules (keep the two in sync).

import { useCallback, useSyncExternalStore } from "react";

export type Theme = "light" | "dark" | "system";
export const THEMES: readonly Theme[] = ["light", "dark", "system"];

const KEY = "theme";
const DARK_QUERY = "(prefers-color-scheme: dark)";

/** The stored choice; "system" when none (or storage is unavailable). */
export function readTheme(): Theme {
  try {
    const value = localStorage.getItem(KEY);
    return THEMES.includes(value as Theme) ? (value as Theme) : "system";
  } catch {
    return "system";
  }
}

const systemDark = () => typeof window.matchMedia === "function" && window.matchMedia(DARK_QUERY).matches;

export function resolveTheme(theme: Theme): "light" | "dark" {
  return theme === "system" ? (systemDark() ? "dark" : "light") : theme;
}

export function applyTheme(theme: Theme) {
  document.documentElement.setAttribute("data-theme", resolveTheme(theme));
}

/** At startup: show the stored theme and, while it is "system", follow the OS setting on every page. */
export function initTheme() {
  applyTheme(readTheme());
  if (typeof window.matchMedia !== "function") return;
  window.matchMedia(DARK_QUERY).addEventListener("change", () => {
    if (snapshot() === "system") applyTheme("system");
  });
}

const listeners = new Set<() => void>();

function setTheme(theme: Theme) {
  try {
    localStorage.setItem(KEY, theme);
  } catch {
    // Private mode: the choice lasts for this page only.
  }
  current = theme;
  applyTheme(theme);
  listeners.forEach((fn) => fn());
}

let current: Theme | null = null;
const snapshot = () => (current ??= readTheme());

/** The theme choice and its setter (saved, and applied at once). */
export function useTheme(): [Theme, (theme: Theme) => void] {
  const theme = useSyncExternalStore((onChange) => {
    listeners.add(onChange);
    return () => listeners.delete(onChange);
  }, snapshot);

  return [theme, useCallback(setTheme, [])];
}
