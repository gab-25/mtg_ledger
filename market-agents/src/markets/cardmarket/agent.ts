// The Cardmarket agent: injected into a cardmarket.com tab (chrome.scripting.executeScript, isolated world), where its
// requests are same-origin and carry the seller's session cookies — the extension never sees or stores credentials.
// It only does page work (fetch, parse with DOMParser, post forms): the background (adapter.ts) decides what to do.
// Every request waits MIN_REQUEST_GAP_MS after the previous one, so the site is never hammered.

import { errorText, sleep } from "../../lib/util";
import type { OrderRow, StockRow } from "../../types";
import { challengedMessage, isCloudflareChallenge } from "../cloudflare";
import type { Offer } from "../offers";
import {
  BULK_ACTION,
  type BulkRow,
  type CmBulkRow,
  type CmExpansionOption,
  EDIT_ACTION,
  bulkFields,
  directEditFields,
  isInvalidFormMessage,
  parseBulkAnswer,
  parseBulkExpansions,
  parseBulkPage,
  parseCmToken,
  type CmSearch,
  type CmSearchRow,
  type OffersFilter,
  MAX_OFFER_PAGES,
  MAX_ORDER_PAGES,
  MAX_SEARCH_PAGES,
  MIN_REQUEST_GAP_MS,
  SEARCH_PAGE_SIZE,
  SEL,
  URLS,
  amountArgs,
  editFields,
  formAction,
  formData,
  isSearchUrl,
  listFields,
  parseAjaxResponse,
  parseAlerts,
  parseAmountArgsPrefix,
  parseOffersCategories,
  parseOffersPage,
  parseOrderCommission,
  parseOrderPage,
  parsePagination,
  parseProductInfo,
  parseProductOffers,
  offersQuery,
  parseSalesList,
  parseSearchHits,
  parseSearchPage,
  parseUsername,
} from "./format";

/** What an article is listed or edited with (CardLedger codes). */
export interface ArticleFields {
  price: string | number;
  language: string;
  condition: string;
  foil: boolean;
  comment: string;
}

export type AgentRequest =
  | { cmd: "whoami" }
  | { cmd: "readStock"; game: string }
  | ({ cmd: "listArticle"; game: string; productId: number; quantity: number } & ArticleFields)
  | ({ cmd: "editArticle"; game: string; articleId: string; copies: number } & ArticleFields)
  | { cmd: "changeAmount"; game: string; articleId: string; delta: number }
  | { cmd: "listOrders"; game: string; state: "Paid" | "Sent"; maxPages?: number }
  | { cmd: "readOrder"; game: string; orderId: string; state: "paid" | "sent" }
  | { cmd: "readCommission"; game: string; orderId: string }
  | { cmd: "markShipped"; game: string; orderId: string; trackingCode: string }
  | { cmd: "searchProducts"; game: string; name: string }
  | { cmd: "bulkExpansions"; game: string }
  | { cmd: "readBulkExpansion"; game: string; idExpansion: number }
  | { cmd: "bulkList"; game: string; rows: BulkRow[] }
  | ({ cmd: "readOffers"; game: string; productId: number } & OffersFilter);

/** What a bulk listing post answered: refusals are answers (ok false), not errors. */
export interface BulkListAnswer {
  ok: boolean;
  message: string | null;
  rows: StockRow[];
}

/** At most this many pages of an expansion's bulk listing are read (100 products each). */
export const MAX_BULK_PAGES = 20;

export type AgentResponse<T = unknown> = { ok: true; value: T } | { ok: false; error: string };

export interface AgentDeps {
  fetch: typeof fetch;
  document: Document;
  now: () => number;
  sleep: (ms: number) => Promise<void>;
}

export class Agent {
  private lastRequest = 0;

  constructor(private readonly deps: AgentDeps) {}

  /** fetch, at least MIN_REQUEST_GAP_MS after the previous request. */
  private async paced(url: string, init: RequestInit = {}): Promise<Response> {
    const wait = this.lastRequest + MIN_REQUEST_GAP_MS - this.deps.now();
    if (wait > 0) await this.deps.sleep(wait);
    let resp: Response;
    try {
      resp = await this.deps.fetch(url, { credentials: "same-origin", redirect: "follow", ...init });
    } finally {
      this.lastRequest = this.deps.now();
    }
    if (isCloudflareChallenge(resp)) throw new Error(challengedMessage("Cardmarket"));
    return resp;
  }

  /** The session's form token (__cmtkn), from the last page that carried one. */
  private token: string | null = null;

  private async page(url: string, init?: RequestInit): Promise<{ doc: Document; url: string; text: string; type: string }> {
    const resp = await this.paced(url, init);
    const text = await resp.text();
    if (!resp.ok) throw new Error(`Cardmarket answered ${resp.status} for ${url}`);
    const doc = new DOMParser().parseFromString(text, "text/html");
    this.token = parseCmToken(doc) ?? this.token;
    if (doc.querySelector(SEL.loginForm) && !parseUsername(doc)) {
      throw new Error("Not logged in to Cardmarket: log in in this tab and sync again.");
    }
    return { doc, url: resp.url || url, text, type: resp.headers.get("content-type") ?? "" };
  }

  private form(doc: Document, selector: string, what: string, url: string): HTMLFormElement {
    const form = doc.querySelector<HTMLFormElement>(selector);
    if (!form) throw new Error(`${what} form not found on ${url} (selector in cardmarket/format.ts: ${selector}).`);
    return form;
  }

  private async post(form: HTMLFormElement, pageUrl: string, overrides: Record<string, string | Blob> = {}) {
    return this.page(formAction(form, pageUrl), { method: "POST", body: formData(form, overrides) });
  }

  /** The session's form token: the tab's page, a page read already, else the first expansion's bulk listing page. */
  private async ensureToken(game: string, fresh = false): Promise<string> {
    if (!fresh) this.token ??= parseCmToken(this.deps.document);
    if (!this.token) {
      const [first] = parseBulkExpansions((await this.page(URLS.bulkListing(game))).doc);
      if (first) await this.page(URLS.bulkListing(game, first.id));
    }
    if (!this.token) throw new Error("No form token (__cmtkn) found on Cardmarket's pages.");
    return this.token;
  }

  /** Post an AJAX action with the session token; an expired form gets a fresh token and one more try. */
  private async tokenPost(game: string, action: string, fields: Array<[string, string]>): Promise<string> {
    for (let attempt = 0; ; attempt++) {
      const body = new FormData();
      body.set("__cmtkn", await this.ensureToken(game, attempt > 0)); // a retry never takes the tab's (stale) token
      for (const [k, v] of fields) body.append(k, v);
      const resp = await this.paced(URLS.ajax(game, action), { method: "POST", body });
      const text = await resp.text();
      if (!resp.ok) throw new Error(`Cardmarket answered ${resp.status} for ${URLS.ajax(game, action)}`);
      if (attempt === 0 && isInvalidFormMessage(parseAjaxResponse(text).message)) {
        this.token = null;
        continue;
      }
      return text;
    }
  }

  whoami(): { username: string | null } {
    return { username: parseUsername(this.deps.document) };
  }

  /** Every article of the game's "My Offers", category by category, page by page. */
  async readStock(game: string): Promise<StockRow[]> {
    const index = await this.page(URLS.offers(game));
    const rows: StockRow[] = [];
    for (const category of parseOffersCategories(index.doc)) {
      for (let page = 1; page <= MAX_OFFER_PAGES; page++) {
        const current = await this.page(URLS.offersCategory(game, category, page));
        this.rememberAmountPrefix(game, current.text);
        const found = parseOffersPage(current.doc).filter((r) => !rows.some((o) => o.market_listing_id === r.market_listing_id));
        rows.push(...found);
        if (!found.length || page >= parsePagination(current.doc).pages) break;
      }
    }
    return rows;
  }

  /** Put a product on sale with the sell form of its page (sealed products: their bulk listing is not verified). */
  async listArticle(game: string, productId: number, quantity: number, fields: ArticleFields): Promise<{ message: string | null }> {
    const url = URLS.product(game, productId);
    const start = await this.page(url);
    const form = this.form(start.doc, SEL.listForm, "Sell", url);
    const data = formData(form);
    for (const name of ["isFoil", "isSigned", "isAltered", "saveSettings"]) data.delete(name);
    for (const [k, v] of Object.entries(listFields({ ...fields, quantity }))) data.set(k, v);
    const result = await this.page(formAction(form, start.url), { method: "POST", body: data });
    const alerts = parseAlerts(result.doc);
    if (!alerts.success) throw new Error(`Cardmarket did not list product ${productId}: ${alerts.error ?? "no confirmation"}`);
    return { message: alerts.success };
  }

  /** Change price, condition, language, foil and comment of all `copies` copies of an article: one post. */
  async editArticle(game: string, articleId: string, copies: number, fields: ArticleFields): Promise<{ message: string | null }> {
    const data: Array<[string, string]> = [
      ["showUserOffersRow", "1"], ["originTable", "userOffers"],
      ...Object.entries(directEditFields(articleId, { ...fields, copies })),
    ];
    const { ok, message } = parseAjaxResponse(await this.tokenPost(game, EDIT_ACTION, data));
    if (!ok) throw new Error(`Cardmarket refused to edit article ${articleId}: ${message ?? "no message"}`);
    return { message };
  }

  /** The game's expansions, as the bulk listing's select names them. */
  async bulkExpansions(game: string): Promise<CmExpansionOption[]> {
    return parseBulkExpansions((await this.page(URLS.bulkListing(game))).doc);
  }

  /** Every product of an expansion, from its bulk listing pages. */
  async readBulkExpansion(game: string, idExpansion: number): Promise<CmBulkRow[]> {
    const rows: CmBulkRow[] = [];
    for (let page = 1; page <= MAX_BULK_PAGES; page++) {
      const current = await this.page(URLS.bulkListing(game, idExpansion, page));
      rows.push(...parseBulkPage(current.doc).filter((r) => !rows.some((o) => o.productId === r.productId)));
      if (page >= parsePagination(current.doc).pages) break;
    }
    return rows;
  }

  /** List up to 100 articles with one bulk listing post. */
  async bulkList(game: string, rows: BulkRow[]): Promise<BulkListAnswer> {
    return parseBulkAnswer(await this.tokenPost(game, BULK_ACTION, bulkFields(rows)));
  }

  /** Add (delta > 0) or remove (delta < 0) copies of an article: the offers page's +/- buttons. */
  async changeAmount(game: string, articleId: string, delta: number): Promise<{ message: string | null }> {
    if (!Number.isInteger(delta) || delta === 0) throw new Error(`Invalid quantity change ${delta}.`);
    let prefix = this.amountPrefix.get(game);
    if (!prefix) {
      const [category] = parseOffersCategories((await this.page(URLS.offers(game))).doc);
      if (category) this.rememberAmountPrefix(game, (await this.page(URLS.offersCategory(game, category))).text);
      prefix = this.amountPrefix.get(game);
    }
    if (!prefix) throw new Error("No quantity buttons found on Cardmarket's offers page.");
    const data = new FormData();
    data.set("args", amountArgs(prefix, articleId, delta));
    return this.ajax(URLS.ajax(game), data, `change the quantity of article ${articleId}`);
  }

  private amountPrefix = new Map<string, string>();

  private rememberAmountPrefix(game: string, html: string): void {
    const prefix = parseAmountArgsPrefix(html);
    if (prefix) this.amountPrefix.set(game, prefix);
  }

  private async ajax(url: string, body: FormData, what: string): Promise<{ message: string | null }> {
    const resp = await this.paced(url, { method: "POST", body });
    const text = await resp.text();
    if (!resp.ok) throw new Error(`Cardmarket answered ${resp.status} for ${url}`);
    const { ok, message } = parseAjaxResponse(text);
    if (!ok) throw new Error(`Cardmarket refused to ${what}: ${message ?? "no message"}`);
    return { message };
  }

  async listOrders(game: string, state: "Paid" | "Sent", maxPages = MAX_ORDER_PAGES): Promise<string[]> {
    const ids: string[] = [];
    for (let page = 1; page <= maxPages; page++) {
      const found = parseSalesList((await this.page(URLS.sales(game, state, page))).doc);
      const fresh = found.filter((id) => !ids.includes(id));
      if (!fresh.length) break;
      ids.push(...fresh);
    }
    return ids;
  }

  async readOrder(game: string, orderId: string, state: "paid" | "sent"): Promise<OrderRow> {
    return parseOrderPage((await this.page(URLS.order(game, orderId))).doc, orderId, state);
  }

  /** The commission Cardmarket took on an order ("0.23"), from the account's transactions; null when not posted yet. */
  async readCommission(game: string, orderId: string): Promise<string | null> {
    return parseOrderCommission((await this.page(URLS.orderTransactions(game, orderId))).doc, orderId);
  }

  async markShipped(game: string, orderId: string, trackingCode: string): Promise<void> {
    const url = URLS.order(game, orderId);
    let current = await this.page(url);
    const code = trackingCode.trim();
    if (code) {
      const form = this.form(current.doc, SEL.ship.trackingForm, "Tracking number", url);
      const input = form.querySelector<HTMLInputElement>(SEL.ship.trackingInput);
      if (!input?.name) throw new Error(`No tracking number field on ${url}.`);
      const result = await this.post(form, current.url, { [input.name]: code });
      const { error } = parseAlerts(result.doc);
      if (error) throw new Error(`Cardmarket refused the tracking number: ${error}`);
      current = await this.page(url); // fresh form tokens
    }
    const result = await this.post(this.form(current.doc, SEL.ship.sendForm, "Mark as sent", url), current.url);
    const { error } = parseAlerts(result.doc);
    if (error) throw new Error(`Cardmarket refused to mark order ${orderId} as sent: ${error}`);
  }

  /**
   * Every product of a list-mode search for `name`, page by page. A search over MAX_SEARCH_PAGES pages is not read
   * (complete: false); one redirected to a product page gives that product alone.
   */
  async searchProducts(game: string, name: string): Promise<CmSearch> {
    const first = await this.page(URLS.search(game, name));
    if (!isSearchUrl(first.url)) {
      const row = parseProductInfo(first.doc, first.url);
      return { hits: row ? 1 : 0, rows: row ? [row] : [], complete: true };
    }
    let found = parseSearchPage(first.doc);
    const hits = parseSearchHits(first.doc) ?? found.length;
    if (hits > MAX_SEARCH_PAGES * SEARCH_PAGE_SIZE) return { hits, rows: [], complete: false };
    const rows: CmSearchRow[] = [];
    const add = (page: CmSearchRow[]) => rows.push(...page.filter((r) => !rows.some((o) => o.productId === r.productId)));
    add(found);
    for (let page = 2; found.length >= SEARCH_PAGE_SIZE && rows.length < hits && page <= MAX_SEARCH_PAGES; page++) {
      found = parseSearchPage((await this.page(URLS.search(game, name, page))).doc);
      add(found);
    }
    return { hits, rows, complete: true };
  }

  /**
   * The offers of a product with the listing's language, condition (or better) and foil: one GET of the filtered
   * product URL; when its redirect dropped the filter, the product page once more with it.
   */
  async readOffers(game: string, productId: number, filter: OffersFilter): Promise<Offer[]> {
    let current = await this.page(URLS.productOffers(game, productId, filter));
    const final = new URL(current.url);
    if (!final.searchParams.has("language")) {
      current = await this.page(`${final.origin}${final.pathname}?${offersQuery(filter)}`);
    }
    return parseProductOffers(current.doc);
  }

  async handle(req: AgentRequest): Promise<AgentResponse> {
    try {
      switch (req.cmd) {
        case "whoami":
          return { ok: true, value: this.whoami() };
        case "readStock":
          return { ok: true, value: await this.readStock(req.game) };
        case "listArticle":
          return { ok: true, value: await this.listArticle(req.game, req.productId, req.quantity, req) };
        case "editArticle":
          return { ok: true, value: await this.editArticle(req.game, req.articleId, req.copies, req) };
        case "changeAmount":
          return { ok: true, value: await this.changeAmount(req.game, req.articleId, req.delta) };
        case "listOrders":
          return { ok: true, value: await this.listOrders(req.game, req.state, req.maxPages) };
        case "readOrder":
          return { ok: true, value: await this.readOrder(req.game, req.orderId, req.state) };
        case "readCommission":
          return { ok: true, value: await this.readCommission(req.game, req.orderId) };
        case "markShipped":
          return { ok: true, value: await this.markShipped(req.game, req.orderId, req.trackingCode) };
        case "searchProducts":
          return { ok: true, value: await this.searchProducts(req.game, req.name) };
        case "bulkExpansions":
          return { ok: true, value: await this.bulkExpansions(req.game) };
        case "readBulkExpansion":
          return { ok: true, value: await this.readBulkExpansion(req.game, req.idExpansion) };
        case "bulkList":
          return { ok: true, value: await this.bulkList(req.game, req.rows) };
        case "readOffers":
          return {
            ok: true,
            value: await this.readOffers(req.game, req.productId, { language: req.language, condition: req.condition, foil: req.foil, sealed: req.sealed }),
          };
      }
    } catch (exc) {
      return { ok: false, error: errorText(exc) };
    }
  }
}

declare global {
  interface Window {
    __cardledgerAgent?: Agent;
  }
}

// Installed once per page; the background then calls window.__cardledgerAgent.handle(request) through
// chrome.scripting.executeScript (same isolated world), which returns the awaited response.
if (typeof window !== "undefined" && location.hostname === "www.cardmarket.com" && !window.__cardledgerAgent) {
  window.__cardledgerAgent = new Agent({
    fetch: (...args) => fetch(...args),
    document,
    now: () => Date.now(),
    sleep,
  });
}
