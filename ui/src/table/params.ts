/** The URL side of the tables' per-column sorting and filtering: `ordering=<key>` / `-<key>`, lists `a,b`. */

export type Ordering = { key: string; desc: boolean } | null;

/** `price` → ascending on price, `-price` → descending, nothing (or a bare `-`) → no ordering. */
export function parseOrdering(value: string | undefined): Ordering {
  if (!value) return null;
  const desc = value.startsWith("-");
  const key = desc ? value.slice(1) : value;
  return key ? { key, desc } : null;
}

/** A comma-separated list (`"a,b"`) as an array, without the empty items. */
export function parseList(value: string | undefined): string[] {
  return value ? value.split(",").filter(Boolean) : [];
}

/** The inverse of `parseList`; no value when the list is empty (the default is never in the URL). */
export function joinList(values: string[]): string | undefined {
  const items = values.filter(Boolean);
  return items.length ? items.join(",") : undefined;
}
