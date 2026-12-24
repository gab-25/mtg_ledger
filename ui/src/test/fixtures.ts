import type { Game } from "../api/games";
import type { Printing } from "../api/catalog";
import type { CollectionRow, Item } from "../api/collection";
import type { Candidate, Line, ScanPrinting, Session, Setup } from "../api/types";

export const DMR = { id: 1, code: "dmr", name: "Dominaria Remastered" };
export const DMU = { id: 2, code: "dmu", name: "Dominaria United" };

export function scanPrinting(over: Partial<ScanPrinting> = {}): ScanPrinting {
  return {
    id: "mtg:dmr:45", kind: "card", name: "Counterspell", number: "45", variant: "", rarity: "Common",
    image_url: "https://img/45.jpg", image_large_url: "", expansion: DMR, ...over,
  };
}

export function candidate(over: Partial<Candidate> = {}): Candidate {
  return { ...scanPrinting(), matches_name: true, ...over };
}

export function line(over: Partial<Line> = {}): Line {
  return {
    uuid: "l1", printing: scanPrinting(), language: "IT", foil: false, condition: "NM", quantity: 1,
    needs_confirmation: false, frame_url: null, read_name: "", candidates: [],
    ...over,
  };
}

export function catalogPrinting(over: Partial<Printing> = {}): Printing {
  return {
    id: "mtg:m21:1", kind: "card", name: "Ugin, the Spirit Dragon", expansion_code: "m21", expansion_name: "Core Set 2021",
    number: "1", variant: "", rarity: "Mythic", finishes: ["nonfoil", "foil"], category: "",
    image_url: "", image_large_url: "", in_catalog: true, year: 2020, owned_qty: null, sold_30d: 3, owned_locations: [],
    ...over,
  };
}

export function collectionRow(over: Partial<CollectionRow> = {}): CollectionRow {
  return {
    id: 7, printing: "mtg:2xm:107", kind: "card", name: "Thoughtseize", expansion_code: "2xm",
    expansion_name: "Double Masters", number: "107", variant: "", rarity: "Rare", finishes: ["nonfoil", "foil"],
    category: "", in_catalog: true, set_code: "2XM",
    image_url: "https://img/preview_thoughtseize.jpg", image_large_url: "https://img/show_thoughtseize.jpg",
    foil: false, condition: "NM", condition_label: "Near Mint", language: "EN",
    quantity: 3, market_price: null, market: [],
    badge: { label: "In collection", tone: "neutral" },
    cost: null, location: "", listing_price: null, vs_market: null, margin: null, listings: [], lot: null,
    added_at: new Date().toISOString(),
    ...over,
  };
}

export function collectionItem(over: Partial<Item> = {}): Item {
  return {
    id: 7, printing: "mtg:2xm:107", kind: "card", name: "Thoughtseize", expansion_code: "2xm",
    expansion_name: "Double Masters", number: "107", variant: "", rarity: "Rare", finishes: ["nonfoil", "foil"],
    category: "", image_url: "", image_large_url: "", in_catalog: true, set_code: "2XM",
    condition: "NM", language: "EN", foil: false, quantity: 3, market_price: null, market: [],
    has_listing: false, game: "mtg", cost: null, location: "", lot: null,
    ...over,
  };
}

export function session(over: Partial<Session> = {}): Session {
  return {
    uuid: "s1", game: "mtg", status: "open", expansion: DMR, default_condition: "NM", count: 0,
    last_line: null, ...over,
  };
}

export function setup(over: Partial<Setup> = {}): Setup {
  return {
    expansions: [DMR, DMU],
    conditions: [{ code: "M", label: "Mint" }, { code: "NM", label: "Near Mint" }, { code: "EX", label: "Excellent" }],
    languages: [{ code: "EN", label: "English" }, { code: "IT", label: "Italian" }],
    defaults: { expansion_id: null, condition: "NM" },
    missing: [],
    warnings: [],
    ...over,
  };
}

export const GAMES: Game[] = [
  { slug: "mtg", name: "Magic: The Gathering" },
  { slug: "pokemon", name: "Pokémon" },
  { slug: "lorcana", name: "Lorcana" },
  { slug: "onepiece", name: "One Piece" },
  { slug: "yugioh", name: "Yu-Gi-Oh!" },
  { slug: "riftbound", name: "Riftbound" },
];
