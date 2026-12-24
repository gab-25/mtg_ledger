// The offers of the other sellers on a market's product page, shared by both markets: each market's module reads its
// page into Offer rows (Ledger codes), and lowestOffer picks the price a listing is compared with.

/** One offer of a product on a market: condition and language are Ledger codes, price a decimal string ("1.50"). */
export interface Offer {
  seller: string;
  price: string;
  condition: string;
  language: string;
  foil: boolean;
  quantity: number;
}

/** What a listing is compared with: the same condition (not for sealed products), language and foil. */
export interface OfferWant {
  condition: string;
  language: string;
  foil: boolean;
  sealed: boolean;
}

/**
 * The lowest price among the matching offers of the other sellers (seller names compared without letter case), and
 * how many such offers (rows, not copies) there are; none: no price, 0 offers.
 */
export function lowestOffer(offers: Offer[], want: OfferWant, ownSeller: string): { price: string | null; offers: number } {
  const own = ownSeller.trim().toLowerCase();
  const matches = offers.filter(
    (o) =>
      o.seller.trim().toLowerCase() !== own &&
      (want.sealed || o.condition === want.condition) &&
      o.language === want.language &&
      o.foil === want.foil,
  );
  let price: string | null = null;
  for (const o of matches) {
    if (price === null || Number(o.price) < Number(price)) price = o.price;
  }
  return { price, offers: matches.length };
}
