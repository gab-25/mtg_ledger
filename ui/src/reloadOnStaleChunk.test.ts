import { installStaleChunkReload } from "./reloadOnStaleChunk";

/** A window whose location.reload is a spy (jsdom's can't be replaced on the real one). */
function fakeWindow() {
  const target = new EventTarget();
  const reload = vi.fn();
  const win = Object.assign(target, { location: { href: "https://x.test/mtg/inventory", reload }, sessionStorage: window.sessionStorage });
  return { win: win as unknown as Window, reload };
}

const stale = () => new Event("vite:preloadError", { cancelable: true });

beforeEach(() => sessionStorage.clear());

describe("installStaleChunkReload", () => {
  it("reloads once when a chunk of an older build is missing, and handles the error", () => {
    const { win, reload } = fakeWindow();
    installStaleChunkReload(win);
    const event = stale();
    win.dispatchEvent(event);
    expect(reload).toHaveBeenCalledTimes(1);
    expect(event.defaultPrevented).toBe(true);
  });

  it("does not reload again on the same page: the error is left to surface", () => {
    const { win, reload } = fakeWindow();
    installStaleChunkReload(win);
    win.dispatchEvent(stale());
    const again = stale();
    win.dispatchEvent(again);
    expect(reload).toHaveBeenCalledTimes(1);
    expect(again.defaultPrevented).toBe(false);
  });

  it("reloads again on the same page after a later deploy (a tab open for days)", () => {
    vi.useFakeTimers();
    try {
      const { win, reload } = fakeWindow();
      installStaleChunkReload(win);
      win.dispatchEvent(stale());
      vi.advanceTimersByTime(60_000); // the reload worked; much later another deploy
      const later = stale();
      win.dispatchEvent(later);
      expect(reload).toHaveBeenCalledTimes(2);
      expect(later.defaultPrevented).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });

  it("stops listening once removed", () => {
    const { win, reload } = fakeWindow();
    installStaleChunkReload(win)();
    win.dispatchEvent(stale());
    expect(reload).not.toHaveBeenCalled();
  });
});
