import { createRouter, type AnyRouter, type RouterHistory } from "@tanstack/react-router";
import ErrorPage from "@/components/ErrorPage";
import { routeTree } from "../routeTree.gen";
import { trackCommits, trackNavigationType } from "./location";
import { parseSearch, stringifySearch } from "./search";

/**
 * How the app's routers read and write URLs: flat query strings (no JSON), no trailing slash. Scroll stays with
 * `ScrollToTop` (pages start at the top, Back/Forward keep the browser's position, dialogs in the URL don't move the
 * list): a function answering false is the only way to keep the router from scrolling to the top after every
 * navigation (with `false` it still does, Back and dialogs included).
 */
export const routerOptions = {
  parseSearch,
  stringifySearch,
  trailingSlash: "never",
  scrollRestoration: () => false,
} as const;

/**
 * After createRouter: the router's own scroll set up made the browser's restoration manual; Back/Forward need it, and
 * it does so again after a page is restored from the back/forward cache (its `pageshow` handler), so this listener,
 * added after the router's, puts it back.
 */
export function setUpRouter(router: AnyRouter): void {
  if (typeof window !== "undefined") {
    window.history.scrollRestoration = "auto";
    window.addEventListener("pageshow", (e) => {
      if (e.persisted) window.history.scrollRestoration = "auto";
    });
  }
  trackNavigationType(router);
  trackCommits(router);
}

export function createAppRouter(history?: RouterHistory) {
  const router = createRouter({
    ...routerOptions,
    routeTree,
    history,
    // A page that fails to render shows the error page in its place; the layouts above it stay.
    defaultErrorComponent: ErrorPage,
  });
  setUpRouter(router);
  return router;
}

declare module "@tanstack/react-router" {
  interface Register {
    router: ReturnType<typeof createAppRouter>;
  }
  interface HistoryState {
    dialog?: boolean;
  }
}
