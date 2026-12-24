const KEY = "staleChunkReload";
/** A reload that fails again within this time is not a stale tab: the error is left to surface. */
const WINDOW_MS = 10_000;

/**
 * After a deploy a tab opened on the previous build asks for chunks that no longer exist: Vite fires
 * `vite:preloadError`. Reload to get the new build; if the same page fails again right after its reload the error is
 * left to surface (the route's error page) instead of reloading in a loop. A later deploy, even days after on the same
 * page, reloads again. Returns the function that stops listening.
 */
export function installStaleChunkReload(win: Window = window): () => void {
  const onError = (event: Event) => {
    const href = win.location.href;
    const last = readLast(win);
    if (last?.href === href && Date.now() - last.at < WINDOW_MS) return;
    win.sessionStorage.setItem(KEY, JSON.stringify({ href, at: Date.now() }));
    event.preventDefault();
    win.location.reload();
  };
  win.addEventListener("vite:preloadError", onError);
  return () => win.removeEventListener("vite:preloadError", onError);
}

function readLast(win: Window): { href: string; at: number } | null {
  try {
    const value = JSON.parse(win.sessionStorage.getItem(KEY) ?? "null");
    return typeof value?.href === "string" && typeof value?.at === "number" ? value : null;
  } catch {
    return null;
  }
}
