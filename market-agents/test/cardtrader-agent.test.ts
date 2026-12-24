import { describe, expect, it } from "vitest";
import { CardTraderAgent, NOT_LOGGED_IN } from "../src/markets/cardtrader/agent";
import { IMPORT_POLL_GAP_MS, INDEX_SETTLE_MS, MAX_OFFER_PAGES, MIN_REQUEST_GAP_MS, type CtBlueprint } from "../src/markets/cardtrader/format";
import { fixture, html } from "./helpers";

type Route = { body: string; type?: string; status?: number; url?: string; headers?: Record<string, string> };

/** A www.cardtrader.com of fixtures, with a fake clock: sleeping advances it. */
function site(routes: Record<string, Route | Route[]>, tabPage = "home.html") {
  let clock = 0;
  const requests: Array<{ at: number; method: string; url: string; body?: BodyInit | null; headers: Record<string, string> }> = [];
  const fakeFetch = (async (input: RequestInfo | URL, init: RequestInit = {}) => {
    const url = String(input);
    const method = init.method ?? "GET";
    requests.push({ at: clock, method, url, body: init.body, headers: (init.headers ?? {}) as Record<string, string> });
    clock += 200; // network time
    const entry = routes[`${method} ${url.replace("https://www.cardtrader.com", "")}`];
    const route = Array.isArray(entry) ? entry.shift() : entry;
    if (!route) return new Response("<html>missing</html>", { status: 404 });
    const resp = new Response(route.status === 204 ? null : route.body, { status: route.status ?? 200, headers: { "content-type": route.type ?? "text/html", ...route.headers } });
    if (route.url) Object.defineProperty(resp, "url", { value: route.url });
    return resp;
  }) as typeof fetch;
  const agent = new CardTraderAgent({
    fetch: fakeFetch,
    document: html(tabPage === "" ? "<html><body></body></html>" : fixture(`cardtrader/${tabPage}`)),
    now: () => clock,
    sleep: async (ms) => {
      clock += ms;
    },
  });
  const paths = () => requests.map((r) => `${r.method} ${r.url.replace("https://www.cardtrader.com", "")}`);
  return { agent, requests, paths, clock: () => clock };
}

const page = (name: string): Route => ({ body: fixture(`cardtrader/${name}`) });
const json = (name: string): Route => ({ body: fixture(`cardtrader/${name}`), type: "application/json; charset=utf-8" });
const edit = { quantity: 2, price: "12.5", condition: "EX", language: "IT", foil: true, comment: "light wear", isProduct: false };
const form = (body: BodyInit | null | undefined) => body as FormData;

describe("CardTrader agent", () => {
  it("knows who is logged in from the tab's page, without a request", async () => {
    const { agent, requests } = site({});
    expect(await agent.handle({ cmd: "whoami" })).toEqual({ ok: true, value: { username: "ledgershop" } });
    expect(requests).toHaveLength(0);
  });

  it("reads the inventory from My items' JSON, page by page — at a human pace", async () => {
    const first = JSON.parse(fixture("cardtrader/inventory-page.json"));
    const { agent, requests, paths } = site({
      "GET /en-EU/users/ledgershop.json?game=1&page=1": { body: JSON.stringify({ ...first, products_last_page_reached: false }), type: "application/json" },
      "GET /en-EU/users/ledgershop.json?game=1&page=2": { body: JSON.stringify({ ...first, products: [{ ...first.products[0], id: 2 }] }), type: "application/json" },
    });
    const out = await agent.handle({ cmd: "readInventory", gameIds: [1] });
    expect(out.ok && (out.value as Array<{ market_listing_id: string }>).map((r) => r.market_listing_id)).toEqual(["474097907", "2"]);
    expect(paths()).toEqual(["GET /en-EU/users/ledgershop.json?game=1&page=1", "GET /en-EU/users/ledgershop.json?game=1&page=2"]);
    expect(requests[1]!.at - requests[0]!.at).toBeGreaterThanOrEqual(MIN_REQUEST_GAP_MS);
  });

  it("reads the inventory one game at a time (My items answers one game per request)", async () => {
    const first = JSON.parse(fixture("cardtrader/inventory-page.json"));
    const { agent, paths } = site({
      "GET /en-EU/users/ledgershop.json?game=1&page=1": json("inventory-page.json"),
      "GET /en-EU/users/ledgershop.json?game=18&page=1": { body: JSON.stringify({ ...first, products: [{ ...first.products[0], id: 7, game_id: 18 }] }), type: "application/json" },
    });
    const out = await agent.handle({ cmd: "readInventory", gameIds: [1, 18, 1] });
    expect(out.ok && (out.value as Array<{ market_listing_id: string }>).map((r) => r.market_listing_id)).toEqual(["474097907", "7"]);
    expect(paths()).toEqual(["GET /en-EU/users/ledgershop.json?game=1&page=1", "GET /en-EU/users/ledgershop.json?game=18&page=1"]);
  });

  it("reads no inventory without a game", async () => {
    const { agent, requests } = site({});
    expect(await agent.handle({ cmd: "readInventory", gameIds: [] })).toEqual({ ok: true, value: [] });
    expect(requests).toHaveLength(0);
  });

  it("reads products as they are now, with their tag (null when deleted)", async () => {
    const { agent } = site({ "GET /en-EU/products/474097907.json": json("product.json") });
    const out = await agent.handle({ cmd: "readProducts", productIds: ["474097907", "5"] });
    expect(out).toMatchObject({ ok: true, value: { "474097907": { market_listing_id: "474097907", price: "99.00", tag: "cardledger:test" }, "5": null } });
  });

  it("waits for the inventory index to settle when asked", async () => {
    const { agent, requests, clock } = site({ "GET /en-EU/users/ledgershop.json?game=1&page=1": json("inventory-page.json") });
    await agent.handle({ cmd: "readInventory", gameIds: [1], settle: true });
    expect(requests[0]!.at).toBeGreaterThanOrEqual(INDEX_SETTLE_MS);
    expect(clock()).toBeGreaterThan(0);
  });

  it("imports: uploads the CSV, names its columns (adding, never replacing), waits for the import to end", async () => {
    const { agent, requests, paths } = site({
      "GET /en-EU/product_imports/new": page("import-new.html"),
      "POST /en-EU/product_imports": { ...page("import-edit.html"), url: "https://www.cardtrader.com/en-EU/product_imports/9474248/edit" },
      "POST /en-EU/product_imports/9474248": page("import-processing.html"),
      "GET /en-EU/product_imports/9474248": [page("import-processing.html"), page("import-result.html")],
    });
    expect(await agent.handle({ cmd: "importProducts", gameId: 5, columns: ["mkm_id", "quantity"], csv: "mkm_id,quantity\r\n1,1\r\n" })).toEqual({
      ok: true, value: { message: "1 rows, 0 with errors, 0 with warnings, 1 items created", errors: 0 },
    });
    expect(paths()).toEqual([
      "GET /en-EU/product_imports/new", "POST /en-EU/product_imports", "POST /en-EU/product_imports/9474248",
      "GET /en-EU/product_imports/9474248", "GET /en-EU/product_imports/9474248",
    ]);
    const upload = form(requests[1]!.body);
    expect(upload.get("authenticity_token")).toBe("tok-ct-1");
    expect(await (upload.get("product_import[csv]") as File).text()).toBe("mkm_id,quantity\r\n1,1\r\n");
    const mapping = form(requests[2]!.body);
    expect(mapping.get("_method")).toBe("patch");
    expect(mapping.get("product_import[game_id]")).toBe("5");
    expect(mapping.get("product_import[replace_stock]")).toBe("false");
    expect(mapping.getAll("product_import[csv_column_names][]")).toEqual(["mkm_id", "quantity"]);
    expect(requests[3]!.at - requests[2]!.at).toBeGreaterThanOrEqual(IMPORT_POLL_GAP_MS);
  });

  it("edits a product as the edit panel does, with the page's CSRF token", async () => {
    const { agent, requests, paths } = site({
      "GET /en-EU/products/474097907.json": json("product.json"),
      "PATCH /en-EU/cards/1609/474097907.json": json("product-updated.json"),
    });
    expect(await agent.handle({ cmd: "updateProduct", productId: "474097907", blueprintId: 1609, ...edit })).toEqual({ ok: true, value: undefined });
    expect(paths()).toEqual(["GET /en-EU/products/474097907.json", "PATCH /en-EU/cards/1609/474097907.json"]);
    expect(requests[1]!.headers["X-CSRF-Token"]).toBe("csrf-ct-1");
    expect(JSON.parse(String(requests[1]!.body))).toEqual({
      authenticity_token: "csrf-ct-1",
      product: {
        graded: false, description: "light wear", tag: "", quantity: 2, price: "12.50", prop_condition: "Slightly Played",
        prop_mtg_language: "it", prop_mtg_foil: "true", prop_signed: "false", prop_altered: "false",
      },
    });
  });

  it("edits a product with one request when the inventory row's edit details are given", async () => {
    const { product } = JSON.parse(fixture("cardtrader/product.json"));
    const current = { blueprint_id: 1609, tag: product.tag ?? "", properties_hash: product.properties_hash };
    const { agent, requests, paths } = site({ "PATCH /en-EU/cards/1609/474097907.json": json("product-updated.json") });
    expect(await agent.handle({ cmd: "updateProduct", productId: "474097907", blueprintId: 1609, current, ...edit })).toEqual({ ok: true, value: undefined });
    expect(paths()).toEqual(["PATCH /en-EU/cards/1609/474097907.json"]);
    expect(JSON.parse(String(requests[0]!.body))).toEqual({
      authenticity_token: "csrf-ct-1",
      product: {
        graded: false, description: "light wear", tag: "", quantity: 2, price: "12.50", prop_condition: "Slightly Played",
        prop_mtg_language: "it", prop_mtg_foil: "true", prop_signed: "false", prop_altered: "false",
      },
    });
  });

  it("reads the CSRF token from a page at most once per run when the tab has none", async () => {
    const { agent, paths } = site({
      "GET /en-EU": page("home.html"),
      "DELETE /en-EU/cards/1609/1.json": { body: "", status: 204 },
      "DELETE /en-EU/cards/1609/2.json": { body: "", status: 204 },
    }, "");
    await agent.handle({ cmd: "deleteProduct", productId: "1", blueprintId: 1609 });
    await agent.handle({ cmd: "deleteProduct", productId: "2", blueprintId: 1609 });
    expect(paths()).toEqual(["GET /en-EU", "DELETE /en-EU/cards/1609/1.json", "DELETE /en-EU/cards/1609/2.json"]);
  });

  it("stops with a clear error when Cloudflare challenges a request", async () => {
    const { agent } = site({
      "GET /en-EU/users/ledgershop.json?game=1&page=1": { body: "<title>Just a moment...</title>", status: 403, headers: { "cf-mitigated": "challenge" } },
    });
    expect(await agent.handle({ cmd: "readInventory", gameIds: [1] })).toEqual({
      ok: false, error: "CardTrader asks you to confirm you're human: complete the check in the CardTrader tab, then sync again.",
    });
  });

  it("deletes a product, and reports CardTrader's refusal", async () => {
    const { agent, requests } = site({ "DELETE /en-EU/cards/1609/474097907.json": { body: "", status: 204 } });
    expect(await agent.handle({ cmd: "deleteProduct", productId: "474097907", blueprintId: 1609 })).toEqual({ ok: true, value: undefined });
    expect(requests[0]!.headers["X-CSRF-Token"]).toBe("csrf-ct-1");
    const refused = site({ "DELETE /en-EU/cards/1609/1.json": { body: '{"error":"Not yours"}', status: 403, type: "application/json" } });
    expect(await refused.agent.handle({ cmd: "deleteProduct", productId: "1", blueprintId: 1609 })).toEqual({
      ok: false, error: "CardTrader DELETE https://www.cardtrader.com/en-EU/cards/1609/1.json failed (403): Not yours",
    });
  });

  it("fails on a logged-out session (page or redirect)", async () => {
    const out = site({ "GET /en-EU/orders?order_as=seller&state=paid": page("logged-out.html") });
    expect(await out.agent.handle({ cmd: "listOrders", state: "paid" })).toEqual({ ok: false, error: NOT_LOGGED_IN });
    const redirected = site({
      "GET /en-EU/orders/1": { body: "<html></html>", url: "https://www.cardtrader.com/users/sign_in" },
    });
    expect(await redirected.agent.handle({ cmd: "readOrder", orderId: "1", state: "paid" })).toEqual({ ok: false, error: NOT_LOGGED_IN });
  });

  it("lists orders page by page until no new order shows up", async () => {
    const { agent, paths } = site({
      "GET /en-EU/orders?order_as=seller&state=sent": page("orders-paid.html"),
      "GET /en-EU/orders?order_as=seller&state=sent&page=2": page("orders-paid.html"),
    });
    expect(await agent.handle({ cmd: "listOrders", state: "sent" })).toEqual({ ok: true, value: ["880001", "880002"] });
    expect(paths()).toHaveLength(2);
  });

  it("reads an order and marks one shipped with its tracking code through the page's forms", async () => {
    const { agent, requests } = site({
      "GET /en-EU/orders/880001": [page("order-paid.html"), page("order-ship.html"), page("order-ship.html")],
      "POST /en-EU/orders/880001/tracking_code": page("import-result.html"),
      "POST /en-EU/orders/880001/ship": page("import-result.html"),
    });
    const order = await agent.handle({ cmd: "readOrder", orderId: "880001", state: "paid" });
    expect(order.ok && (order.value as { total: string }).total).toBe("51.30");
    expect(await agent.handle({ cmd: "markShipped", orderId: "880001", trackingCode: " RR123IT " })).toEqual({ ok: true, value: undefined });
    expect(requests.map((r) => r.method)).toEqual(["GET", "GET", "POST", "GET", "POST"]);
    expect(form(requests[2]!.body).get("order[tracking_code]")).toBe("RR123IT");
    expect(form(requests[2]!.body).get("_method")).toBe("patch");
    expect(form(requests[4]!.body).get("_method")).toBe("put");
  });

  it("uses the order page's JSON calls, with its CSRF token, when it has no forms", async () => {
    const { agent, requests, paths } = site({
      "GET /en-EU/orders/880001": page("order-paid.html"),
      "PUT /en-EU/orders/880001/tracking_code": { body: "{}", type: "application/json" },
      "PUT /en-EU/orders/880001/ship": { body: "{}", type: "application/json" },
    });
    expect(await agent.handle({ cmd: "markShipped", orderId: "880001", trackingCode: "RR9" })).toEqual({ ok: true, value: undefined });
    expect(paths()).toEqual(["GET /en-EU/orders/880001", "PUT /en-EU/orders/880001/tracking_code", "PUT /en-EU/orders/880001/ship"]);
    expect(requests[1]!.headers["X-CSRF-Token"]).toBe("csrf-order-1");
    expect(JSON.parse(String(requests[1]!.body))).toEqual({ tracking_code: "RR9" });

    const failing = site({
      "GET /en-EU/orders/880001": page("order-paid.html"),
      "PUT /en-EU/orders/880001/ship": { body: '{"error":"Order already shipped"}', status: 422, type: "application/json" },
    });
    expect(await failing.agent.handle({ cmd: "markShipped", orderId: "880001", trackingCode: "" })).toEqual({
      ok: false, error: "CardTrader PUT https://www.cardtrader.com/en-EU/orders/880001/ship failed (422): Order already shipped",
    });
  });

  it("downloads a game's blueprints once and returns only the named cards", async () => {
    const big = JSON.stringify([...JSON.parse(fixture("cardtrader/manasearch-blueprints.json")),
      ...Array.from({ length: 80_000 }, (_, i) => ({ rid: 1_000_000 + i, n: `Filler ${i} - ${i}/999`, c: 73, xx: "zz", x: "Filler", cn: String(i) }))]);
    const { agent, paths } = site({ "GET /en-EU/manasearch/5/blueprints.json?pool_items_locale=en": { body: big, type: "application/json" } });
    const out = await agent.handle({ cmd: "findBlueprints", gameId: 5, game: "pokemon", names: ["pikachu", "evolving skies booster box"] });
    expect(out.ok && (out.value as { rows: CtBlueprint[] }).rows.map((r) => r.rid).sort()).toEqual([111205, 111384, 118370, 121526, 129150, 161018, 317182, 406713, 413059, 413160, 413202].sort());
    expect(out.ok && (out.value as { singles: number[] }).singles).toEqual([73]);
    expect(paths()).toEqual(["GET /en-EU/manasearch/5/blueprints.json?pool_items_locale=en"]);
  });

  it("matches names that contain \" - \" themselves (Lorcana)", async () => {
    const rows = [{ rid: 1, n: "Elsa - Snow Queen - 42/204", c: 1, xx: "tfc", x: "The First Chapter", cn: "42" },
      { rid: 2, n: "Elsa - Spirit of Winter - 42/204", c: 1, xx: "tfc", x: "The First Chapter", cn: "42" }];
    const { agent } = site({ "GET /en-EU/manasearch/18/blueprints.json?pool_items_locale=en": { body: JSON.stringify(rows), type: "application/json" } });
    const out = await agent.handle({ cmd: "findBlueprints", gameId: 18, game: "lorcana", names: ["Elsa - Snow Queen"] });
    expect(out.ok && (out.value as { rows: CtBlueprint[] }).rows.map((r) => r.rid)).toEqual([1]);
  });

  it("asks the categories of a game whose singles category is not known", async () => {
    const rows = [{ rid: 1609, n: "Llanowar Elves", c: 1, xx: "dom", x: "Dominaria", cn: "168" }];
    const { agent, requests, paths } = site({ "GET /en-EU/manasearch/1/blueprints.json?pool_items_locale=en": { body: JSON.stringify(rows), type: "application/json" } });
    const out = await agent.handle({ cmd: "findBlueprints", gameId: 1, game: "mtg", names: ["llanowar elves"] });
    expect(out).toEqual({ ok: true, value: { rows: [{ rid: 1609, n: "Llanowar Elves", c: 1, xx: "dom", x: "Dominaria", cn: "168" }], singles: [] } });
    expect(paths()).toEqual(["GET /en-EU/manasearch/1/blueprints.json?pool_items_locale=en", "GET /en-EU/manasearch/1/categories.json?pool_items_locale=en"]);
    expect(requests[1]!.at - requests[0]!.at).toBeGreaterThanOrEqual(MIN_REQUEST_GAP_MS);

    const known = site({
      "GET /en-EU/manasearch/1/blueprints.json?pool_items_locale=en": { body: JSON.stringify(rows), type: "application/json" },
      "GET /en-EU/manasearch/1/categories.json?pool_items_locale=en": json("manasearch-categories.json"),
    });
    expect(await known.agent.handle({ cmd: "findBlueprints", gameId: 1, game: "mtg", names: ["llanowar elves"] })).toMatchObject({ ok: true, value: { singles: [1] } });
  });

  it("fails on blueprints of an unknown shape", async () => {
    const { agent } = site({ "GET /en-EU/manasearch/5/blueprints.json?pool_items_locale=en": { body: JSON.stringify({ products: [] }), type: "application/json" } });
    expect(await agent.handle({ cmd: "findBlueprints", gameId: 5, game: "pokemon", names: ["pikachu"] })).toEqual({ ok: false, error: "CardTrader blueprints have an unknown shape" });
  });

  it("reads the offers of a blueprint with one paced POST carrying the page's CSRF token", async () => {
    const { agent, requests, paths } = site({ "POST /en-EU/cards/36077/filter.json?page=1": json("blueprint-filter.json") });
    const out = await agent.handle({ cmd: "readOffers", blueprintId: 36077 });
    expect(out.ok && (out.value as unknown[]).length).toBe(98);
    expect(paths()).toEqual(["POST /en-EU/cards/36077/filter.json?page=1"]);
    expect(requests[0]!.headers).toMatchObject({ "X-CSRF-Token": expect.any(String), "X-Requested-With": "XMLHttpRequest", Accept: "application/json" });
    expect(requests[0]!.headers["X-CSRF-Token"]).not.toBe("");
  });

  // A filter.json page: products with CardTrader's properties, sorted by buyer price, 100 per page.
  const offersPage = (rows: Array<{ seller: string; cents: number; lang?: string; foil?: boolean }>, last: boolean): Route => ({
    type: "application/json",
    body: JSON.stringify({
      products_last_page_reached: last,
      products: rows.map((r) => ({
        price_cents: r.cents, price_currency: "EUR", quantity: 1, graded: false, on_vacation: false, user: { slug: r.seller },
        properties_hash: { condition: "Near Mint", mtg_language: r.lang ?? "en", mtg_foil: r.foil ?? false, signed: false, altered: false },
      })),
    }),
  });
  const itFoil = { condition: "NM", language: "IT", foil: true, sealed: false };

  it("reads further pages until every wanted copy has an offer of another seller", async () => {
    // VERIFIED (2026-12-11): an Italian foil copy had no offer in the first 100 (English non-foil, cheaper), only later.
    const { agent, paths } = site({
      "POST /en-EU/cards/7/filter.json?page=1": offersPage([{ seller: "a", cents: 5 }, { seller: "me", cents: 30, lang: "it", foil: true }], false),
      "POST /en-EU/cards/7/filter.json?page=2": offersPage([{ seller: "b", cents: 79, lang: "it", foil: true }], false),
      "POST /en-EU/cards/7/filter.json?page=3": offersPage([{ seller: "c", cents: 90, lang: "it", foil: true }], true),
    });
    const out = await agent.handle({ cmd: "readOffers", blueprintId: 7, wants: [itFoil], seller: "Me" });
    expect(out.ok && (out.value as Array<{ price: string }>).map((o) => o.price)).toEqual(["0.05", "0.30", "0.79"]);
    expect(paths()).toEqual(["POST /en-EU/cards/7/filter.json?page=1", "POST /en-EU/cards/7/filter.json?page=2"]);
  });

  it("stops at the last page, and after MAX_OFFER_PAGES", async () => {
    const short = site({ "POST /en-EU/cards/7/filter.json?page=1": offersPage([{ seller: "a", cents: 5 }], true) });
    expect(await short.agent.handle({ cmd: "readOffers", blueprintId: 7, wants: [itFoil], seller: "me" })).toMatchObject({ ok: true });
    expect(short.paths()).toEqual(["POST /en-EU/cards/7/filter.json?page=1"]);

    const routes: Record<string, Route> = {};
    for (let p = 1; p <= MAX_OFFER_PAGES + 2; p++) routes[`POST /en-EU/cards/7/filter.json?page=${p}`] = offersPage([{ seller: "a", cents: p }], false);
    const long = site(routes);
    expect(await long.agent.handle({ cmd: "readOffers", blueprintId: 7, wants: [itFoil], seller: "me" })).toMatchObject({ ok: true });
    expect(long.paths()).toHaveLength(MAX_OFFER_PAGES);
  });

  it("says so when logged out while reading offers", async () => {
    const { agent } = site({ "POST /en-EU/cards/1/filter.json?page=1": { body: "{}", url: "https://www.cardtrader.com/en-EU/users/sign_in" } });
    expect(await agent.handle({ cmd: "readOffers", blueprintId: 1 })).toEqual({ ok: false, error: NOT_LOGGED_IN });
  });
});
