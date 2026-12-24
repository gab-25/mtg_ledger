import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { applyTheme, initTheme, readTheme, resolveTheme, useTheme } from "./theme";

function stubDarkScheme(dark: boolean) {
  const listeners = new Set<() => void>();
  const list = {
    matches: dark,
    addEventListener: (_: string, fn: () => void) => listeners.add(fn),
    removeEventListener: (_: string, fn: () => void) => listeners.delete(fn),
  };
  vi.stubGlobal("matchMedia", vi.fn(() => list));
  return {
    set(next: boolean) {
      list.matches = next;
      listeners.forEach((fn) => fn());
    },
  };
}

describe("theme", () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => document.documentElement.removeAttribute("data-theme"));

  it("defaults to the system preference", () => {
    expect(readTheme()).toBe("system");
    stubDarkScheme(true);
    expect(resolveTheme("system")).toBe("dark");
    stubDarkScheme(false);
    expect(resolveTheme("system")).toBe("light");
    expect(resolveTheme("dark")).toBe("dark");
  });

  it("ignores an unknown stored value", () => {
    localStorage.setItem("theme", "sepia");
    expect(readTheme()).toBe("system");
  });

  it("puts the resolved theme on <html>", () => {
    stubDarkScheme(false);
    applyTheme("dark");
    expect(document.documentElement).toHaveAttribute("data-theme", "dark");
    applyTheme("system");
    expect(document.documentElement).toHaveAttribute("data-theme", "light");
  });

  it("saves the choice and follows the system while on 'system'", () => {
    const scheme = stubDarkScheme(false);
    initTheme();
    const { result } = renderHook(() => useTheme());
    expect(result.current[0]).toBe("system");

    act(() => result.current[1]("dark"));
    expect(result.current[0]).toBe("dark");
    expect(localStorage.getItem("theme")).toBe("dark");
    expect(document.documentElement).toHaveAttribute("data-theme", "dark");

    act(() => result.current[1]("system"));
    expect(document.documentElement).toHaveAttribute("data-theme", "light");
    act(() => scheme.set(true));
    expect(document.documentElement).toHaveAttribute("data-theme", "dark");
  });
});
