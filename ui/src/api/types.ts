// The JSON API of cardledger_core under /api/scan/ (contract: gab-25/cardledger_core#10).
import { BADGE_VARIANTS, type BadgeVariant } from "@/components/ui/badge";

export type Expansion = { id: number; code: string; name: string };
export type PrintingKind = "card" | "sealed";
/** A printing of the game's catalog (id `<game>:<set>:<number>[:<variant>]`) as the scan API sends it. */
export type ScanPrinting = {
  id: string;
  kind: PrintingKind;
  name: string;
  number: string;
  variant: string;
  rarity: string;
  image_url: string;
  image_large_url: string;
  expansion: Expansion;
};
/** A capture candidate: matches_name tells whether it carries the name read (the server sorts those first). */
export type Candidate = ScanPrinting & { matches_name: boolean };
export type Choice = { code: string; label: string };
export type Line = {
  uuid: string;
  printing: ScanPrinting | null;
  language: string;
  foil: boolean;
  condition: string;
  quantity: number;
  needs_confirmation: boolean;
  frame_url: string | null;
  /** The card name the model read ("" if it read none). */
  read_name: string;
  candidates: Candidate[];
};
export type Session = {
  uuid: string;
  game: string;
  status: "open" | "saved";
  expansion: Expansion | null;
  default_condition: string;
  /** Absent on a server older than the language choice. */
  default_language?: string;
  count: number;
  last_line: Line | null;
};
/** A session in the list of open ones (GET /api/scan/sessions/): updated_at is the last activity, its cards included. */
export type OpenSession = Session & { created_at: string; updated_at: string };
export type Missing = { message: string; url: string };
export type Setup = {
  expansions: Expansion[];
  conditions: Choice[];
  languages: Choice[];
  defaults: { expansion_id: number | null; condition: string; language?: string };
  missing: Missing[];
  warnings: string[];
};
export type CaptureResult = {
  result: "added" | "confirm" | "no_card" | "busy" | "handled";
  message: string;
  line: Line | null;
  count: number;
};
export type LineResult = { line: Line | null; count: number };
export type SearchResult = { results: ScanPrinting[]; where: string | null; warnings: string[] };
export type Review = {
  session: Session;
  lines: Line[];
  pending: Line[];
  copies: number;
  unique: number;
};
export type Msg = { level: "success" | "warning" | "error"; text: string };
export type SaveResult = { saved: number; redirect: string; messages: Msg[] };
export type LineChanges = Partial<{
  foil: boolean;
  condition: string;
  language: string;
  quantity: number;
}>;

/** A status badge from the API: the tone is one of the Badge variants (neutral, gold, pending, live…). */
export type BadgeData = { label: string; tone: string };

/** The Badge variant of an API tone; an unknown tone shows as neutral. */
export function badgeVariant(tone: string): BadgeVariant {
  return (BADGE_VARIANTS as readonly string[]).includes(tone) ? (tone as BadgeVariant) : "neutral";
}
