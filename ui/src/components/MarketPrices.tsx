import { euro, naturaltime, pluralize } from "@/format";
import { cn } from "@/lib/utils";

/** The market price the app last read for a listing: null price, no offer then. */
export type MarketReading = { price: string | null; offers: number | null; at: string | null };

/** The title of a reading: what the price is, and when the app read it. */
export function marketTitle(r: MarketReading, now: Date = new Date()): string {
  const base = "Lowest offer of other sellers, same condition, language and foil";
  return r.at ? `${base} · read ${naturaltime(r.at, now)}` : base;
}

/** A reading on a line: the price ("no offer") and when it was read. */
export function MarketReadingLine({ reading: r, compact = false, now, className }: {
  reading: MarketReading; compact?: boolean; now: Date; className?: string;
}) {
  return (
    <div title={marketTitle(r, now)} className={cn("flex items-center gap-1.5 whitespace-nowrap", className)}>
      {r.price === null ? <span className="text-muted-foreground">no offer</span> : <span className="font-mono">{euro(r.price, 2)}</span>}
      {!compact && r.price !== null && r.offers !== null && (
        <span className="text-xs text-muted-foreground">· {r.offers} offer{pluralize(r.offers)}</span>
      )}
      {r.at && <span className="text-xs text-muted-foreground">· {naturaltime(r.at, now)}</span>}
    </div>
  );
}

/** The market price the app read for a listing; a dash when never read. */
export default function MarketPrices({ reading, compact = false, now }: { reading: MarketReading | null; compact?: boolean; now?: Date }) {
  if (!reading) return <span className="text-muted-foreground">—</span>;
  return <MarketReadingLine reading={reading} compact={compact} now={now ?? new Date()} />;
}
