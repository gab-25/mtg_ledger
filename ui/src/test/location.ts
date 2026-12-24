import { useCommittedLocation } from "@/router/location";

/** The URL of the page on screen, for test probes: `search` with its "?", `hash` with its "#" (or ""). */
export function useShownUrl(): { pathname: string; search: string; hash: string } {
  const pathname = useCommittedLocation((l) => l.pathname);
  const search = useCommittedLocation((l) => l.searchStr);
  const hash = useCommittedLocation((l) => l.hash);
  return { pathname, search, hash: hash ? `#${hash}` : "" };
}
