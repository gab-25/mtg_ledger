import { describe, expect, it } from "vitest";
import {
  BULK_MAX_AMOUNT,
  BULK_MAX_ROWS,
  URLS,
  amountArgs,
  bulkFields,
  directEditFields,
  isInvalidFormMessage,
  parseBulkAnswer,
  parseBulkExpansions,
  parseBulkPage,
  parseCmToken,
  cmPrice,
  conditionFromCm,
  countryCodeFromCm,
  editFields,
  formAction,
  formData,
  languageFromCm,
  parseAjaxResponse,
  parseAlerts,
  parseAmountArgsPrefix,
  parseCmDate,
  parseCmMoney,
  parseOffersCategories,
  parseOffersPage,
  parseOrderCommission,
  parseOrderPage,
  parsePagination,
  parseProductInfo,
  parseProductOffers,
  parseSalesList,
  parseSearchHits,
  parseSearchPage,
  parseUsername,
} from "../src/markets/cardmarket/format";
import { fixture, html } from "./helpers";

describe("Cardmarket offers (real pages)", () => {
  it("lists the categories with offers", () => {
    expect(parseOffersCategories(html(fixture("cardmarket/offers-index.html")))).toEqual(["Singles"]);
  });

  it("parses the rows of an offers page", () => {
    const doc = html(fixture("cardmarket/offers-singles.html"));
    expect(parseOffersPage(doc)).toEqual([{
      market_listing_id: "2212569958", cm_product_id: 319744, name: "Llanowar Elves", set_code: "DOM", collector_number: "",
      condition: "NM", language: "EN", foil: false, quantity: 1, price: "99.00",
    }]);
    expect(parsePagination(doc)).toEqual({ page: 1, pages: 2 });
    expect(parseOffersPage(html(fixture("cardmarket/offers-singles-2.html")))).toEqual([{
      market_listing_id: "2212570001", cm_product_id: 576041, name: "Ragavan, Nimble Pilferer", set_code: "MH2", collector_number: "",
      condition: "LP", language: "IT", foil: true, quantity: 3, price: "1234.50",
    }]);
    expect(parsePagination(html("<p>nothing</p>"))).toEqual({ page: 1, pages: 1 });
  });

  it("builds the +/- quantity args from the page's prefix", () => {
    const prefix = parseAmountArgsPrefix(fixture("cardmarket/offers-singles.html"))!;
    expect(prefix.startsWith("%23%11%10%0C")).toBe(true);
    expect(parseAmountArgsPrefix("<html></html>")).toBeNull();
    // the real request of a "-1" click on this article
    expect(amountArgs(prefix, "2212569958", -1)).toBe(`${prefix}eyJzaG93VXNlck9mZmVyc1JvdyI6IjEiLCJzaWduIjoiLTEiLCJpZEFydGljbGUiOiIyMjEyNTY5OTU4IiwiYW1vdW50IjoiMSJ9`);
  });

  it("reads AJAX answers", () => {
    expect(parseAjaxResponse(fixture("cardmarket/ajax-edit-ok.xml"))).toEqual({ ok: true, message: "Your request was executed successfully" });
    expect(parseAjaxResponse(fixture("cardmarket/ajax-amount-ok.xml"))).toEqual({ ok: true, message: null });
    expect(parseAjaxResponse(fixture("cardmarket/ajax-amount-removed.xml"))).toEqual({ ok: true, message: null });
    expect(parseAjaxResponse(fixture("cardmarket/logged-out.html")).ok).toBe(false);
  });

  it("fills the edit form", () => {
    const a = { price: 98.5, language: "EN", condition: "M", foil: false, comment: "" };
    expect(editFields({ ...a, copies: 2, foil: true })).toEqual({ condition: "MT", idLanguage: "1", price: "98,50", comments: "", editAmount: "2", isFoil: "on" });
    expect(() => editFields({ ...a, copies: 1, language: "XX" })).toThrow('Language "XX"');
    expect(() => cmPrice("0")).toThrow("Invalid price");
  });

  it("posts the real sell form to its action", () => {
    const doc = html(fixture("cardmarket/product-page.html"));
    const form = doc.querySelector<HTMLFormElement>("form#ListProductForm")!;
    expect(formData(form).get("__cmtkn")).toBe("tok-list-1");
    expect(formAction(form, URLS.product("mtg", 319744))).toBe("https://www.cardmarket.com/en/Magic/PostGetAction/Article_ListProduct");
  });
});

describe("Cardmarket codes", () => {
  it("round-trips codes", () => {
    expect(conditionFromCm("MT")).toBe("M");
    expect(conditionFromCm("light played")).toBe("LP");
    expect(languageFromCm("6")).toBe("ZHS");
    expect(languageFromCm("Italian")).toBe("IT");
  });

  it("turns a shipping country name into its ISO code, or none", () => {
    expect(countryCodeFromCm("France")).toBe("FR");
    expect(countryCodeFromCm(" united kingdom ")).toBe("GB");
    expect(countryCodeFromCm("The Netherlands")).toBe("NL");
    expect(countryCodeFromCm("Czechia")).toBe("CZ");
    expect(countryCodeFromCm("Atlantis")).toBe("");
    expect(countryCodeFromCm("")).toBe("");
  });
});

describe("Cardmarket pages", () => {
  it("reads the logged-in username, or none", () => {
    expect(parseUsername(html(fixture("cardmarket/offers-index.html")))).toBe("LedgerShop");
    expect(parseUsername(html(fixture("cardmarket/logged-out.html")))).toBeNull();
  });

  it("reads alerts", () => {
    expect(parseAlerts(html(fixture("cardmarket/list-done.html")))).toEqual({ success: "Your item(s) have been listed!", error: null });
    expect(parseAlerts(html(fixture("cardmarket/list-refused.html")))).toEqual({ success: null, error: "The price must be at least 0,02 €." });
  });

  it("lists order ids of a sales page", () => {
    expect(parseSalesList(html(fixture("cardmarket/sales-paid.html")))).toEqual(["1172001", "1172002"]);
  });

  it("parses a paid order", () => {
    const order = parseOrderPage(html(fixture("cardmarket/order-paid.html")), "1172001", "paid");
    expect(order).toEqual({
      market_order_id: "1172001", state: "paid", buyer_username: "buyer_anna", buyer_name: "Anna Bianchi",
      ship_name: "Anna Bianchi", ship_street: "Via Po 12, c/o Studio Rossi", ship_zip: "10123", ship_city: "Torino",
      ship_province: "", ship_country: "Italy", ship_country_code: "IT", ship_note: "",
      shipping_method: "Posta Raccomandata", tracked: true, tracking_code: "",
      paid_at: "2026-11-21T14:03:00+01:00", sent_at: null,
      items_total: "48.00", shipping_cost: "3.30", market_fee: null, total: "51.30", net: null, currency: "EUR",
      items: [
        { market_item_id: "1172001-1001234567", market_listing_id: "1001234567", name: "Ragavan, Nimble Pilferer",
          expansion: "Modern Horizons 2", condition: "NM", language: "EN", foil: false, quantity: 1, price: "40.00" },
        { market_item_id: "1172001-1001234570", market_listing_id: "1001234570", name: "Counterspell",
          expansion: "Dominaria Remastered", condition: "EX", language: "IT", foil: true, quantity: 2, price: "4.00" },
      ],
    });
  });

  it("parses a sent order (real page, untracked)", () => {
    const order = parseOrderPage(html(fixture("cardmarket/order-sent.html")), "1172002", "sent");
    expect(order).toEqual({
      market_order_id: "1172002", state: "sent", buyer_username: "buyer_marie", buyer_name: "Marie Dupont",
      ship_name: "Marie Dupont", ship_street: "12, Rue des Lilas", ship_zip: "76000", ship_city: "ROUEN",
      ship_province: "", ship_country: "France", ship_country_code: "FR", ship_note: "",
      shipping_method: "Postapriority Internazionale - Ufficio Postale", tracked: false, tracking_code: "",
      paid_at: "2026-12-09T15:43:00+01:00", sent_at: "2026-12-11T09:05:00+01:00",
      items_total: "3.75", shipping_cost: "4.88", market_fee: null, total: "8.63", net: null, currency: "EUR",
      items: [
        { market_item_id: "1172002-2221069899", market_listing_id: "2221069899", name: "Snow-Covered Plains",
          expansion: "Modern Horizons", condition: "GD", language: "EN", foil: false, quantity: 5, price: "0.60" },
        { market_item_id: "1172002-2221069894", market_listing_id: "2221069894", name: "Snow-Covered Forest",
          expansion: "Modern Horizons", condition: "GD", language: "EN", foil: false, quantity: 7, price: "0.10" },
        { market_item_id: "1172002-2221069883", market_listing_id: "2221069883",
          name: "Brigid, Clachan's Heart // Brigid, Doun's Mind", expansion: "Lorwyn Eclipsed", condition: "NM",
          language: "EN", foil: false, quantity: 1, price: "0.05" },
      ],
    });
  });

  describe("order commission (real transactions page)", () => {
    const page = () => html(fixture("cardmarket/transactions-order.html"));
    /** A copy of the page's commission row with another subcategory and amount. */
    const addRow = (doc: Document, subcategory: string, amount: string) => {
      const commission = [...doc.querySelectorAll("#TransactionDetails tbody tr")]
        .find((tr) => tr.querySelector("td:nth-child(5)")?.textContent?.trim() === "Commissions")!;
      const row = commission.cloneNode(true) as Element;
      row.querySelector("td:nth-child(5)")!.textContent = subcategory;
      row.querySelector("td.text-end span")!.textContent = amount;
      commission.parentElement!.append(row);
      return commission;
    };

    it("URL of an order's transactions", () => {
      expect(URLS.orderTransactions("mtg", "1")).toBe("https://www.cardmarket.com/en/Magic/Account/Transactions/Details?referenceId=1");
    });

    it("reads the commission of the order, not the sale nor another order's", () => {
      expect(parseOrderCommission(page(), "1172002")).toBe("0.23");
      expect(parseOrderCommission(page(), "999")).toBeNull();
    });

    it("no commission row: null", () => {
      const doc = page();
      addRow(doc, "Sales", "1,00 €").remove(); // drops the commission row, keeps the sales ones
      expect(parseOrderCommission(doc, "1172002")).toBeNull();
    });

    it("reverted commission is 0", () => {
      const reverted = page();
      addRow(reverted, "Revert Commission", "0,23 €");
      expect(parseOrderCommission(reverted, "1172002")).toBe("0.00");
      const refunded = page();
      addRow(refunded, "Commission Refunds", "0,30 €");
      expect(parseOrderCommission(refunded, "1172002")).toBe("0.00");
      const partial = page();
      addRow(partial, "Commission Refunds", "0,10 €");
      expect(parseOrderCommission(partial, "1172002")).toBe("0.13");
    });
  });

  it("parses money and dates", () => {
    expect(parseCmMoney("12,34 €")).toBe("12.34");
    expect(parseCmMoney("€ 1,234.5")).toBe("1234.50");
    expect(parseCmMoney("1.234 €")).toBe("1234.00");
    expect(parseCmMoney("—")).toBeNull();
    expect(parseCmDate("05.01.2026")).toBe("2026-01-05T00:00:00+01:00");
    expect(parseCmDate("03.07.2026 18:45")).toBe("2026-07-03T18:45:00+02:00");
    expect(conditionFromCm("4")).toBe("GD");
    expect(parseCmDate("no date")).toBeNull();
  });
});

describe("Cardmarket product search (real pages)", () => {
  const rows = (name: string) => parseSearchPage(html(fixture(`cardmarket/${name}`)));

  it("search URL as Cardmarket's pager writes it", () => {
    expect(URLS.search("mtg", "Lightning Bolt", 2)).toBe("https://www.cardmarket.com/en/Magic/Products/Search?searchString=Lightning+Bolt&mode=list&site=2");
    expect(URLS.search("yugioh", "Dark Magician")).toBe("https://www.cardmarket.com/en/YuGiOh/Products/Search?searchString=Dark+Magician&mode=list");
  });

  it("reads hits and the 30 rows of a list-mode search", () => {
    expect(parseSearchHits(html(fixture("cardmarket/search-dark-magician.html")))).toBe(299);
    expect(parseSearchHits(html("<p>nothing</p>"))).toBeNull();
    expect(rows("search-lightning-bolt.html")).toHaveLength(30);
    expect(rows("search-lightning-bolt.html")[1]).toEqual({ productId: 241866, name: "Lightning Bolt", expansion: "Magic 2011",
      path: "/en/Magic/Products/Singles/Magic-2011/Lightning-Bolt", number: "149", rarity: "Common" });
    expect(rows("search-lightning-bolt.html")[0]).toMatchObject({ productId: 6061, expansion: "Fourth Edition", number: "" });
    expect(rows("search-pikachu.html")[0]).toMatchObject({ name: "Pikachu (JU 60)", number: "60", expansion: "Jungle" });
    expect(rows("search-dark-magician.html")[3]).toMatchObject({ productId: 706624, name: "Dark Magician (V.1 - Ultra Rare)", number: "LC01-005", rarity: "Ultra Rare" });
  });

  it("sealed rows link outside /Singles/ and have no rarity or number", () => {
    expect(rows("search-evolving-skies-booster-box.html").map((r) => [r.productId, r.path, r.rarity, r.number])).toEqual([
      [568765, "/en/Pokemon/Products/Booster-Boxes/Evolving-Skies-Booster-Box", "", ""],
      [574435, "/en/Pokemon/Products/Booster-Boxes/Evolving-Skies-Booster-Box-18-Boosters", "", ""],
      [668177, "/en/Pokemon/Products/Booster-Boxes/Evolving-Skies-6-Booster-Box-Case", "", ""],
    ]);
  });

  it("reads a product page as a search row", () => {
    expect(parseProductInfo(html(fixture("cardmarket/product-lc01-dark-magician.html")), "https://www.cardmarket.com/x")).toEqual({
      productId: 706624, name: "Dark Magician (V.1 - Ultra Rare)", expansion: "Legendary Collection: 25th Anniversary Edition",
      path: "/en/YuGiOh/Products/Singles/Legendary-Collection-25th-Anniversary-Edition/Dark-Magician-V1-Ultra-Rare", number: "LC01-005", rarity: "Ultra Rare" });
    expect(parseProductInfo(html(fixture("cardmarket/product-m11-lightning-bolt.html")), "x")).toMatchObject({ productId: 241866, number: "149", expansion: "Magic 2011" });
    expect(parseProductInfo(html(fixture("cardmarket/product-ssh-pikachu.html")), "x")).toMatchObject({ productId: 436459, number: "65", expansion: "Sword & Shield" });
    expect(parseProductInfo(html(fixture("cardmarket/product-dupo-dark-magician.html")), "x")).toMatchObject({ expansion: "Duel Power" });
    expect(parseProductInfo(html("<h1>Nothing</h1>"), "x")).toBeNull();
  });
});

describe("Cardmarket bulk listing (real pages and answers)", () => {
  const bulkPage = () => html(fixture("cardmarket/bulk-listing-page.html"));
  const bulkIndex = () => html(fixture("cardmarket/bulk-listing-index.html"));

  it("reads an expansion's products, 100 per page, with names telling versions apart", () => {
    const rows = parseBulkPage(bulkPage());
    expect(rows).toHaveLength(81);
    expect(rows[80]).toEqual({ productId: 777726, name: "Forest (V.4)", path: "/en/Magic/Products/Singles/Bloomburrow/Forest-V4", rarity: "Land" });
    expect(parsePagination(bulkPage())).toEqual({ page: 3, pages: 3 });
    expect(parseCmToken(bulkPage())).toBe("REDACTED");
  });

  it("reads the expansions of the game, and has no token without an expansion", () => {
    const options = parseBulkExpansions(bulkIndex());
    expect(options).toContainEqual({ id: 5658, name: "Bloomburrow" });
    expect(new Set(options.map((o) => o.id)).size).toBe(options.length);
    expect(parseCmToken(bulkIndex())).toBeNull();
  });

  it("builds the bulk rows' fields, foil only when set", () => {
    const fields = bulkFields([
      { productId: 778509, quantity: 3, price: "12.5", language: "IT", condition: "EX", foil: true, comment: "x" },
      { productId: 6061, quantity: 1, price: 2, language: "EN", condition: "NM", foil: false, comment: "" },
    ]);
    expect(fields).toEqual([
      ["idProduct[0]", "778509"], ["idLanguage[0]", "5"], ["idCondition[0]", "3"], ["comments[0]", "x"], ["amount[0]", "3"], ["price[0]", "12.50"], ["isFoil[0]", "on"],
      ["idProduct[1]", "6061"], ["idLanguage[1]", "1"], ["idCondition[1]", "2"], ["comments[1]", ""], ["amount[1]", "1"], ["price[1]", "2.00"],
    ]);
    const row = { productId: 1, quantity: 1, price: 1, language: "EN", condition: "NM", foil: false, comment: "" };
    expect(() => bulkFields(Array.from({ length: BULK_MAX_ROWS + 1 }, () => row))).toThrow(/at most 100/);
    expect(() => bulkFields([{ ...row, quantity: BULK_MAX_AMOUNT + 1 }])).toThrow(/at most 32/);
    expect(() => bulkFields([{ ...row, quantity: 0 }])).toThrow(/at least 1/);
  });

  it("reads the articles a bulk listing created (a foil one)", () => {
    const answer = parseBulkAnswer(fixture("cardmarket/ajax-bulk-ok.xml"));
    expect(answer.ok).toBe(true);
    expect(answer.rows).toHaveLength(1);
    expect(answer.rows[0]).toMatchObject({ market_listing_id: "2215315667", cm_product_id: 778509, condition: "NM", language: "EN", foil: true, quantity: 1, price: "99.00" });
  });

  it("reads a partly refused bulk listing: an error, and the articles still created", () => {
    const answer = parseBulkAnswer(fixture("cardmarket/ajax-bulk-partial.xml"));
    expect(answer.ok).toBe(false);
    expect(answer.message).toContain("Lightning Bolt: This product does not exist as specified");
    expect(answer.rows.map((r) => [r.market_listing_id, r.cm_product_id, r.foil])).toEqual([["2215315529", 778509, false]]);
  });

  it("tells an expired form (no or stale token) from other refusals", () => {
    const answer = parseBulkAnswer(fixture("cardmarket/ajax-bulk-invalid-form.xml"));
    expect(answer).toMatchObject({ ok: false, rows: [] });
    expect(isInvalidFormMessage(answer.message)).toBe(true);
    expect(isInvalidFormMessage("Il form non è più valido. Riprova un'altra volta.")).toBe(true);
    expect(isInvalidFormMessage("Lightning Bolt: This product does not exist as specified.")).toBe(false);
    expect(isInvalidFormMessage(null)).toBe(false);
  });

  it("edits an article directly: the edit fields plus its id; the answer is a success", () => {
    expect(directEditFields("2215315529", { copies: 1, price: "98", language: "EN", condition: "NM", foil: false, comment: "test" })).toEqual({
      idArticle: "2215315529", condition: "NM", idLanguage: "1", price: "98,00", comments: "test", editAmount: "1",
    });
    expect(parseAjaxResponse(fixture("cardmarket/ajax-edit-direct-ok.xml"))).toEqual({ ok: true, message: "Your request was executed successfully" });
  });

  it("builds the bulk listing URLs", () => {
    expect(URLS.bulkListing("mtg")).toBe("https://www.cardmarket.com/en/Magic/Stock/ListingMethods/BulkListing");
    expect(URLS.bulkListing("mtg", 5658)).toBe("https://www.cardmarket.com/en/Magic/Stock/ListingMethods/BulkListing?idExpansion=5658&idRarity=&sortBy=number");
    expect(URLS.bulkListing("mtg", 5658, 2)).toBe("https://www.cardmarket.com/en/Magic/Stock/ListingMethods/BulkListing?idExpansion=5658&idRarity=&sortBy=number&site=2");
  });
});

describe("Cardmarket product offers (real pages, logged out)", () => {
  it("builds the filtered product URL: language, minimum condition, foil or not, never signed nor altered", () => {
    expect(URLS.productOffers("mtg", 12345, { language: "EN", condition: "NM", foil: false })).toBe(
      "https://www.cardmarket.com/en/Magic/Products?idProduct=12345&language=1&minCondition=2&isFoil=N&isSigned=N&isAltered=N",
    );
    expect(URLS.productOffers("mtg", 12345, { language: "FR", condition: "LP", foil: true })).toBe(
      "https://www.cardmarket.com/en/Magic/Products?idProduct=12345&language=2&minCondition=5&isFoil=Y&isSigned=N&isAltered=N",
    );
    expect(URLS.productOffers("pokemon", 7, { language: "IT", condition: "NM", foil: false, sealed: true })).toBe(
      "https://www.cardmarket.com/en/Pokemon/Products?idProduct=7&language=5",
    );
    expect(() => URLS.productOffers("mtg", 1, { language: "XX", condition: "NM", foil: false })).toThrow(/language/);
  });

  it("reads the offers of a product page (4ED Lightning Bolt, English, NM or better)", () => {
    const offers = parseProductOffers(html(fixture("cardmarket/product-offers.html")));
    expect(offers).toHaveLength(50);
    expect(offers[0]).toEqual({ seller: "seller1", price: "1.50", condition: "NM", language: "EN", foil: false, quantity: 1 });
    expect(offers[1]).toEqual({ seller: "seller2", price: "1.80", condition: "NM", language: "EN", foil: false, quantity: 3 });
    expect(offers[49]).toEqual({ seller: "seller48", price: "4.00", condition: "NM", language: "EN", foil: false, quantity: 6 });
    expect(offers.every((o) => !o.foil && o.language === "EN")).toBe(true);
  });

  it("reads foil offers (Bloomburrow Banishing Light, English, foil)", () => {
    const offers = parseProductOffers(html(fixture("cardmarket/product-offers-foil.html")));
    expect(offers).toHaveLength(50);
    expect(offers[0]).toEqual({ seller: "seller1", price: "0.02", condition: "NM", language: "EN", foil: true, quantity: 1 });
    expect(offers[5]).toEqual({ seller: "seller6", price: "0.03", condition: "NM", language: "EN", foil: true, quantity: 5 });
    expect(offers.every((o) => o.foil)).toBe(true);
  });

  it("a product page whose filter matches nothing has no offers", () => {
    const doc = html(fixture("cardmarket/product-offers.html"));
    for (const row of doc.querySelectorAll("div.article-row[id^='articleRow']")) row.remove();
    expect(parseProductOffers(doc)).toEqual([]);
  });

  it("refuses a page that is not a product page (no #FilterForm): a failed read, not 'no offers'", () => {
    expect(() => parseProductOffers(html("<html><body><p>No offers</p></body></html>"))).toThrow(/not a product page/);
    expect(() => parseProductOffers(html(fixture("cardmarket/search-lightning-bolt.html")))).toThrow(/not a product page/);
    expect(() => parseProductOffers(html(fixture("cardmarket/logged-out.html")))).toThrow(/not a product page/);
  });

  it("drops signed and altered offers (a row's attributes titled Signed / Altered)", () => {
    const doc = html(fixture("cardmarket/product-offers.html"));
    const rows = [...doc.querySelectorAll("div.article-row[id^='articleRow']")];
    const mark = (row: Element, title: string) => {
      const span = doc.createElement("span");
      span.setAttribute("title", title);
      row.querySelector(".product-attributes")!.appendChild(span);
    };
    mark(rows[0]!, "Signed");
    mark(rows[1]!, "Altered");
    const offers = parseProductOffers(doc);
    expect(offers).toHaveLength(48);
    expect(offers[0]!.seller).toBe("seller3");
  });
});
