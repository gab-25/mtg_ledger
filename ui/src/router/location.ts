/**
 * The location of the page on screen, with a count of the navigations done since the first page. TanStack's
 * `location` changes when a navigation starts, while the old page is still shown (a route's chunk loading), and its
 * `resolvedLocation` only after the new page has rendered: this one changes with the page, in the same commit
 * (`onBeforeRouteMount`). The count moves on every navigation, also to the URL already shown (TanStack pushes no
 * history entry for it, so its key stays the same).
 */
import { useRouter, type AnyRouter, type ParsedLocation } from "@tanstack/react-router";
import { useCallback, useSyncExternalStore } from "react";

type Committed = { location: ParsedLocation; navigations: number };
type CommitStore = { value: Committed; listeners: Set<() => void> };

const commits = new WeakMap<AnyRouter, CommitStore>();

export function trackCommits(router: AnyRouter): void {
  if (commits.has(router)) return;
  const store: CommitStore = { value: { location: router.state.location, navigations: 0 }, listeners: new Set() };
  commits.set(router, store);
  // The first page shown is not a navigation, unless a navigation away from it was faster than its load.
  const firstKey = router.state.location.state.__TSR_key;
  let first = true;
  router.subscribe("onBeforeRouteMount", ({ toLocation }) => {
    const counts = !first || toLocation.state.__TSR_key !== firstKey;
    first = false;
    store.value = { location: toLocation, navigations: store.value.navigations + (counts ? 1 : 0) };
    store.listeners.forEach((listener) => listener());
  });
}

function useCommitted<T>(select: (committed: Committed) => T): T {
  const router = useRouter();
  if (!commits.has(router)) trackCommits(router); // a router not made by createAppRouter/setUpRouter
  const store = commits.get(router)!;
  const subscribe = useCallback(
    (listener: () => void) => {
      store.listeners.add(listener);
      return () => void store.listeners.delete(listener);
    },
    [store],
  );
  const read = () => select(store.value);
  return useSyncExternalStore(subscribe, read, read);
}

/** Part of the location of the page on screen (primitive values: it is compared with Object.is). */
export function useCommittedLocation<T>(select: (location: ParsedLocation) => T): T {
  return useCommitted((c) => select(c.location));
}

/** How many navigations the app made, counting the ones to the URL already shown. */
export function useNavigationCount(): number {
  return useCommitted((c) => c.navigations);
}

export type NavigationType = "POP" | "PUSH" | "REPLACE";

const navigationTypes = new WeakMap<object, NavigationType>();

/** Remembers how the router's history moved last (Back/Forward are "POP"), for `useNavigationType`. */
export function trackNavigationType(router: AnyRouter): void {
  navigationTypes.set(router.history, "POP");
  router.history.subscribe(({ action }: { action: { type: string } }) => {
    navigationTypes.set(router.history, action.type === "PUSH" ? "PUSH" : action.type === "REPLACE" ? "REPLACE" : "POP");
  });
}

/** How the history moved to the page on screen: "POP" for Back/Forward (and the first page). */
export function useNavigationType(): NavigationType {
  const router = useRouter();
  useNavigationCount();
  return navigationTypes.get(router.history) ?? "POP";
}
