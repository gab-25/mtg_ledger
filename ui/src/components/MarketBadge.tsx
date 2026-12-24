import { cn } from "@/lib/utils";

export type Market = "cm" | "ct";

const MARKETS: Record<Market, { code: string; name: string; className: string }> = {
  cm: { code: "CM", name: "Cardmarket", className: "bg-market-cm" },
  ct: { code: "CT", name: "CardTrader", className: "bg-market-ct" },
};

export const marketName = (market: Market) => MARKETS[market].name;

/** The small CM / CT tag of a marketplace (the mockup's badges); `full` shows the name instead of the code. */
export default function MarketBadge({ market, full = false, className }: { market: Market; full?: boolean; className?: string }) {
  const m = MARKETS[market];
  return (
    <span
      data-market={market}
      title={m.name}
      aria-label={full ? undefined : m.name}
      className={cn(
        "inline-flex h-4 min-w-[22px] items-center justify-center rounded-[3px] px-[3px] font-mono text-[9.5px] font-semibold tracking-[.02em] text-white",
        full && "h-5 rounded-sm px-[7px] font-sans text-[11.5px] tracking-normal",
        m.className,
        className,
      )}
    >
      {full ? m.name : m.code}
    </span>
  );
}
