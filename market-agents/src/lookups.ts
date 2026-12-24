// How the items of a run got their market id (Cardmarket product / CardTrader blueprint), to see what the catalog
// still leaves to the extension's lookup: `known` came with the item (the catalog's id, or one learned earlier),
// `found` by the fallback lookup now, `missing` the lookup could not tell (or never ran: refused variants).

export interface LookupCount {
  known: number;
  found: number;
  missing: number;
}

/** The count of `total` items, `known` of which came with their id and `found` were looked up now. */
export function lookupCount(total: number, known: number, found: number): LookupCount {
  return { known, found, missing: Math.max(0, total - known - found) };
}

export function addLookups(a: LookupCount | undefined, b: LookupCount | undefined): LookupCount | undefined {
  if (!a) return b;
  if (!b) return a;
  return { known: a.known + b.known, found: a.found + b.found, missing: a.missing + b.missing };
}
