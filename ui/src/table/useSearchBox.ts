import { useEffect, useState, type FormEvent } from "react";
import { useTableSearch } from "./useTableSearch";

/**
 * A page's search box on the URL's `q` (Inventory, Catalog, Listings): the props of `SearchBox`. Enter runs the
 * search as a new history entry; searching as you type pushes the first search and replaces it with the
 * refinements. A navigation resets the box to `q`, keeping what is being typed (e.g. a trailing space) when it is
 * the search just run. Each search drops `page` (and a selected row `p`).
 */
export function useSearchBox(q: string) {
  const { update } = useTableSearch();
  const [value, setValue] = useState(q);
  useEffect(() => setValue((typed) => (typed.trim() === q ? typed : q)), [q]);
  const run = (text: string, replace: boolean) => update({ q: text.trim() || undefined }, { replace });
  return {
    value,
    onChange: setValue,
    onSubmit: (e: FormEvent) => {
      e.preventDefault();
      run(value, false);
    },
    onSearch: (text: string) => {
      if (text !== q) run(text, q !== "");
    },
  };
}
