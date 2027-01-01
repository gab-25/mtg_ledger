import {
  catalogSearch,
  collectionSearch,
  decimal,
  enumList,
  locationsSearch,
  ordering,
  ordersSearch,
  repricingPreviewSearch,
  repricingRunSearch,
  saleSearch,
  syncSearch,
} from "./schemas";

describe("schema helpers", () => {
  it("enumList keeps the allowed values", () => {
    const list = enumList(["a", "b"]);
    expect(list.parse("x,b,a")).toBe("b,a");
    expect(list.parse("x")).toBeUndefined();
    expect(list.parse(undefined)).toBeUndefined();
    expect(list.parse(5)).toBeUndefined();
  });

  it("decimal accepts numbers only", () => {
    expect(decimal.parse("abc")).toBeUndefined();
    expect(decimal.parse("-5.5")).toBe("-5.5");
    expect(decimal.parse("12")).toBe("12");
    expect(decimal.parse(undefined)).toBeUndefined();
  });

  it("ordering accepts the keys, either way", () => {
    const order = ordering(["price"]);
    expect(order.parse("-price")).toBe("-price");
    expect(order.parse("price")).toBe("price");
    expect(order.parse("-x")).toBeUndefined();
  });
});

describe("table schemas", () => {
  it("collection takes lists, ranges and dates", () => {
    expect(
      collectionSearch.parse({
        cond: "NM,zz", lang: "IT", foil: "1,0", location: "A1,B2", qty_min: "2", cost_max: "x", added_from: "2026-01-02",
        added_to: "nope", ordering: "-margin", view: "below_market",
      }),
    ).toMatchObject({
      view: "all", cond: "NM", lang: "IT", foil: "1,0", location: "A1,B2", qty_min: "2", cost_max: undefined,
      added_from: "2026-01-02", added_to: undefined, ordering: "-margin",
    });
    // The prices against the market moved to the Listings: their params are dropped here.
    expect(collectionSearch.parse({ ordering: "-vs_market", vs_market_max: "-5", market_min: "1" }))
      .toEqual({ view: "all" });
  });

  it("keeps the old catalog ordering, with the Scryfall price and without the old trend", () => {
    expect(catalogSearch.parse({ ordering: "year" }).ordering).toBe("year");
    expect(catalogSearch.parse({ ordering: "-stock" }).ordering).toBe("-stock");
    expect(catalogSearch.parse({ ordering: "-price" }).ordering).toBe("-price");
    expect(catalogSearch.parse({ ordering: "-trend" }).ordering).toBeUndefined();
  });

  it("listings take a status list", () => {
    expect(saleSearch.parse({ status: "to_publish,sold,zz" })).toMatchObject({ status: "to_publish,sold" });
  });

  it("stale_market_search_param_is_dropped", () => {
    // a `?market=` left in a saved URL or view is not part of the validated search
    expect(saleSearch.parse({ status: "sold", market: "cm" })).not.toHaveProperty("market");
    expect(syncSearch.parse({ market: "cm", service: "cm" })).not.toHaveProperty("market");
    expect(syncSearch.parse({ market: "cm", service: "cm" })).not.toHaveProperty("service");
  });

  it("orders keep the tab and add the columns", () => {
    expect(ordersSearch.parse({ stage: "packed", country: "it,de", ordering: "-paid" })).toMatchObject({
      tab: "to_pack", stage: "packed", country: "it,de", ordering: "-paid",
    });
  });

  it("new route schemas exist", () => {
    expect(locationsSearch.parse({ ordering: "-free", used_min: "3" })).toMatchObject({ ordering: "-free", used_min: "3" });
    expect(syncSearch.parse({ q: "x", ordering: "name" })).toMatchObject({ q: "x", ordering: "name" });
    expect(repricingPreviewSearch.parse({ blocked: "1", old_min: "1.5" })).toMatchObject({ blocked: "1", old_min: "1.5" });
    // a `market` left in an old URL is dropped
    expect(repricingPreviewSearch.parse({ market: "ct" })).not.toHaveProperty("market");
    expect(repricingRunSearch.parse({ market: "ct" })).not.toHaveProperty("market");
    expect(repricingRunSearch.parse({ rule: "Floor", page: "2" })).toMatchObject({ rule: "Floor", page: 2 });
  });
});
