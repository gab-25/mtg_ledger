import { useNavigate } from "@tanstack/react-router";
import { useCallback } from "react";
import { useCommittedLocation } from "@/router/location";
import { withFilter } from "@/router/search";

export type TableSearch = Record<string, string | number | undefined>;

/** Whether the URL holds column filters or a search: any param with a value beyond the ordering (and `page`, `p`, which are no filter). */
export function hasColumnFilters(search: TableSearch): boolean {
  return Object.entries(search).some(([key, value]) => value !== undefined && value !== "" && key !== "ordering" && key !== "page" && key !== "p");
}

/**
 * The search of the page on screen, for the tables' column headers and filter chips (any route), and `update`,
 * which applies changes to it as a filter does (drops `page` and a selected row `p`, keeps the scroll; `replace` rewrites the history entry instead of pushing one). The search is the URL's as is, not
 * validated by the route's schema: readers keep only the values it would accept (`filterValues`).
 */
export function useTableSearch(): { search: TableSearch; update: (changes: Record<string, string | undefined>, options?: { replace?: boolean }) => void } {
  const search = useCommittedLocation((location) => location.search) as TableSearch;
  const navigate = useNavigate();
  const update = useCallback(
    (changes: Record<string, string | undefined>, options?: { replace?: boolean }) => {
      void navigate({ to: ".", search: withFilter({ ...changes, p: undefined }) as never, resetScroll: false, replace: options?.replace });
    },
    [navigate],
  );
  return { search, update };
}
