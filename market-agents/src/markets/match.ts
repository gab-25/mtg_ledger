// Pure matching helpers shared by both markets' lookups.
import type { Candidate, ChangeResult, PlanItem } from "../types";

const fold = (value: string): string =>
  value.normalize("NFKD").replace(/\p{M}/gu, "").replace(/[’‘ʼ`]/g, "'").toLowerCase();

export function normName(value: string): string {
  return fold(value).replace(/\s+/g, " ").trim();
}

/** Core's number_key: spaces dropped, upper case, leading zeros dropped (keeping at least one character). */
export function numberKey(value: string | null | undefined): string {
  const v = (value ?? "").trim().replace(/ /g, "").toUpperCase();
  return v.replace(/^0+(?=.)/s, "");
}

const REGION = /^(EN|FR|DE|IT|SP|PT|JP|JA|KR|AE|E|F|G|I|S|P)(?=[A-Z]?\d)/;

export function ygoNumberKeys(value: string): string[] {
  const whole = numberKey(value);
  const keys = [whole];
  const dash = value.lastIndexOf("-");
  if (dash >= 0) {
    const tail = value.slice(dash + 1).trim().replace(/ /g, "").toUpperCase().replace(REGION, "");
    keys.push(numberKey(tail));
  }
  return keys.filter((k, i) => k !== "" && keys.indexOf(k) === i);
}

export function numberMatches(game: string, itemNumber: string, rowNumber: string): boolean {
  if (game === "yugioh") {
    const rowKeys = ygoNumberKeys(rowNumber);
    return ygoNumberKeys(itemNumber).some((k) => rowKeys.includes(k));
  }
  const a = numberKey(itemNumber);
  const b = numberKey(rowNumber);
  return a !== "" && b !== "" && a === b;
}

const squash = (value: string): string => value.toLowerCase().replace(/\s+/g, "");

export function sameRarity(a: string, b: string): boolean {
  const x = squash(a);
  return x !== "" && x === squash(b);
}

const words = (value: string): string[] =>
  [...new Set(fold(value).split(/[^\p{L}\p{N}]+/u).filter((w) => w !== ""))].sort();

/** Same set of words, ignoring order, case, accents and punctuation. */
export function sameWords(a: string, b: string): boolean {
  const x = words(a);
  const y = words(b);
  return x.length > 0 && x.length === y.length && x.every((w, i) => w === y[i]);
}

export function hasVariant(item: PlanItem): boolean {
  return item.variant.trim() !== "" && item.game !== "yugioh";
}

export type Certain<T> = { ok: true; row: T; rule: number } | { ok: false; reason: string; candidates?: Candidate[] };

/** At most this many candidates go with a failed lookup. */
export const MAX_CANDIDATES = 5;

/**
 * The rows to show for a failed lookup, closest first: in the item's expansion, then with its number, then the rest
 * (stable within each group); at most MAX_CANDIDATES.
 */
export function closest<T>(rows: T[], inExpansion: (r: T) => boolean, sameNumber: (r: T) => boolean, toCandidate: (r: T) => Candidate): Candidate[] {
  const score = (r: T) => (inExpansion(r) ? 2 : 0) + (sameNumber(r) ? 1 : 0);
  return rows
    .map((r, i) => ({ r, i, s: score(r) }))
    .sort((a, b) => b.s - a.s || a.i - b.i)
    .slice(0, MAX_CANDIDATES)
    .map(({ r }) => toCandidate(r));
}

export function certain<T>(tiers: T[][], expansionOf: (row: T) => string): Certain<T> {
  for (const [i, tier] of tiers.entries()) {
    const [only] = tier;
    if (tier.length === 1 && only !== undefined) return { ok: true, row: only, rule: i + 1 };
  }
  const several = tiers.find((t) => t.length > 1);
  if (several) return { ok: false, reason: `several: ${[...new Set(several.map(expansionOf))].join(", ")}` };
  return { ok: false, reason: "none found" };
}

export function withLearned(results: ChangeResult[], learned: Map<number, Partial<ChangeResult>>): ChangeResult[] {
  return results.map((r) => {
    const extra = learned.get(r.listing_id);
    if (!r.ok || !extra) return r;
    const out: ChangeResult = { ...r };
    const o = out as unknown as Record<string, unknown>;
    for (const [k, v] of Object.entries(extra)) if (o[k] === undefined) o[k] = v;
    return out;
  });
}

/** `{candidates}` of a failed lookup that has any (spread into a failed result or a price issue), else `{}`. */
export function withCandidates(lookup: { candidates?: Candidate[] }): { candidates?: Candidate[] } {
  return lookup.candidates?.length ? { candidates: lookup.candidates } : {};
}
