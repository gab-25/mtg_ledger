import { useEffect } from "react";
import { useParams, useRouter } from "@tanstack/react-router";
import { useCommittedLocation, useNavigationCount } from "@/router/location";
import { useGames, type Game } from "./api/games";

export const DEFAULT_GAME = "mtg";
const KEY = "lastGame";

/** The slug of `/:game`: only inside the game route. */
export function useGame(): string {
  return useParams({ strict: false }).game ?? DEFAULT_GAME;
}

/** A page of a game: gamePath("pokemon", "sale") is "/pokemon/sale", gamePath("pokemon") "/pokemon" (canonical, no trailing slash). */
export function gamePath(game: string, path = ""): string {
  const rest = path.replace(/^\/+/, "");
  return rest ? `/${game}/${rest}` : `/${game}`;
}

/** The game opened last (this browser only), or the default. */
export function lastGame(): string {
  try {
    return localStorage.getItem(KEY) || DEFAULT_GAME;
  } catch {
    return DEFAULT_GAME;
  }
}

export function rememberGame(slug: string): void {
  try {
    localStorage.setItem(KEY, slug);
  } catch {
    // Storage is only a convenience.
  }
}

/** `slug` if the API lists it, else the default game (or the first one listed); while the list loads, `slug`. */
export function knownGame(slug: string, games: Game[] | undefined): string {
  if (!games || games.some((g) => g.slug === slug)) return slug;
  return games.some((g) => g.slug === DEFAULT_GAME) ? DEFAULT_GAME : (games[0]?.slug ?? DEFAULT_GAME);
}

/**
 * The game the layout shows: the one in the URL, or the one opened last on a page without it (Not found); a slug the
 * API doesn't list (an unknown URL, a stale `lastGame`) becomes the default game.
 */
export function useShownGame(): string {
  const { data: games } = useGames();
  // The URL's first segment, not the `game` param: on a Not found without the game (`/orders/5`) the router may still
  // have read one ("orders") from it.
  const inUrl = useCommittedLocation((l) => splitGamePath(l.pathname)?.[0]);
  // Read again after every navigation, also to the URL already shown: GameSelect remembers a game that way where the
  // URL has none.
  useNavigationCount();
  return knownGame(inUrl ?? lastGame(), games);
}

/** The first segments that are not games: the print views (`/orders/print`, `/orders/pick-list`). */
const GLOBAL_PAGES = ["orders"];

/** The pages under the game whose content is the same for every game: switching game keeps all of their URL. */
const SAME_FOR_EVERY_GAME = ["orders", "shipments", "repricing", "purchases", "locations", "sync", "account"];

/** `/<game>/rest` as ["<game>", "rest"], or null on a URL without the game (`/login`, `/orders/print`) and on `/`. */
export function splitGamePath(pathname: string): [game: string, rest: string] | null {
  const [, first, ...rest] = pathname.split(/[?#]/)[0].split("/");
  if (!first || GLOBAL_PAGES.includes(first)) return null;
  return [first, rest.join("/")];
}

/**
 * The same page in another game: `/mtg/sale/5` is `/pokemon/sale`. What belongs to the old game (an item, a listing,
 * a scan session, the catalog's, collection's and reports' filters) is dropped, For sale's `status` tab is kept; the
 * pages that are the same for every game keep everything (`/mtg/orders/5?tab=packed` is `/pokemon/orders/5?tab=packed`);
 * the Inventory keeps its page but not its filters; a URL without the game goes to the new game's Overview (`/<game>`). `path` may carry its query string and anchor.
 */
export function switchGamePath(path: string, to: string): string {
  const parts = splitGamePath(path);
  const [first = "", second = ""] = (parts?.[1] ?? "").split("/");
  if (parts && SAME_FOR_EVERY_GAME.includes(first)) {
    const tail = path.slice(path.search(/[?#]|$/));
    return gamePath(to, parts[1].split(/[?#]/)[0]) + tail;
  }
  const keep = first === "inventory" || first === "catalog" || first === "sale" || first === "overview" || first === "reports" || first === "scan" || (first === "cards" && second === "import");
  const target = gamePath(to, keep ? (first === "cards" ? "cards/import" : first) : "");
  const status = first === "sale" ? new URLSearchParams(path.split("?")[1]?.split("#")[0] ?? "").get("status") : null;
  return status ? `${target}?${new URLSearchParams({ status })}` : target;
}

/**
 * A dialog opened under another game's URL (an old link, an order's card) moves to the same URL under `game`, the
 * game of what it shows; the query string (the dialog param) is kept and no history entry is added.
 */
export function useMoveToGame(game: string | undefined): void {
  const current = useGame();
  const pathname = useCommittedLocation((l) => l.pathname);
  const search = useCommittedLocation((l) => l.searchStr);
  const router = useRouter();
  useEffect(() => {
    if (!game || game === current) return;
    const rest = splitGamePath(pathname)?.[1] ?? "";
    void router.navigate({ href: gamePath(game, rest) + search, replace: true });
  }, [game, current, pathname, search, router]);
}
