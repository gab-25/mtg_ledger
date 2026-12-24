// Pure: which CardTrader blueprints are a plan item's printing.
import type { PlanItem } from "../../types";
import { certain, closest, hasVariant, normName, numberKey, numberMatches, sameRarity, type Certain } from "../match";
import type { CtBlueprint } from "./format";

/** Separators between a blueprint's card name and the rest of its display name ("Pikachu - 30th … | 58/102"). */
const SEPARATORS = [" - ", " | "];

/**
 * The rest of a blueprint's display name after the item's name: "" when the display name is the name, the text after
 * the name and " - " or " | " otherwise ("Elsa - Snow Queen - 42/204" for "Elsa - Snow Queen" → "42/204"); null when
 * the row is not that name. Names compared with normName; the rest is normalized too.
 */
export function ctNameRest(displayName: string, itemName: string): string | null {
  const row = normName(displayName);
  const name = normName(itemName);
  if (name === "") return null;
  if (row === name) return "";
  for (const sep of SEPARATORS) if (row.startsWith(name + sep)) return row.slice(name.length + sep.length).trim();
  return null;
}

export function ctNameMatches(displayName: string, itemName: string): boolean {
  return ctNameRest(displayName, itemName) !== null;
}

/**
 * The display names a blueprint can be matched by: the whole name and each prefix before a separator (normalized). A row
 * matches an item's name exactly when that name is one of these.
 */
export function ctNameKeys(displayName: string): string[] {
  const row = normName(displayName);
  const keys = [row];
  for (let i = 0; i < row.length; i++) if (SEPARATORS.some((sep) => row.startsWith(sep, i))) keys.push(row.slice(0, i));
  return keys;
}

/** A CardTrader collector number as a plain number: the part before "/", after the last space ("065/202" → "065", "TEU 33" → "33"). */
export function ctNumber(cn: string | undefined): string {
  const head = (cn ?? "").split("/")[0]!.trim();
  return head.slice(head.lastIndexOf(" ") + 1);
}

const segments = (rest: string): string[] => rest.split(/ - | \| /).map((s) => s.trim()).filter((s) => s !== "");

/**
 * Is the row the plain printing of the item's name: nothing after the name, or only its own collector number as one
 * token ("Pikachu - 65/202"); for Yu-Gi-Oh! a segment equal to the item's rarity is allowed too. Stamps, promos and
 * other extras ("30th Celebration Stamp | 58/102", "PokéTour 1999 58/102") are variants, never plain.
 */
export function isPlainCtRow(row: CtBlueprint, item: PlanItem): boolean {
  const rest = ctNameRest(row.n, item.name);
  if (rest === null) return false;
  const extra = segments(rest).filter((s) => !(item.game === "yugioh" && sameRarity(s, item.rarity)));
  if (extra.length === 0) return true;
  const [only] = extra;
  if (extra.length > 1 || only === undefined || /\s/.test(only)) return false;
  const own = numberKey(ctNumber(row.cn));
  return own !== "" && numberKey(ctNumber(only)) === own;
}

/**
 * The blueprint of a plan item, only on a certain match. Cards: rows of the game's singles categories, plain, with the
 * item's number; (a) in the expansion whose code is the item's set code, (b) in the expansion named like the item's
 * set; then (c) any row of the name with the item's number, whatever follows the name, in the expansion of the item's
 * set code or its collectors' one ("c" + code: CardTrader keeps a set's borderless, showcase and extended-art cards,
 * with a " - Borderless"-like suffix, in "<set> Collectors", and an alternate name like "Prosper, Tome-Bound - Spock,
 * Mirror Malefactor" after the name) — only for Magic, where a collector number names one printing of its set
 * (Pokémon's stamped reprints share the plain card's number), never for a variant; (d) plain with the
 * number anywhere — only when no row of the name is in the item's expansion (else a stamped or promo printing there
 * would fall back to another set's plain card) and never for Yu-Gi-Oh!. Sealed: rows outside the singles categories,
 * by name and expansion (a, b) only, so "… - 18 Boosters" ties with the plain box. A failure carries the closest rows
 * of the name.
 */
export function pickCtBlueprint(item: PlanItem, rows: CtBlueprint[], singles: number[]): Certain<CtBlueprint> {
  const sealed = item.kind === "sealed";
  if (!sealed && singles.length === 0) return { ok: false, reason: "singles category unknown" };
  const named = rows.filter((r) => singles.includes(r.c) !== sealed && ctNameMatches(r.n, item.name));
  const code = item.set_code.trim().toLowerCase();
  const setName = normName(item.set_name);
  const byCode = (r: CtBlueprint) => code !== "" && (r.xx ?? "").toLowerCase() === code;
  const byCollectors = (r: CtBlueprint) => code !== "" && (r.xx ?? "").toLowerCase() === `c${code}`;
  const byName = (r: CtBlueprint) => setName !== "" && normName(r.x ?? "") === setName;
  const label = (r: CtBlueprint) => r.x ?? r.xx ?? "";
  const numbered = (r: CtBlueprint) => numberMatches(item.game, item.collector_number, ctNumber(r.cn));
  const withCandidates = (pick: Certain<CtBlueprint>): Certain<CtBlueprint> => pick.ok ? pick : {
    ...pick,
    candidates: closest(named, (r) => byCode(r) || byCollectors(r) || byName(r), numbered, (r) => ({
      name: r.n, expansion: label(r), number: r.cn ?? "", id: r.rid,
    })),
  };
  if (sealed) return withCandidates(certain([named.filter(byCode), named.filter(byName)], label));

  const candidates = named.filter((r) => isPlainCtRow(r, item) && numbered(r));
  const tiers = [candidates.filter(byCode), candidates.filter(byName)];
  const uniqueNumbers = item.game === "mtg" && !hasVariant(item);
  tiers.push(uniqueNumbers ? named.filter((r) => numbered(r) && (byCode(r) || byCollectors(r))) : []);
  if (item.game !== "yugioh" && !named.some((r) => byCode(r) || byName(r))) tiers.push(candidates);
  return withCandidates(certain(tiers, label));
}
