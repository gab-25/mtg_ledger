import { describe, expect, it } from "vitest";
import {
  URLS,
  buildImportCsv,
  parseBlueprints,
  parseBlueprintOffers,
  parseSinglesCategories,
  conditionFromCt,
  editBody,
  isSignInPage,
  isSignInUrl,
  languageFromCt,
  parseCsrfToken,
  parseCtMoney,
  parseImportStatus,
  parseInventoryPage,
  parseOrderPage,
  parseOrdersList,
  parseUsername,
  toCtStockRow,
  toStockRow,
} from "../src/markets/cardtrader/format";
import { type Offer, lowestOffer } from "../src/markets/offers";
import { change, fixture, html } from "./helpers";

const page = (name: string) => html(fixture(`cardtrader/${name}`));

describe("CardTrader inventory (real answers)", () => {
  it("reads My items' JSON into stock rows", () => {
    const { rows, last } = parseInventoryPage(JSON.parse(fixture("cardtrader/inventory-page.json")));
    expect(last).toBe(true);
    expect(rows).toEqual([{
      market_listing_id: "474097907", ct_blueprint_id: 1609, cm_product_id: null, name: "Llanowar Elves", set_code: "DOM",
      collector_number: "168", condition: "NM", language: "EN", foil: false, quantity: 1, price: "99.00", tag: "",
      edit: {
        blueprint_id: 1609, tag: "",
        properties_hash: {
          mtg_rarity: "Common", condition: "Near Mint", mtg_language: "en", mtg_foil: false, signed: false, altered: false,
          collector_number: "168", cmc: "1.0", mtg_card_colors: "G", tournament_legal: true,
        },
      },
    }]);
    expect(toStockRow(rows[0]!)).not.toHaveProperty("tag");
    expect(toStockRow(rows[0]!)).not.toHaveProperty("edit");
    expect(() => parseInventoryPage({ error: "x" })).toThrow("no products");
  });

  it("reads a product's JSON with its tag, and builds the edit panel's body from it", () => {
    const { product } = JSON.parse(fixture("cardtrader/product.json"));
    expect(toCtStockRow(product)).toMatchObject({ market_listing_id: "474097907", tag: "cardledger:test" });
    // the real body of a price change to 98.50 on this product
    expect(editBody(product, { quantity: 1, price: "98.5", condition: "NM", language: "EN", foil: false, comment: "", isProduct: false }, "tok")).toEqual({
      authenticity_token: "tok",
      product: { graded: false, description: "", tag: "", quantity: 1, price: "98.50", prop_condition: "Near Mint",
        prop_mtg_language: "en", prop_mtg_foil: "false", prop_signed: "false", prop_altered: "false" },
    });
  });

  it("reads a sealed product without condition and foil", () => {
    const row = toCtStockRow({ id: 5, price_cents: 26500, quantity: 3, blueprint_id: 88, name_en: "MH2 Box", expansion: { code: "mh2" },
      properties_hash: { mtg_language: "it" } });
    expect(row).toMatchObject({ condition: "", language: "IT", foil: false, set_code: "MH2", price: "265.00", collector_number: "" });
  });
});

describe("CardTrader import", () => {
  it("writes the creates with the header of the column names", () => {
    const csv = buildImportCsv([
      change({ listing_id: 101, quantity: 2, price: "48", item: { language: "JP", foil: true } }),
      change({ listing_id: 102, price: 1.5, item: { name: "Pikachu", set_code: "SV1", collector_number: "025", cm_product_id: null, ct_blueprint_id: 7001, condition: "EX", language: "KO" } }),
      change({ listing_id: 103, quantity: 3, price: "265", item: { name: "Modern Horizons 2 Booster Box", collector_number: "", cm_product_id: null, kind: "sealed", foil: true } }),
    ]);
    expect(csv.split("\r\n")).toEqual([
      "blueprint_id,mkm_id,expansion_code,collector_number,name,quantity,price,condition,language,foil,user_data_field",
      ",576041,mh2,138,\"Ragavan, Nimble Pilferer\",2,48.00,Near Mint,jp,true,cardledger:101",
      "7001,,sv1,025,Pikachu,1,1.50,Slightly Played,kr,false,cardledger:102",
      ",,mh2,,Modern Horizons 2 Booster Box,3,265.00,,en,,cardledger:103",
      "",
    ]);
  });

  it("reads an import's page: processing, then its summary", () => {
    expect(parseImportStatus(page("import-processing.html")).done).toBe(false);
    expect(parseImportStatus(page("import-result.html"))).toEqual({
      done: true, rows: 1, warnings: 0, errors: 0, created: 1, message: "1 rows, 0 with errors, 0 with warnings, 1 items created",
    });
  });
});

describe("CardTrader codes and money", () => {
  it("maps conditions, languages and amounts", () => {
    expect(conditionFromCt("Slightly Played")).toBe("EX");
    expect(conditionFromCt("heavily played")).toBe("PL");
    expect(conditionFromCt("Played")).toBe("LP");
    expect(languageFromCt("kr")).toBe("KO");
    expect(languageFromCt("zh-CN")).toBe("ZHS");
    expect(languageFromCt("German")).toBe("DE");
    expect(parseCtMoney("€1,234.50")).toBe("1234.50");
    expect(parseCtMoney("12,30 €")).toBe("12.30");
    expect(parseCtMoney("free")).toBeNull();
  });
});

describe("CardTrader pages", () => {
  it("knows the seller, the CSRF token and the sign-in page", () => {
    expect(parseUsername(page("home.html"))).toBe("ledgershop");
    expect(parseCsrfToken(page("home.html"))).toBe("csrf-ct-1");
    expect(isSignInPage(page("logged-out.html"))).toBe(true);
    expect(isSignInPage(page("home.html"))).toBe(false);
    expect(parseUsername(page("logged-out.html"))).toBeNull();
    expect(isSignInUrl("https://www.cardtrader.com/users/sign_in?redirect=1")).toBe(true);
  });

  it("finds the orders", () => {
    expect(parseOrdersList(page("orders-paid.html"))).toEqual(["880001", "880002"]);
    expect(URLS.orders("sent", 2)).toBe("https://www.cardtrader.com/en-EU/orders?order_as=seller&state=sent&page=2");
  });

  it("reads an order from the JSON embedded in its page", () => {
    expect(parseOrderPage(page("order-paid.html"), "880001", "paid")).toEqual({
      market_order_id: "880001", state: "paid", buyer_username: "buyer_anna", buyer_name: "Anna Example",
      ship_name: "Anna Example", ship_street: "Example Str. 1", ship_zip: "10115", ship_city: "Berlin", ship_province: "",
      ship_country: "Germany", ship_country_code: "DE", ship_note: "", shipping_method: "Registered letter", tracked: true,
      tracking_code: "", paid_at: "2026-11-21T13:03:00.000+01:00", sent_at: null, items_total: "49.00", shipping_cost: "2.30",
      market_fee: "2.45", total: "51.30", net: "48.85", currency: "EUR",
      items: [
        { market_item_id: "99001", market_listing_id: "5001", name: "Ragavan, Nimble Pilferer", expansion: "mh2", condition: "NM",
          language: "EN", foil: false, quantity: 1, price: "48.00" },
        { market_item_id: "99002", market_listing_id: "5003", name: "Pikachu", expansion: "Scarlet & Violet", condition: "M",
          language: "JP", foil: true, quantity: 1, price: "1.00" },
      ],
    });
  });

  it("reads an order from its HTML when there is no JSON", () => {
    expect(parseOrderPage(page("order-sent.html"), "880003", "sent")).toEqual({
      market_order_id: "880003", state: "sent", buyer_username: "mtg_marco", buyer_name: "Marco Example",
      ship_name: "Marco Example", ship_street: "Via Esempio 3", ship_zip: "20121", ship_city: "Milano", ship_province: "MI",
      ship_country: "Italy", ship_country_code: "", ship_note: "", shipping_method: "Tracked letter", tracked: true,
      tracking_code: "RR123456789IT", paid_at: "2026-11-15T09:12:00+01:00", sent_at: "2026-11-16T17:40:00+01:00",
      items_total: "7.50", shipping_cost: "1.20", market_fee: "0.38", total: "8.70", net: "8.32", currency: "EUR",
      items: [{ market_item_id: "98001", market_listing_id: "5002", name: "Sheoldred, the Apocalypse", expansion: "Dominaria United",
        condition: "LP", language: "IT", foil: false, quantity: 1, price: "7.50" }],
    });
  });
});

describe("CardTrader search files (real answers)", () => {
  it("blueprints.json rows (verified shape)", () => {
    const rows = parseBlueprints(JSON.parse(fixture("cardtrader/manasearch-blueprints.json")));
    expect(rows).toHaveLength(13);
    expect(rows.find((r) => r.rid === 129150)).toMatchObject({ n: "Pikachu - 65/202", c: 73, xx: "ssh", x: "Sword & Shield", cn: "065/202" });
    expect(rows.find((r) => r.rid === 161018)).toEqual({ rid: 161018, n: "Evolving Skies Booster Box", c: 67, xx: "evs", x: "Evolving Skies" });
    expect(() => parseBlueprints({ products: [] })).toThrow(/unknown shape/);
    expect(() => parseBlueprints([{ rid: "1", n: "Pikachu", c: 73 }])).toThrow(/unknown shape/);
    expect(URLS.blueprints(5)).toBe("https://www.cardtrader.com/en-EU/manasearch/5/blueprints.json?pool_items_locale=en");
    expect(URLS.categories(1)).toBe("https://www.cardtrader.com/en-EU/manasearch/1/categories.json?pool_items_locale=en");
    // the real answer for Magic (2026-12-04): the singles category is the one named "Singles", its id is rid
    expect(parseSinglesCategories(JSON.parse(fixture("cardtrader/manasearch-categories.json")))).toEqual([1]);
    expect(parseSinglesCategories([{ rid: 73, id: "pokemon-singles", n: "Singles", g: 5 }, { rid: 67, id: "pokemon-booster", n: "Boosters", g: 5 }])).toEqual([73]);
    expect(parseSinglesCategories({ categories: [] })).toEqual([]);
    expect(parseSinglesCategories(null)).toEqual([]);
  });
});

describe("CardTrader offers of a blueprint (real answer)", () => {
  const answer = JSON.parse(fixture("cardtrader/blueprint-filter.json"));
  const offers = parseBlueprintOffers(answer);
  const near = { condition: "NM", language: "EN", foil: false, sealed: false };

  it("has its own URL", () => {
    expect(URLS.blueprintOffers(36077)).toBe("https://www.cardtrader.com/en-EU/cards/36077/filter.json?page=1");
  });

  it("reads every product into an offer with Ledger codes and the seller's own price", () => {
    expect(offers).toHaveLength(98);
    expect(offers[0]).toEqual({ seller: "seller1", price: "0.78", condition: "GD", language: "EN", foil: false, quantity: 3 });
    expect(offers.filter((o) => o.condition === "NM" && o.language === "EN" && !o.foil)).toHaveLength(5);
    expect(new Set(offers.map((o) => o.language))).toEqual(new Set(["EN", "IT", "ES", "FR", "DE", "PT", "JP"]));
  });

  it("maps foil and skips signed, altered and graded products", () => {
    const base = answer.products[0];
    const mk = (props: object, extra: object = {}) => ({ ...base, ...extra, properties_hash: { ...base.properties_hash, ...props } });
    const out = parseBlueprintOffers({
      products: [mk({ mtg_foil: true }), mk({ signed: true }), mk({ altered: true }), mk({}, { graded: true }), mk({})],
    });
    expect(out.map((o) => o.foil)).toEqual([true, false]);
  });

  it("refuses an answer without products", () => {
    expect(() => parseBlueprintOffers({})).toThrow(/no products/);
  });

  it("gives the seller's price in EUR: price_cents only when price_currency is EUR, else the non-layered EUR text", () => {
    const base = answer.products[0];
    const usd = { ...base, price_cents: 270, price_currency: "USD", price: { ...base.price, currency: "EUR", non_layered_price_formatted: "€2.81" } };
    const eur = { ...base, price_cents: 395, price_currency: "EUR" };
    const noEur = { ...base, price_cents: 300, price_currency: "USD", price: { ...base.price, currency: "USD", non_layered_price_formatted: "$3.00" } };
    const noPrice = { ...base, price_cents: 100, price_currency: "USD", price: null };
    const missing = { ...base, price_cents: undefined, price_currency: "EUR", price: undefined };
    expect(parseBlueprintOffers({ products: [usd, eur, noEur, noPrice, missing] }).map((o) => o.price)).toEqual(["2.81", "3.95"]);
  });

  it("skips the products of sellers on vacation (not buyable)", () => {
    const base = answer.products[0];
    expect(parseBlueprintOffers({ products: [{ ...base, on_vacation: true }, base] })).toHaveLength(1);
  });

  it("reads sealed products (only <game>_language in properties_hash) for a sealed want", () => {
    const base = answer.products[0];
    const sealed = (slug: string, cents: number, lang: string) => ({
      ...base, price_cents: cents, price_currency: "EUR", properties_hash: { mtg_language: lang }, user: { ...base.user, slug },
    });
    const out = parseBlueprintOffers({ products: [sealed("a", 9000, "it"), sealed("b", 8500, "it"), sealed("c", 8000, "en")] });
    expect(out[0]).toEqual({ seller: "a", price: "90.00", condition: "", language: "IT", foil: false, quantity: base.quantity });
    expect(lowestOffer(out, { condition: "NM", language: "IT", foil: false, sealed: true }, "me")).toEqual({ price: "85.00", offers: 2 });
  });

  it("gives the lowest EUR seller price of the matching rows (the page is sorted by the layered price), own seller out", () => {
    expect(lowestOffer(offers, near, "nobody")).toEqual({ price: "2.81", offers: 5 });
    // seller22 holds the cheapest one: it is this user's own product
    expect(lowestOffer(offers, near, "seller22")).toEqual({ price: "2.82", offers: 4 });
    expect(lowestOffer(offers, { ...near, foil: true }, "nobody")).toEqual({ price: null, offers: 0 });
  });

  it("compares numbers, not the page order", () => {
    const rows: Offer[] = [
      { seller: "a", price: "4.00", condition: "NM", language: "EN", foil: false, quantity: 1 },
      { seller: "b", price: "3.02", condition: "NM", language: "EN", foil: false, quantity: 1 },
    ];
    expect(lowestOffer(rows, near, "x").price).toBe("3.02");
  });
});
