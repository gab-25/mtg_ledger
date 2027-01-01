import type { MarketLink } from "../api/sale";

/** The card's CardTrader product (the catalog's blueprint, or the one the sync learned) and a link to open it. */
export default function MarketProduct({ link }: { link: MarketLink }) {
  return (
    <div role="group" aria-labelledby="sell_product" className="flex flex-wrap items-center gap-x-4 gap-y-1 text-[13px]">
      <span id="sell_product" className="font-medium text-muted-foreground">Market product</span>
      {link.product_id !== null ? (
        <span className="flex items-center gap-3">
          <span className="font-mono">#{link.product_id}</span>
          {link.url && <a href={link.url} target="_blank" rel="noreferrer" className="underline">Open on CardTrader</a>}
        </span>
      ) : (
        <span className="text-muted-foreground">Not linked yet: found at the next sync</span>
      )}
    </div>
  );
}
