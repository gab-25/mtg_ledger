import { useNavigate, useSearch } from "@tanstack/react-router";
import { marketSearch } from "@/router/schemas";
import { withFilter } from "@/router/search";
import type { Market } from "../api/sale";
import MarketBadge, { marketName } from "../components/MarketBadge";
import { RadioChip, RadioGroup } from "@/components/ui/radio-group";
import { cn } from "@/lib/utils";

/** Every market, in the order of the mockups. Kept here, not in api/sale.ts: tests mock the API modules, and an
 * automocked array is empty. */
export const MARKETS: Market[] = ["cm", "ct"];

const ALL_MARKETS = "all";

/** The market in the URL (`?market=cm|ct`), "" for every market (an unknown value counts as none). */
export function useMarketParam(): Market | "" {
  const value = useSearch({ strict: false, select: (search) => (search as { market?: unknown }).market });
  return marketSearch.market.parse(value) ?? "";
}

/** The mockups' "All markets / CM Cardmarket / CT CardTrader" switch, kept in `?market=` (other params stay, the
 * page goes back to the first). */
export default function MarketFilter({ className }: { className?: string }) {
  const market = useMarketParam();
  const navigate = useNavigate();
  const item =
    "min-h-[30px] min-w-0 gap-1.5 rounded-[5px] border-0 bg-transparent px-2.5 text-[12.5px] font-normal text-text-3 data-[state=checked]:bg-card data-[state=checked]:text-foreground data-[state=checked]:shadow-[0_0_0_1px_var(--color-line)]";
  return (
    <RadioGroup aria-label="Market" value={market || ALL_MARKETS}
      onValueChange={(v) => void navigate({
        to: ".", search: withFilter<{ market?: string }>({ market: v === ALL_MARKETS ? undefined : (v as Market) }),
      })}
      className={cn("flex w-fit gap-0.5 rounded-md border border-line bg-muted p-[3px]", className)}>
      <RadioChip value={ALL_MARKETS} className={item}>All markets</RadioChip>
      {MARKETS.map((m) => (
        <RadioChip key={m} value={m} className={item}>
          <span aria-hidden="true" className="flex"><MarketBadge market={m} /></span>
          {marketName(m)}
        </RadioChip>
      ))}
    </RadioGroup>
  );
}
