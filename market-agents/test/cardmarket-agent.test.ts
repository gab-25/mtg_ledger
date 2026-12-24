import { describe, expect, it } from "vitest";
import { Agent } from "../src/markets/cardmarket/agent";
import { type CmSearch, MIN_REQUEST_GAP_MS } from "../src/markets/cardmarket/format";
import type { Offer } from "../src/markets/offers";
import { fixture, html } from "./helpers";

type Route = { body: string; type?: string; status?: number; url?: string; headers?: Record<string, string> };

/** A cardmarket.com of fixtures, with a fake clock: sleeping advances it. */
function site(routes: Record<string, Route | Route[]>, tabPage = "offers-index.html") {
  let clock = 0;
  const requests: Array<{ at: number; method: string; url: string; body?: FormData }> = [];
  const fakeFetch = (async (input: RequestInfo | URL, init: RequestInit = {}) => {
    const url = String(input);
    const method = init.method ?? "GET";
    requests.push({ at: clock, method, url, body: init.body as FormData | undefined });
    clock += 200; // network time
    const key = `${method} ${url.replace("https://www.cardmarket.com", "")}`;
    const entry = routes[key];
    const route = Array.isArray(entry) ? entry.shift() : entry;
    if (!route) return new Response("<html>missing</html>", { status: 404 });
    const resp = new Response(route.body, { status: route.status ?? 200, headers: { "content-type": route.type ?? "text/html", ...route.headers } });
    if (route.url) Object.defineProperty(resp, "url", { value: route.url }); // a followed redirect
    return resp;
  }) as typeof fetch;
  const agent = new Agent({
    fetch: fakeFetch,
    document: html(fixture(`cardmarket/${tabPage}`)),
    now: () => clock,
    sleep: async (ms) => {
      clock += ms;
    },
  });
  return { agent, requests };
}

const page = (name: string): Route => ({ body: fixture(`cardmarket/${name}`) });
const xml = (name: string): Route => ({ body: fixture(`cardmarket/${name}`), type: "text/xml;charset=UTF-8" });
const path = (r: { method: string; url: string }) => `${r.method} ${r.url.replace("https://www.cardmarket.com", "")}`;
const article = { price: "12.5", language: "IT", condition: "LP", foil: true, comment: "light wear" };
const bulkRow = (productId: number, foil: boolean) => ({ productId, quantity: 1, price: "99", language: "EN", condition: "NM", foil, comment: "test" });
/** The tab's page has no token: the agent reads the bulk listing page, then its first expansion's page. */
const tokenPages: Record<string, Route> = {
  "GET /en/Magic/Stock/ListingMethods/BulkListing": page("bulk-listing-index.html"),
  "GET /en/Magic/Stock/ListingMethods/BulkListing?idExpansion=1391&idRarity=&sortBy=number": page("bulk-listing-page.html"),
};
const tokenPaths = ["GET /en/Magic/Stock/ListingMethods/BulkListing", "GET /en/Magic/Stock/ListingMethods/BulkListing?idExpansion=1391&idRarity=&sortBy=number"];

describe("Cardmarket agent", () => {
  it("knows who is logged in from the tab's page, without a request", async () => {
    const { agent, requests } = site({});
    expect(await agent.handle({ cmd: "whoami" })).toEqual({ ok: true, value: { username: "LedgerShop" } });
    expect(requests).toHaveLength(0);
  });

  it("reads the stock from My Offers, category by category and page by page — at a human pace", async () => {
    const { agent, requests } = site({
      "GET /en/Magic/Stock/Offers": page("offers-index.html"),
      "GET /en/Magic/Stock/Offers/Singles": page("offers-singles.html"),
      "GET /en/Magic/Stock/Offers/Singles?site=2": page("offers-singles-2.html"),
    });
    const out = await agent.handle({ cmd: "readStock", game: "mtg" });
    expect(out.ok && (out.value as Array<{ market_listing_id: string }>).map((r) => r.market_listing_id)).toEqual(["2212569958", "2212570001"]);
    expect(requests.map(path)).toEqual([
      "GET /en/Magic/Stock/Offers",
      "GET /en/Magic/Stock/Offers/Singles",
      "GET /en/Magic/Stock/Offers/Singles?site=2",
    ]);
    for (let i = 1; i < requests.length; i++) {
      expect(requests[i]!.at - requests[i - 1]!.at).toBeGreaterThanOrEqual(MIN_REQUEST_GAP_MS);
    }
  });

  it("edits all copies of an article with one post (the session token read from a page first)", async () => {
    const { agent, requests } = site({
      ...tokenPages,
      "POST /en/Magic/AjaxAction/Article_EditSingleArticle": xml("ajax-edit-direct-ok.xml"),
    });
    expect(await agent.handle({ cmd: "editArticle", game: "mtg", articleId: "2212569958", copies: 1, ...article })).toEqual({
      ok: true, value: { message: "Your request was executed successfully" },
    });
    expect(requests.map(path)).toEqual([...tokenPaths, "POST /en/Magic/AjaxAction/Article_EditSingleArticle"]);
    expect(Object.fromEntries([...requests[2]!.body!.entries()].filter(([, v]) => typeof v === "string"))).toEqual({
      __cmtkn: "REDACTED", idArticle: "2212569958", showUserOffersRow: "1", originTable: "userOffers",
      condition: "LP", idLanguage: "5", price: "12,50", comments: "light wear", editAmount: "1", isFoil: "on",
    });
  });

  it("posts a bulk listing with the session token, in one request after the expansion's pages", async () => {
    const { agent, requests } = site({
      "GET /en/Magic/Stock/ListingMethods/BulkListing?idExpansion=5658&idRarity=&sortBy=number": page("bulk-listing-page.html"),
      "GET /en/Magic/Stock/ListingMethods/BulkListing?idExpansion=5658&idRarity=&sortBy=number&site=2": page("bulk-listing-page.html"),
      "GET /en/Magic/Stock/ListingMethods/BulkListing?idExpansion=5658&idRarity=&sortBy=number&site=3": page("bulk-listing-page.html"),
      "POST /en/Magic/AjaxAction/Article_BulkListProduct": xml("ajax-bulk-ok.xml"),
    });
    const read = await agent.handle({ cmd: "readBulkExpansion", game: "mtg", idExpansion: 5658 });
    expect(read.ok && (read.value as unknown[]).length).toBe(81); // the fixture's 81 products on each page, once
    const out = await agent.handle({ cmd: "bulkList", game: "mtg", rows: [bulkRow(778509, true), bulkRow(6061, false)] });
    expect(out.ok && out.value).toMatchObject({ ok: true, rows: [{ market_listing_id: "2215315667", foil: true }] });
    expect(requests.map(path).slice(3)).toEqual(["POST /en/Magic/AjaxAction/Article_BulkListProduct"]);
    const body = requests[3]!.body!;
    expect(body.get("__cmtkn")).toBe("REDACTED");
    expect(body.get("idProduct[1]")).toBe("6061");
    expect(body.get("isFoil[0]")).toBe("on");
    for (let k = 1; k < requests.length; k++) expect(requests[k]!.at - requests[k - 1]!.at).toBeGreaterThanOrEqual(MIN_REQUEST_GAP_MS);
  });

  it("reads a page with a token before the first post when it has none", async () => {
    const { agent, requests } = site({ ...tokenPages, "POST /en/Magic/AjaxAction/Article_BulkListProduct": xml("ajax-bulk-ok.xml") });
    const out = await agent.handle({ cmd: "bulkList", game: "mtg", rows: [bulkRow(778509, true)] });
    expect(out.ok && (out.value as { ok: boolean }).ok).toBe(true);
    expect(requests.map(path)).toEqual([...tokenPaths, "POST /en/Magic/AjaxAction/Article_BulkListProduct"]);
  });

  it("reads a fresh token once when Cardmarket says the form has expired", async () => {
    const twice = site({
      ...tokenPages,
      "GET /en/Magic/Stock/ListingMethods/BulkListing": [page("bulk-listing-index.html"), page("bulk-listing-index.html")],
      "GET /en/Magic/Stock/ListingMethods/BulkListing?idExpansion=1391&idRarity=&sortBy=number": [page("bulk-listing-page.html"), page("bulk-listing-page.html")],
      "POST /en/Magic/AjaxAction/Article_BulkListProduct": [xml("ajax-bulk-invalid-form.xml"), xml("ajax-bulk-ok.xml")],
    });
    const ok = await twice.agent.handle({ cmd: "bulkList", game: "mtg", rows: [bulkRow(778509, true)] });
    expect(ok.ok && (ok.value as { ok: boolean }).ok).toBe(true);
    expect(twice.requests.map(path)).toEqual([...tokenPaths, "POST /en/Magic/AjaxAction/Article_BulkListProduct", ...tokenPaths, "POST /en/Magic/AjaxAction/Article_BulkListProduct"]);

    const never = site({
      "GET /en/Magic/Stock/ListingMethods/BulkListing": [page("bulk-listing-index.html"), page("bulk-listing-index.html")],
      "GET /en/Magic/Stock/ListingMethods/BulkListing?idExpansion=1391&idRarity=&sortBy=number": [page("bulk-listing-page.html"), page("bulk-listing-page.html")],
      "POST /en/Magic/AjaxAction/Article_BulkListProduct": [xml("ajax-bulk-invalid-form.xml"), xml("ajax-bulk-invalid-form.xml")],
    });
    const out = await never.agent.handle({ cmd: "bulkList", game: "mtg", rows: [bulkRow(778509, true)] });
    expect(out.ok && out.value).toMatchObject({ ok: false, rows: [] });
    expect(never.requests.filter((r) => r.method === "POST")).toHaveLength(2);
  });

  it("reads a fresh token from a page, not the tab's own (stale) one, when the form has expired", async () => {
    const { agent, requests } = site({
      ...tokenPages,
      "POST /en/Magic/AjaxAction/Article_BulkListProduct": [xml("ajax-bulk-invalid-form.xml"), xml("ajax-bulk-ok.xml")],
    }, "bulk-listing-page.html");
    const out = await agent.handle({ cmd: "bulkList", game: "mtg", rows: [bulkRow(778509, true)] });
    expect(out.ok && (out.value as { ok: boolean }).ok).toBe(true);
    expect(requests.map(path)).toEqual(["POST /en/Magic/AjaxAction/Article_BulkListProduct", ...tokenPaths, "POST /en/Magic/AjaxAction/Article_BulkListProduct"]);
  });

  it("lists an article with the product page's sell form (sealed products)", async () => {
    const { agent, requests } = site({
      "GET /en/Magic/Products?idProduct=319744": { ...page("product-page.html"), url: "https://www.cardmarket.com/en/Magic/Products/Singles/Dominaria/Llanowar-Elves" },
      "POST /en/Magic/PostGetAction/Article_ListProduct": page("list-done.html"),
    });
    expect(await agent.handle({ cmd: "listArticle", game: "mtg", productId: 319744, quantity: 2, ...article })).toEqual({
      ok: true, value: { message: "Your item(s) have been listed!" },
    });
    expect(Object.fromEntries([...requests[1]!.body!.entries()].filter(([, v]) => typeof v === "string"))).toEqual({
      __cmtkn: "tok-list-1", idAddProduct: "319744", amount: "2", idLanguage: "5", idCondition: "5",
      comments: "light wear", price: "12,50", isFoil: "X",
    });
    const refused = site({
      "GET /en/Magic/Products?idProduct=319744": page("product-page.html"),
      "POST /en/Magic/PostGetAction/Article_ListProduct": page("list-refused.html"),
    });
    expect(await refused.agent.handle({ cmd: "listArticle", game: "mtg", productId: 319744, quantity: 1, ...article, foil: false })).toEqual({
      ok: false, error: "Cardmarket did not list product 319744: The price must be at least 0,02 €.",
    });
  });

  it("stops with a clear error when Cloudflare challenges a request", async () => {
    const { agent } = site({
      ...tokenPages,
      "POST /en/Magic/AjaxAction/Article_BulkListProduct": { body: "<!DOCTYPE html><title>Just a moment...</title>", status: 403, headers: { "cf-mitigated": "challenge" } },
    });
    const out = await agent.handle({ cmd: "bulkList", game: "mtg", rows: [bulkRow(778509, true)] });
    expect(out).toEqual({ ok: false, error: "Cardmarket asks you to confirm you're human: complete the check in the Cardmarket tab, then sync again." });
  });

  it("lists the game's expansions from the bulk listing page", async () => {
    const { agent } = site({ "GET /en/Magic/Stock/ListingMethods/BulkListing": page("bulk-listing-index.html") });
    const out = await agent.handle({ cmd: "bulkExpansions", game: "mtg" });
    expect(out.ok && out.value).toContainEqual({ id: 5658, name: "Bloomburrow" });
  });

  it("changes the quantity with the offers page's +/- action (args read from the page)", async () => {
    const { agent, requests } = site({
      "GET /en/Magic/Stock/Offers": page("offers-index.html"),
      "GET /en/Magic/Stock/Offers/Singles": page("offers-singles.html"),
      "POST /en/Magic/AjaxAction": [xml("ajax-amount-ok.xml"), xml("ajax-amount-ok.xml")],
    });
    expect(await agent.handle({ cmd: "changeAmount", game: "mtg", articleId: "2212569958", delta: -1 })).toEqual({ ok: true, value: { message: null } });
    expect(await agent.handle({ cmd: "changeAmount", game: "mtg", articleId: "2212569958", delta: 3 })).toEqual({ ok: true, value: { message: null } });
    expect(requests.map(path)).toEqual(["GET /en/Magic/Stock/Offers", "GET /en/Magic/Stock/Offers/Singles", "POST /en/Magic/AjaxAction", "POST /en/Magic/AjaxAction"]);
    const args = (i: number) => String(requests[i]!.body!.get("args"));
    expect(args(2).startsWith("%23%11%10%0C")).toBe(true);
    expect(JSON.parse(atob(args(2).split("%2A%2A%2A").pop()!))).toEqual({ showUserOffersRow: "1", sign: "-1", idArticle: "2212569958", amount: "1" });
    expect(JSON.parse(atob(args(3).split("%2A%2A%2A").pop()!))).toMatchObject({ sign: "1", amount: "3" });
  });

  it("fails a refused AJAX action and a logged-out session", async () => {
    const refused = site({
      ...tokenPages,
      "POST /en/Magic/AjaxAction/Article_EditSingleArticle": {
        body: `<?xml version="1.0" encoding="UTF-8"?><ajaxResponse><resultType>${btoa("error")}</resultType><systemMessage>${btoa("<div class='alert alert-danger'>Invalid price</div>")}</systemMessage></ajaxResponse>`,
        type: "text/xml",
      },
    });
    expect(await refused.agent.handle({ cmd: "editArticle", game: "mtg", articleId: "1", copies: 1, ...article })).toEqual({
      ok: false, error: "Cardmarket refused to edit article 1: Invalid price",
    });
    const out = site({ "GET /en/Magic/Orders/Sales/Paid": page("logged-out.html") });
    const res = await out.agent.handle({ cmd: "listOrders", game: "mtg", state: "Paid" });
    expect(res).toEqual({ ok: false, error: "Not logged in to Cardmarket: log in in this tab and sync again." });
  });

  it("lists sales page by page until no new order shows up", async () => {
    const { agent, requests } = site({
      "GET /en/Magic/Orders/Sales/Paid": page("sales-paid.html"),
      "GET /en/Magic/Orders/Sales/Paid?site=2": page("sales-paid.html"),
    });
    expect(await agent.handle({ cmd: "listOrders", game: "mtg", state: "Paid" })).toEqual({ ok: true, value: ["1172001", "1172002"] });
    expect(requests).toHaveLength(2);
  });

  it("reads an order and marks one shipped with its tracking number", async () => {
    const { agent, requests } = site({
      "GET /en/Magic/Orders/1172001": [page("order-paid.html"), page("order-ship.html"), page("order-ship.html")],
      "POST /en/Magic/PostGetAction/Order_SetTrackingNumber": page("list-done.html"),
      "POST /en/Magic/PostGetAction/Order_Send": page("list-done.html"),
    });
    const order = await agent.handle({ cmd: "readOrder", game: "mtg", orderId: "1172001", state: "paid" });
    expect(order.ok && (order.value as { total: string }).total).toBe("51.30");
    expect(await agent.handle({ cmd: "markShipped", game: "mtg", orderId: "1172001", trackingCode: "RR123IT" })).toEqual({ ok: true, value: undefined });
    expect(requests.map((r) => r.method)).toEqual(["GET", "GET", "POST", "GET", "POST"]);
    expect(requests[2]!.body!.get("trackingNumber")).toBe("RR123IT");
    expect(requests[4]!.body!.get("idOrder")).toBe("1172001");
  });

  it("reads an order's commission from its transactions", async () => {
    const { agent, requests } = site({
      "GET /en/Magic/Account/Transactions/Details?referenceId=1172002": page("transactions-order.html"),
    });
    expect(await agent.handle({ cmd: "readCommission", game: "mtg", orderId: "1172002" })).toEqual({ ok: true, value: "0.23" });
    expect(requests).toHaveLength(1);
  });

  const SEARCH = "GET /en/Pokemon/Products/Search?searchString=Pikachu&mode=list";

  it("reads every page of a search up to the hits, at a human pace", async () => {
    const routes: Record<string, Route> = { [SEARCH]: page("search-pikachu.html") };
    for (let p = 2; p <= 10; p++) routes[`${SEARCH}&site=${p}`] = page("search-pikachu.html"); // 297 hits → 10 pages
    const { agent, requests } = site(routes);
    const out = await agent.handle({ cmd: "searchProducts", game: "pokemon", name: "Pikachu" });
    expect(out.ok && (out.value as CmSearch)).toMatchObject({ hits: 297, complete: true });
    expect(requests).toHaveLength(10);
    requests.slice(1).forEach((r, i) => expect(r.at - requests[i]!.at).toBeGreaterThanOrEqual(MIN_REQUEST_GAP_MS));
  });

  it("stops after page 1 when the hits exceed the cap", async () => {
    const { agent, requests } = site({ [SEARCH]: { body: fixture("cardmarket/search-pikachu.html").replace("297 Hits", "301 Hits") } });
    expect(await agent.handle({ cmd: "searchProducts", game: "pokemon", name: "Pikachu" })).toEqual({ ok: true, value: { hits: 301, rows: [], complete: false } });
    expect(requests).toHaveLength(1);
  });

  it("a short last page ends the search", async () => {
    const { agent, requests } = site({ "GET /en/Pokemon/Products/Search?searchString=Evolving+Skies+Booster+Box&mode=list": page("search-evolving-skies-booster-box.html") });
    const out = await agent.handle({ cmd: "searchProducts", game: "pokemon", name: "Evolving Skies Booster Box" });
    expect(out.ok && (out.value as CmSearch).rows).toHaveLength(3);
    expect(requests).toHaveLength(1);
  });

  it("a search redirected to a product page gives that product", async () => {
    const url = "https://www.cardmarket.com/en/Magic/Products/Singles/Magic-2011/Lightning-Bolt";
    const { agent } = site({ "GET /en/Magic/Products/Search?searchString=Lightning+Bolt&mode=list": { body: fixture("cardmarket/product-m11-lightning-bolt.html"), url } });
    const out = await agent.handle({ cmd: "searchProducts", game: "mtg", name: "Lightning Bolt" });
    expect(out.ok && (out.value as CmSearch)).toMatchObject({ hits: 1, complete: true, rows: [{ productId: 241866 }] });
  });
  // The fixtures were captured logged out: without the login forms they read as a logged-in page.
  const loggedIn = (name: string): Route => ({ body: fixture(`cardmarket/${name}`).replaceAll("User_Login", "User_Logout") });
  const BOLT = "https://www.cardmarket.com/en/Magic/Products/Singles/Fourth-Edition/Lightning-Bolt";
  const OFFERS = "GET /en/Magic/Products?idProduct=6213&language=1&minCondition=2&isFoil=N&isSigned=N&isAltered=N";
  const want = { game: "mtg", productId: 6213, language: "EN", condition: "NM", foil: false };

  it("reads a product's offers with one paced GET of the filtered URL", async () => {
    const { agent, requests } = site({ [OFFERS]: { ...loggedIn("product-offers.html"), url: `${BOLT}?language=1&minCondition=2&isFoil=N&isSigned=N&isAltered=N` } });
    await agent.handle({ cmd: "whoami" });
    const out = await agent.handle({ cmd: "readOffers", ...want });
    expect(out.ok && (out.value as Offer[])).toHaveLength(50);
    expect(out.ok && (out.value as Offer[])[0]).toEqual({ seller: "seller1", price: "1.50", condition: "NM", language: "EN", foil: false, quantity: 1 });
    expect(requests.map(path)).toEqual([OFFERS]);
  });

  it("asks the product page again with the filter when the redirect dropped it", async () => {
    const { agent, requests } = site({
      [OFFERS]: { ...loggedIn("product-offers.html"), url: BOLT },
      "GET /en/Magic/Products/Singles/Fourth-Edition/Lightning-Bolt?language=1&minCondition=2&isFoil=N&isSigned=N&isAltered=N": loggedIn("product-offers.html"),
    });
    const out = await agent.handle({ cmd: "readOffers", ...want });
    expect(out.ok && (out.value as Offer[])).toHaveLength(50);
    expect(requests.map(path)).toEqual([OFFERS, "GET /en/Magic/Products/Singles/Fourth-Edition/Lightning-Bolt?language=1&minCondition=2&isFoil=N&isSigned=N&isAltered=N"]);
    expect(requests[1]!.at - requests[0]!.at).toBeGreaterThanOrEqual(MIN_REQUEST_GAP_MS);
  });

  it("reading offers fails when logged out or challenged", async () => {
    const out = site({ [OFFERS]: page("product-offers.html") });
    expect(await out.agent.handle({ cmd: "readOffers", ...want })).toEqual({ ok: false, error: "Not logged in to Cardmarket: log in in this tab and sync again." });
    const challenged = site({ [OFFERS]: { body: "<!DOCTYPE html><title>Just a moment...</title>", status: 403, headers: { "cf-mitigated": "challenge" } } });
    expect(await challenged.agent.handle({ cmd: "readOffers", ...want })).toEqual({
      ok: false, error: "Cardmarket asks you to confirm you're human: complete the check in the Cardmarket tab, then sync again.",
    });
  });
});
