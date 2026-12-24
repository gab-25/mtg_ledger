import MarketBadge, { type Market } from "./MarketBadge";
import { euro, naturaltime, pluralize } from "@/format";
import { cn } from "@/lib/utils";

export type MarketReading = { market: Market; price: string | null; offers: number | null; at: string | null };

/** The title of a reading: what the price is, and when the extension read it. */
export function marketTitle(r: MarketReading, now: Date = new Date()): string {
  const base = "Lowest offer of other sellers, same condition, language and foil";
  return r.at ? `${base} · read ${naturaltime(r.at, now)}` : base;
}

/** One market's reading on a line: its tag, the price ("no offer") and when it was read. */
export function MarketReadingLine({ reading: r, compact = false, now, className }: {
  reading: MarketReading; compact?: boolean; now: Date; className?: string;
}) {
  return (
    <div title={marketTitle(r, now)} className={cn("flex items-center gap-1.5 whitespace-nowrap", className)}>
      <MarketBadge market={r.market} />
      {r.price === null ? <span className="text-muted-foreground">no offer</span> : <span className="font-mono">{euro(r.price, 2)}</span>}
      {!compact && r.price !== null && r.offers !== null && (
        <span className="text-xs text-muted-foreground">· {r.offers} offer{pluralize(r.offers)}</span>
      )}
      {r.at && <span className="text-xs text-muted-foreground">· {naturaltime(r.at, now)}</span>}
    </div>
  );
}

/** The market price(s) the extension read for a listing, one line per market. */
export default function MarketPrices({ readings, compact = false, now }: { readings: MarketReading[]; compact?: boolean; now?: Date }) {
  if (!readings.length) return <span className="text-muted-foreground">—</span>;
  const at = now ?? new Date();
  return (
    <div className="flex flex-col gap-0.5">
      {readings.map((r) => <MarketReadingLine key={r.market} reading={r} compact={compact} now={at} />)}
    </div>
  );
}
