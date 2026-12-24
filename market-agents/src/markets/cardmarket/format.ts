// =====================================================================================================================
// CARDMARKET FORMATS — everything about cardmarket.com lives in this module, and nowhere else.
//
// Cardmarket has no API we may use, so the extension drives the seller's own pages, in a cardmarket.com tab, with the
// seller's session. A private account has no stock CSV export/import, so the stock is read from "My Offers"
// (/Stock/Offers/<category>, paginated), articles are listed with the "List bulk cards" AJAX action (up to 100 per
// post; sealed products with the product page's sell form), edited with the edit action (one post with the session's form token) and their quantity changed (or
// removed) with the offers page's +/- AJAX action. Orders are read
// from the sales pages and shipped with the "mark as sent" form.
//
// Blocks marked VERIFIED were checked on the real site (date given); their fixtures in test/fixtures/cardmarket/ are
// real (redacted) pages. Blocks marked ASSUMPTION still are guesses: VERIFY says what to look at. When correcting one,
// replace its fixture with the real page first, then fix until the tests pass.
// =====================================================================================================================

import type { OrderItemRow, OrderRow, OrderState, StockRow } from "../../types";
import type { Offer } from "../offers";

// --- site, pacing -------------------------------------------------------------------------------------------------

export const ORIGIN = "https://www.cardmarket.com";
/** Language segment of every URL; the page texts matched below are the English ones. */
export const SITE_LANGUAGE = "en";
/** Minimum pause between two requests to cardmarket.com (the rule is ≥ 1 s; a bit more to look human). */
export const MIN_REQUEST_GAP_MS = 1500;
/** At most this many pages of each offers category are read per run. */
export const MAX_OFFER_PAGES = 50;
/** At most this many pages of each sales list are read per run. */
export const MAX_ORDER_PAGES = 5;

// ASSUMPTION: each game has its own section of the site, named like this in the URL (/en/Magic/...).
// VERIFY: the game switcher links on cardmarket.com. CardLedger slugs not listed here are not synced on Cardmarket.
export const CM_GAMES: Record<string, string> = {
  mtg: "Magic",
  pokemon: "Pokemon",
  yugioh: "YuGiOh",
  onepiece: "OnePiece",
  lorcana: "Lorcana",
  riftbound: "Riftbound",
  fab: "FleshAndBlood",
  swu: "StarWarsUnlimited",
  dbs: "DragonBallSuper",
  digimon: "Digimon",
};

export function gamePath(slug: string): string {
  const path = CM_GAMES[slug];
  if (!path) throw new Error(`Game "${slug}" is not known on Cardmarket (see CM_GAMES in cardmarket/format.ts).`);
  return path;
}

// VERIFIED (2026-11-26): stock, product and sales URLs. ASSUMPTION: the order page URL (no order yet to check).
export const URLS = {
  home: () => `${ORIGIN}/${SITE_LANGUAGE}/Magic`,
  /** "My Offers": one box per category with offers (Singles, ...), linking to offersCategory. */
  offers: (game: string) => `${ORIGIN}/${SITE_LANGUAGE}/${gamePath(game)}/Stock/Offers`,
  /** One category of the seller's offers ("Singles"), paginated with ?site=N (1-based). */
  offersCategory: (game: string, category: string, page = 1) =>
    `${ORIGIN}/${SITE_LANGUAGE}/${gamePath(game)}/Stock/Offers/${encodeURIComponent(category)}${page > 1 ? `?site=${page}` : ""}`,
  /** Redirects to the product page (which has the sell form). */
  product: (game: string, productId: number) => `${ORIGIN}/${SITE_LANGUAGE}/${gamePath(game)}/Products?idProduct=${productId}`,
  /** The product page's offers filtered (see "product offers" below): `product` plus offersQuery(filter). */
  productOffers: (game: string, productId: number, filter: OffersFilter) =>
    `${URLS.product(game, productId)}&${offersQuery(filter)}`,
  /** AJAX actions: a form's data-ajax-action is posted to /AjaxAction/<action>; the +/- buttons post `args` to /AjaxAction. */
  ajax: (game: string, action?: string) => `${ORIGIN}/${SITE_LANGUAGE}/${gamePath(game)}/AjaxAction${action ? `/${action}` : ""}`,
  /** Sales by state, paginated with ?site=N (1-based). */
  sales: (game: string, state: "Paid" | "Sent", page = 1) =>
    `${ORIGIN}/${SITE_LANGUAGE}/${gamePath(game)}/Orders/Sales/${state}${page > 1 ? `?site=${page}` : ""}`,
  order: (game: string, orderId: string) => `${ORIGIN}/${SITE_LANGUAGE}/${gamePath(game)}/Orders/${orderId}`,
  /** VERIFIED (2026-12-11): the account's movements of one order (sale, commission, refunds); account-wide, any game. */
  orderTransactions: (game: string, orderId: string) =>
    `${ORIGIN}/${SITE_LANGUAGE}/${gamePath(game)}/Account/Transactions/Details?referenceId=${encodeURIComponent(orderId)}`,
  /**
   * "List bulk cards" (see "bulk listing" below): without an expansion, only the expansion select; with one, its
   * products 100 per page (&site=N, 1-based).
   */
  bulkListing: (game: string, idExpansion?: number, page = 1) =>
    `${ORIGIN}/${SITE_LANGUAGE}/${gamePath(game)}/Stock/ListingMethods/BulkListing` +
    (idExpansion === undefined ? "" : `?idExpansion=${idExpansion}&idRarity=&sortBy=number${page > 1 ? `&site=${page}` : ""}`),
  /** The product search in list mode (see "product search" below), paginated with &site=N (1-based). */
  search: (game: string, name: string, page = 1) =>
    `${ORIGIN}/${SITE_LANGUAGE}/${gamePath(game)}/Products/Search?` +
    new URLSearchParams({ searchString: name, mode: "list", ...(page > 1 ? { site: String(page) } : {}) }).toString(),
};

// --- selectors -------------------------------------------------------------------------------------------------------

// ASSUMPTION: these CSS selectors find the parts of the pages. Several alternatives are tried in order (comma lists
// are standard CSS). VERIFY: in DevTools (Elements panel) on each page.
export const SEL = {
  /** Present only when logged in; its text is the seller's username. VERIFIED (2026-11-26, header of /it/Magic):
   * a#account-dropdown > div.line-height115 > span (username), span#totalCreditMainNav (credit). */
  username: "#account-dropdown .line-height115 > span:not(#totalCreditMainNav)",
  /** Present on the login form (logged out). */
  loginForm: "form[action*='PostGetAction/User_Login'], form#loginForm",
  /** VERIFIED (2026-11-26): the system message after a form post ("Your item(s) have been listed!"). */
  alertSuccess: ".alert-success",
  alertError: ".alert-danger, .alert-warning",
  /** VERIFIED (2026-11-26): the sell form of a product page (POST, regular page answer with a system message); used
   * for sealed products, whose bulk listing is not verified. */
  listForm: "form#ListProductForm",
  /** VERIFIED (2026-11-26): "My Offers" and its category pages. */
  offers: {
    /** Category boxes on /Stock/Offers. */
    categoryLink: "a.galleryBox[href*='/Stock/Offers/']",
    /** One row per article; its id is "stockRow<idArticle>". */
    row: ".article-row[id^='stockRow']",
    name: ".col-seller a",
    /** data-bs-title holds an <img> whose src is .../<game>/<set code>/<idProduct>/<idProduct>.jpg */
    thumbnail: ".col-thumbnail [data-bs-title]",
    /** Badge with the condition code ("NM"). */
    condition: ".article-condition .badge",
    /** Icons with a title: expansion, rarity, condition, language ("English"), foil. */
    attributes: ".product-attributes [title]",
    price: ".price-container",
    amount: ".amount-container .item-count",
    /** The +/- quantity buttons: onclick="jcp('<args prefix>'+Base64.encode(''+JSON.stringify({...})),...)". */
    amountButton: ".inc-dec-group button[onclick*='jcp(']",
  },
  /** Order links on a sales list page; the id is the number at the end of the href. */
  salesOrderLink: "a[href*='/Orders/']",
  /** VERIFIED (2026-12-11, a real sent order, fixture order-sent.html), except trackingCode (ASSUMPTION: no tracked
   * order yet to check). */
  order: {
    /** The buyer's profile link, next to the seller's location flag. */
    buyer: "#SellerBuyerInfo a[href*='/Users/']",
    address: "#ShippingAddress",
    addressName: ".Name",
    addressExtra: ".Extra",
    addressStreet: ".Street",
    /** "76520 BOOS": postcode then city. */
    addressCity: ".City",
    addressCountry: ".Country",
    /** The first span of the "Shipping Method:" dd ("Postapriority Internazionale - Ufficio Postale"); the next one,
     * text-muted, is the weight class ("(max. 50g)"). */
    shippingMethod: "#collapsibleOtherInfo dd > span:not(.text-muted)",
    trackingCode: "#TrackingNumber, .tracking-number",
    /** Timeline boxes: a first div with the label ("Unpaid:", "Paid:", "Sent:") and a second one with two spans,
     * date and time ("09.12.2026", "15:43"); a step not reached yet is one muted div ("Not yet arrived"). */
    timelineBox: "#Timeline .timeline-box",
    /** The summary carries its amounts as attributes with a dot decimal: data-item-value, data-shipping-price,
     * data-total-price. It shows no commission. */
    summary: ".summary[data-total-price]",
    summaryTotal: ".total:not(.flex-grow-1)",
    /** Article rows: data-article-id, data-name, data-expansion-name (data-expansion is a numeric sort key),
     * data-condition (condition id, CONDITION_IDS), data-language (language id), data-amount, data-price ("0.6"). */
    articleRow: "table.product-table tbody tr[data-article-id]",
  },
  /** VERIFIED (2026-11-28): the rows of a list-mode product search (see "product search" below). */
  search: {
    /** One row per product; its id is "productRow<idProduct>". */
    row: "[id^='productRow']",
    /** The expansion icon's link; its title is the expansion name. */
    expansion: "[data-testid='expansion'] a[title]",
    /** Text = the displayed name, href = the product page's path. */
    name: "[data-testid='name'] a",
    /** An svg titled with the rarity; absent on sealed rows. */
    rarity: "[data-testid='rarity'] [title]",
    /** "#149"; "#" alone when the product has no number; empty on sealed rows. */
    number: "[data-testid='collector_number']",
  },
  /** VERIFIED (2026-11-28): a product page's title and info list (see "product search" below). */
  product: {
    title: "h1",
    info: "dl.labeled",
    idInputs: "input[name='idProduct'], input[name='idAddProduct']",
    gpsr: "a[href*='idProduct=']",
    canonical: "meta[property='og:url']",
  },
  /** VERIFIED (2026-12-04): the offers of a product page (see "product offers" below). */
  productOffers: {
    row: "div.article-row[id^='articleRow']",
    seller: ".seller-name a[href*='/Users/']",
    condition: ".product-attributes .article-condition .badge",
    /** Spans titled with the language name and, on foil offers, "Foil". */
    attributes: ".product-attributes [title], .product-attributes [data-bs-original-title]",
    /** The page's own filter form: on every product page, also when the filter matches no offer. */
    filterForm: "#FilterForm",
    price: ".col-offer .price-container",
    amount: ".col-offer .amount-container .item-count",
  },
  ship: {
    trackingForm: "form#TrackingNumberForm, form[action*='Tracking']",
    trackingInput: "input[name='trackingNumber'], input[name*='racking']",
    sendForm: "form#ConfirmShippingForm, form[action*='Send'], form[action*='Shipped']",
  },
};

// VERIFIED (2026-12-11): the timeline labels of an order page (English site). ASSUMPTION: trackedMethod.
export const LABELS = {
  paid: /^paid/i,
  sent: /^(shipped|sent)/i,
  /** Shipping methods named like this have a tracking number. */
  trackedMethod: /tracked|registered|insured|einschreiben|raccomandata/i,
};

/**
 * Cardmarket's dates are written "dd.mm.yyyy HH:MM" in Central European time (ASSUMPTION; VERIFY on an order page).
 * Returns ISO 8601 with the right offset (+01:00 / +02:00), or null.
 */
export function parseCmDate(text: string | null | undefined): string | null {
  const m = /(\d{1,2})\.(\d{1,2})\.(\d{4})(?:\D+(\d{1,2}):(\d{2}))?/.exec(text ?? "");
  if (!m) return null;
  const [, d, mo, y, h = "0", mi = "0"] = m;
  const wall = Date.UTC(+y!, +mo! - 1, +d!, +h, +mi);
  const offsetMin = berlinOffsetMinutes(new Date(wall - 60 * 60 * 1000));
  const pad = (n: number) => String(n).padStart(2, "0");
  const sign = offsetMin >= 0 ? "+" : "-";
  return `${y}-${pad(+mo!)}-${pad(+d!)}T${pad(+h)}:${pad(+mi)}:00${sign}${pad(Math.floor(Math.abs(offsetMin) / 60))}:${pad(Math.abs(offsetMin) % 60)}`;
}

function berlinOffsetMinutes(at: Date): number {
  const parts = new Intl.DateTimeFormat("en-US", {
    timeZone: "Europe/Berlin",
    hourCycle: "h23",
    year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric",
  }).formatToParts(at);
  const get = (t: string) => Number(parts.find((p) => p.type === t)?.value);
  const local = Date.UTC(get("year"), get("month") - 1, get("day"), get("hour"), get("minute"));
  return Math.round((local - at.getTime()) / 60000);
}

/** "12,34 €", "€ 12.34", "1.234,50 €" -> "12.34" / "1234.50"; null when there is no number. */
export function parseCmMoney(text: string | null | undefined): string | null {
  const raw = (text ?? "").replace(/[^\d.,-]/g, "");
  if (!/\d/.test(raw)) return null;
  const lastSep = Math.max(raw.lastIndexOf(","), raw.lastIndexOf("."));
  let normalized: string;
  if (lastSep >= 0 && raw.length - lastSep - 1 <= 2) {
    normalized = raw.slice(0, lastSep).replace(/[.,]/g, "") + "." + raw.slice(lastSep + 1);
  } else {
    normalized = raw.replace(/[.,]/g, "");
  }
  const n = Number(normalized);
  return Number.isFinite(n) ? n.toFixed(2) : null;
}

/** The currency of a money text ("12,34 €" -> "EUR"). ASSUMPTION: Cardmarket sells in EUR unless £ shows. */
export function parseCmCurrency(text: string | null | undefined): string {
  if (/£|GBP/.test(text ?? "")) return "GBP";
  if (/CHF/.test(text ?? "")) return "CHF";
  return "EUR";
}

// --- codes -----------------------------------------------------------------------------------------------------------

// VERIFIED (2026-11-26): the sell and edit forms take these language ids (idLanguage), and the offers rows name the
// language ("English", "S-Chinese", "T-Chinese").
export const LANGUAGE_IDS: Record<string, number> = {
  EN: 1, FR: 2, DE: 3, ES: 4, IT: 5, ZHS: 6, JP: 7, PT: 8, RU: 9, KO: 10, ZHT: 11,
};
const LANGUAGE_NAMES: Record<string, string> = {
  english: "EN", french: "FR", german: "DE", spanish: "ES", italian: "IT", "s-chinese": "ZHS",
  "simplified chinese": "ZHS", japanese: "JP", portuguese: "PT", russian: "RU", korean: "KO", "t-chinese": "ZHT",
};

export function languageFromCm(value: string): string {
  const v = value.trim();
  const byId = Object.entries(LANGUAGE_IDS).find(([, id]) => String(id) === v);
  if (byId) return byId[0];
  return LANGUAGE_NAMES[v.toLowerCase()] ?? v.toUpperCase();
}

// VERIFIED (2026-12-11, fixtures order-sent.html and order-paid.html): an order's shipping address carries the country
// only as its English name (.Country "France"; the page is read under /en/) and no code anywhere, the buyer's flag being
// a sprite. ASSUMPTION: the other names are Cardmarket's countries as English spells them (with the usual variants);
// a name not listed gives no code, as before.
const COUNTRY_CODES: Record<string, string> = {
  austria: "AT", belgium: "BE", bulgaria: "BG", canada: "CA", croatia: "HR", cyprus: "CY", "czech republic": "CZ",
  czechia: "CZ", denmark: "DK", estonia: "EE", finland: "FI", france: "FR", germany: "DE", greece: "GR",
  "hong kong": "HK", hungary: "HU", iceland: "IS", ireland: "IE", italy: "IT", japan: "JP", latvia: "LV",
  liechtenstein: "LI", lithuania: "LT", luxembourg: "LU", malta: "MT", netherlands: "NL", "the netherlands": "NL",
  norway: "NO", poland: "PL", portugal: "PT", romania: "RO", singapore: "SG", slovakia: "SK", slovenia: "SI",
  spain: "ES", sweden: "SE", switzerland: "CH", "united kingdom": "GB", "great britain": "GB",
};

/** The ISO 3166-1 alpha-2 code of a shipping country's English name ("France" → "FR"); "" when unknown. */
export function countryCodeFromCm(name: string): string {
  return COUNTRY_CODES[name.trim().toLowerCase()] ?? "";
}

// VERIFIED (2026-11-26): conditions are Cardmarket's grade codes (offers badge, edit form's "condition"); the Ledger uses
// the same ones except Mint ("M" vs "MT"). The sell form takes ids instead (idCondition: 1 Mint ... 7 Poor).
export const CONDITION_TO_CM: Record<string, string> = { M: "MT", NM: "NM", EX: "EX", GD: "GD", LP: "LP", PL: "PL", PO: "PO" };
export const CONDITION_IDS: Record<string, number> = { M: 1, NM: 2, EX: 3, GD: 4, LP: 5, PL: 6, PO: 7 };
const CONDITION_NAMES: Record<string, string> = {
  mint: "M", "near mint": "NM", excellent: "EX", good: "GD", "light played": "LP", played: "PL", poor: "PO",
};

export function conditionFromCm(value: string): string {
  const v = value.trim();
  const byId = Object.entries(CONDITION_IDS).find(([, id]) => String(id) === v);
  if (byId) return byId[0];
  const byCode = Object.entries(CONDITION_TO_CM).find(([, cm]) => cm === v.toUpperCase());
  if (byCode) return byCode[0];
  return CONDITION_NAMES[v.toLowerCase()] ?? v.toUpperCase();
}

// --- pages -------------------------------------------------------------------------------------------------------------

const text = (el: Element | null | undefined) => (el?.textContent ?? "").replace(/\s+/g, " ").trim();

/** The logged-in seller's username, or null when the page shows the login form / no account menu. */
export function parseUsername(doc: Document): string | null {
  const el = doc.querySelector(SEL.username);
  const name = el?.getAttribute("data-cl-username") || text(el);
  return name || null;
}

/** First message of a success / error alert on a page after a form post. */
export function parseAlerts(doc: Document): { success: string | null; error: string | null } {
  return {
    success: text(doc.querySelector(SEL.alertSuccess)) || null,
    error: text(doc.querySelector(SEL.alertError)) || null,
  };
}

/** ASSUMPTION: boolean markers are "X" (or "1"/"true"/"yes") when set. */
function flag(value: string | undefined): boolean {
  return /^(x|1|true|yes|y)$/i.test((value ?? "").trim());
}

// --- product search --------------------------------------------------------------------------------------------------

// VERIFIED (2026-11-28) on the English list-mode searches for "Lightning Bolt" (Magic), "Pikachu" (Pokemon), "Dark
// Magician" (YuGiOh) and "Evolving Skies Booster Box" (Pokemon, sealed), and on the English product pages of Magic 2011
// Lightning Bolt, Sword & Shield Pikachu (SSH 65), Legendary Collection: 25th Anniversary Edition Dark Magician (V.1 -
// Ultra Rare) and Duel Power Dark Magician:
// - URLS.search (searchString, mode=list, site=N) lists 30 products per page, each a SEL.search.row; "<n> Hits" above
//   the table counts them all. Singles link to /Products/Singles/..., sealed products elsewhere (/Products/Booster-Boxes/
//   ...) with no rarity and no number.
// - a product page names the product in its h1's own text (its span is "<expansion> - Singles"), and its SEL.product.info
//   list has "Rarity" (an svg titled with it), "Number" and "Printed in" (the expansion's link, last in the dd).
//
// ASSUMPTION: a search with a single hit may redirect straight to the product page; the agent then reads that page as
// the only row (hits: 1). VERIFY: search an exact one-printing name and look at the final URL.

/** Products per page of a list-mode search. VERIFIED (2026-11-28). */
export const SEARCH_PAGE_SIZE = 30;
/** At most this many pages of a search are read; a search with more hits is not read at all (complete: false). */
export const MAX_SEARCH_PAGES = 10;

/** One product of a search (or a product page read as one). number and rarity are "" when Cardmarket shows none. */
export interface CmSearchRow {
  productId: number;
  name: string;
  expansion: string;
  /** The product page's path ("/en/Magic/Products/Singles/Magic-2011/Lightning-Bolt"). */
  path: string;
  number: string;
  rarity: string;
}

/** A whole search: complete is false when the hits are over MAX_SEARCH_PAGES pages (then no row is read). */
export interface CmSearch {
  hits: number;
  rows: CmSearchRow[];
  complete: boolean;
}

/** Whether a product path is a single card's (/Products/Singles/...); sealed products and accessories are not. */
export function isSinglesPath(path: string): boolean {
  return path.includes("/Products/Singles/");
}

/** Whether a (final, after redirects) URL is a product search rather than a product page. */
export function isSearchUrl(url: string): boolean {
  try {
    return new URL(url, ORIGIN).pathname.includes("/Products/Search");
  } catch {
    return false;
  }
}

const pathOf = (href: string) => {
  try {
    return new URL(href, ORIGIN).pathname;
  } catch {
    return href;
  }
};

/** "299 Hits" above the results -> 299 (digits only); null when the page has no hit count. */
export function parseSearchHits(doc: Document): number | null {
  const m = /(\d[\d.,]*)\s+Hits\b/.exec(doc.body?.textContent ?? "");
  return m ? Number(m[1]!.replace(/\D/g, "")) : null;
}

/** The products of one page of a list-mode search, in page order. */
export function parseSearchPage(doc: Document): CmSearchRow[] {
  const s = SEL.search;
  const rows: CmSearchRow[] = [];
  for (const el of doc.querySelectorAll(s.row)) {
    const productId = el.id.replace(/^productRow/, "");
    if (!/^\d+$/.test(productId)) continue;
    const name = el.querySelector(s.name);
    rows.push({
      productId: Number(productId),
      name: text(name),
      expansion: el.querySelector(s.expansion)?.getAttribute("title")?.trim() ?? "",
      path: pathOf(name?.getAttribute("href") ?? ""),
      number: text(el.querySelector(s.number)).replace(/[#\s]/g, ""),
      rarity: el.querySelector(s.rarity)?.getAttribute("title")?.trim() ?? "",
    });
  }
  return rows;
}

/** A product page read as a search row (url: the page's final URL); null when the page names no product id. */
export function parseProductInfo(doc: Document, url: string): CmSearchRow | null {
  const p = SEL.product;
  const idInput = [...doc.querySelectorAll<HTMLInputElement>(p.idInputs)].find((i) => /^\d+$/.test(i.value.trim()));
  const gpsr = /[?&]idProduct=(\d+)/.exec(doc.querySelector(p.gpsr)?.getAttribute("href") ?? "");
  const productId = Number(idInput?.value.trim() ?? gpsr?.[1] ?? NaN);
  if (!Number.isInteger(productId) || productId <= 0) return null;

  const title = doc.querySelector(p.title);
  const ownText = [...(title?.childNodes ?? [])].filter((n) => n.nodeType === 3).map((n) => n.textContent ?? "").join(" ");
  const info: Record<string, Element> = {};
  for (const dt of doc.querySelectorAll(`${p.info} dt`)) {
    const dd = dt.nextElementSibling;
    if (dd?.tagName === "DD") info[text(dt)] = dd;
  }
  const printedIn = [...(info["Printed in"]?.querySelectorAll("a") ?? [])].pop();
  const canonical = doc.querySelector(p.canonical)?.getAttribute("content");
  return {
    productId,
    name: ownText.replace(/\s+/g, " ").trim(),
    expansion: text(printedIn),
    path: pathOf(canonical || url),
    number: text(info["Number"]),
    rarity: info["Rarity"]?.querySelector("[title]")?.getAttribute("title")?.trim() ?? "",
  };
}

// --- product offers ---------------------------------------------------------------------------------------------------

// VERIFIED (2026-12-04) on the English product pages of Fourth Edition Lightning Bolt (English, minCondition=2) and
// Bloomburrow Banishing Light (English, NM, foil), logged out:
// - the page's own filter form (#FilterForm) is a GET of the product page with ?language=<n>&minCondition=<n>
//   [&isFoil=Y|N]: language is Cardmarket's language id (LANGUAGE_IDS), minCondition a condition id (CONDITION_IDS)
//   meaning "this condition or better" (minCondition=2 gives MT and NM rows: lowestOffer keeps the exact one), isFoil=Y
//   only foil rows, isFoil=N only non-foil ones. 50 rows per page, about cheapest first (not strictly: the foil page
//   has 0,03 € before 0,02 €, so lowestOffer compares every row).
// - each offer is a SEL.productOffers.row (id "articleRow<idArticle>"): the seller's username, the condition badge, the
//   language as a span titled with its English name ("English", "French"), a span titled "Foil" on foil offers, the
//   price ("1,50 €") and the copies.
//
// - the filter form also has the selects extra[isSigned] and extra[isAltered] (0 Any | Y | N).
// - a page without #FilterForm is not a product page (search results, logged out, an error page): parseProductOffers
//   throws, so it is a failed read and never "no offers".
//
// VERIFIED (2026-12-05, logged in, 4ED Lightning Bolt): isSigned=N&isAltered=N (singles) are taken by the page: the
// filter form's extra[isSigned] / extra[isAltered] selects come back set to "N".
// ASSUMPTION (safety net): a signed or altered offer has a span titled "Signed" / "Altered" in .product-attributes,
// like "Foil"; such rows are dropped. VERIFY on a product with signed/altered offers.
// VERIFIED (2026-12-05, logged in, a 99 € test article on Bloomburrow Banishing Light): the user's own articles come
// first, in rows with id "stockRow<articleId>" (class article-row, so parsed with the others), the user's name in
// SEL.productOffers.seller; lowestOffer leaves them out by that name.
// ASSUMPTION: for sealed products the filter is the language alone (no minCondition nor isFoil). VERIFY on a sealed
// product page's filter form.
// VERIFIED (2026-12-05, logged in): URLS.productOffers (the /Products?idProduct= redirect) lands on the product page
// keeping the whole filter (final URL .../Products/Singles/Fourth-Edition/Lightning-Bolt?language=1&minCondition=2&
// isFoil=N&isSigned=N&isAltered=N, 50 rows, #FilterForm present; logged out it answers 401). The agent still checks the
// final URL has language= and, if not, reads the final path with the filter once more.

/** What a product's offers are filtered by (Ledger codes); sealed products by language only. */
export interface OffersFilter {
  language: string;
  condition: string;
  foil: boolean;
  sealed?: boolean;
}

/** The filter form's query: "language=1&minCondition=2&isFoil=N&isSigned=N&isAltered=N" (sealed: "language=1"). */
export function offersQuery(filter: OffersFilter): string {
  const language = LANGUAGE_IDS[filter.language];
  if (!language) throw new Error(`Unknown language "${filter.language}" for Cardmarket.`);
  const query = new URLSearchParams({ language: String(language) });
  if (!filter.sealed) {
    const condition = CONDITION_IDS[filter.condition];
    if (!condition) throw new Error(`Unknown condition "${filter.condition}" for Cardmarket.`);
    query.set("minCondition", String(condition));
    query.set("isFoil", filter.foil ? "Y" : "N");
    query.set("isSigned", "N");
    query.set("isAltered", "N");
  }
  return query.toString();
}

/** The offers on a product page (the first page of the filtered list); throws on a page that is not a product page. */
export function parseProductOffers(doc: Document): Offer[] {
  const sel = SEL.productOffers;
  if (!doc.querySelector(sel.filterForm)) throw new Error("Cardmarket answered a page that is not a product page.");
  const offers: Offer[] = [];
  for (const el of doc.querySelectorAll(sel.row)) {
    const titles = [...el.querySelectorAll(sel.attributes)].map(
      (a) => a.getAttribute("title") || a.getAttribute("data-bs-original-title") || "",
    );
    if (titles.some((t) => /^(signed|altered)$/i.test(t.trim()))) continue;
    const price = parseCmMoney(text(el.querySelector(sel.price)));
    const seller = text(el.querySelector(sel.seller));
    if (!price || !seller) continue;
    offers.push({
      seller,
      price,
      condition: conditionFromCm(text(el.querySelector(sel.condition))),
      language: rowLanguage(titles),
      foil: titles.some((t) => /^foil$/i.test(t.trim())),
      quantity: Number.parseInt(text(el.querySelector(sel.amount)), 10) || 0,
    });
  }
  return offers;
}

// --- my offers -------------------------------------------------------------------------------------------------------

/** The categories with offers on /Stock/Offers ("Singles", ...), as the last path segment of their links. */
export function parseOffersCategories(doc: Document): string[] {
  const out: string[] = [];
  for (const a of doc.querySelectorAll<HTMLAnchorElement>(SEL.offers.categoryLink)) {
    const m = /\/Stock\/Offers\/([^/?#]+)/.exec(a.getAttribute("href") ?? "");
    const category = m ? decodeURIComponent(m[1]!) : "";
    if (category && !out.includes(category)) out.push(category);
  }
  return out;
}

/** "Page 2 of 5" on a paginated list: the current and last page (1 and 1 when absent). */
export function parsePagination(doc: Document): { page: number; pages: number } {
  const m = /Page\s+(\d+)\s+of\s+(\d+)/i.exec(doc.body?.textContent ?? "");
  return m ? { page: Number(m[1]), pages: Number(m[2]) } : { page: 1, pages: 1 };
}

/** The language of an offers row from its icons' titles ("English"), or "". */
function rowLanguage(titles: string[]): string {
  for (const t of titles) {
    const code = languageFromCm(t);
    if (code in LANGUAGE_IDS) return code;
  }
  return "";
}

/** The seller's articles on one page of a "My Offers" category. */
export function parseOffersPage(doc: Document): StockRow[] {
  const rows: StockRow[] = [];
  for (const el of doc.querySelectorAll(SEL.offers.row)) {
    const articleId = el.id.replace(/^stockRow/, "");
    if (!/^\d+$/.test(articleId)) continue;
    const image = el.querySelector(SEL.offers.thumbnail)?.getAttribute("data-bs-title") ?? "";
    // .../1/DOM/319744/319744.jpg: game, set code, product id
    const img = /\/\d+\/([^/]+)\/(\d+)\/[^/"]+\.(?:jpg|jpeg|png|webp)/i.exec(image);
    const titles = [...el.querySelectorAll(SEL.offers.attributes)].map((a) => a.getAttribute("title") ?? "");
    rows.push({
      market_listing_id: articleId,
      cm_product_id: img ? Number(img[2]) : null,
      name: text(el.querySelector(SEL.offers.name)),
      set_code: img ? img[1]!.toUpperCase() : "",
      collector_number: "",
      condition: conditionFromCm(text(el.querySelector(SEL.offers.condition))),
      language: rowLanguage(titles),
      // ASSUMPTION (no foil article seen yet): a foil article has an icon titled "Foil". VERIFY on a foil offer.
      foil: titles.some((t) => /^foil$/i.test(t.trim())),
      quantity: Number.parseInt(text(el.querySelector(SEL.offers.amount)), 10) || 0,
      price: parseCmMoney(text(el.querySelector(SEL.offers.price))) ?? "0.00",
    });
  }
  return rows;
}

/**
 * The opaque first argument of the +/- buttons' jcp() call on an offers page (it names the AJAX action; the JSON
 * arguments follow it, base64). The same for every row and for + and -. Null when the page has no such button.
 */
export function parseAmountArgsPrefix(html: string): string | null {
  const m = /jcp\('([^']+)'\s*\+\s*Base64\.encode\(\s*''\s*\+\s*JSON\.stringify\(\s*\{\s*'showUserOffersRow'/.exec(html);
  return m ? m[1]! : null;
}

/** The `args` field posted to URLS.ajax(game) to add (delta > 0) or remove (delta < 0) copies of an article. */
export function amountArgs(prefix: string, articleId: string, delta: number): string {
  const json = JSON.stringify({ showUserOffersRow: "1", sign: delta < 0 ? "-1" : "1", idArticle: articleId, amount: String(Math.abs(delta)) });
  return prefix + btoa(json);
}

const decodeBase64 = (b64: string) => new TextDecoder().decode(Uint8Array.from(atob(b64.trim()), (c) => c.charCodeAt(0)));

/**
 * An AJAX action's XML answer (<ajaxResponse>, base64 values). VERIFIED (2026-11-26): an edit answers resultType
 * "success" with a systemMessage; a quantity change answers the new row (idRow, articleRow) without resultType, and an
 * empty articleRow when the last copy was removed.
 * ASSUMPTION: a refusal answers resultType "error" (or "warning") with its systemMessage.
 */
export function parseAjaxResponse(xml: string): { ok: boolean; message: string | null } {
  const doc = new DOMParser().parseFromString(xml, "text/xml");
  if (!doc.querySelector("ajaxResponse")) return { ok: false, message: "Cardmarket gave no AJAX answer (logged out?)." };
  const field = (name: string) => {
    const raw = doc.querySelector(`ajaxResponse > ${name}`)?.textContent ?? "";
    if (!raw) return "";
    try {
      return decodeBase64(raw);
    } catch {
      return raw;
    }
  };
  const type = field("resultType");
  const message = field("systemMessage");
  const messageText = message ? text(new DOMParser().parseFromString(message, "text/html").body) || null : null;
  return { ok: !type || type === "success", message: messageText };
}

/** Fields of the sell form (ListProductForm) for one article. Foil is a checkbox: only sent when set. */
export function listFields(a: { quantity: number; price: string | number; language: string; condition: string; foil: boolean; comment: string }): Record<string, string> {
  const language = LANGUAGE_IDS[a.language];
  const condition = CONDITION_IDS[a.condition];
  if (!language) throw new Error(`Language "${a.language}" is not known on Cardmarket.`);
  if (!condition) throw new Error(`Condition "${a.condition}" is not known on Cardmarket.`);
  return {
    amount: String(a.quantity),
    idLanguage: String(language),
    idCondition: String(condition),
    price: cmPrice(a.price),
    comments: a.comment ?? "",
    ...(a.foil ? { isFoil: "X" } : {}),
  };
}

/** Fields of the "Edit article" form for all `copies` copies of an article. */
export function editFields(a: { copies: number; price: string | number; language: string; condition: string; foil: boolean; comment: string }): Record<string, string> {
  const language = LANGUAGE_IDS[a.language];
  const condition = CONDITION_TO_CM[a.condition];
  if (!language) throw new Error(`Language "${a.language}" is not known on Cardmarket.`);
  if (!condition) throw new Error(`Condition "${a.condition}" is not known on Cardmarket.`);
  return {
    condition,
    idLanguage: String(language),
    price: cmPrice(a.price),
    comments: a.comment ?? "",
    editAmount: String(a.copies),
    ...(a.foil ? { isFoil: "on" } : {}),
  };
}

/** A price as the forms take it ("98,50"; VERIFIED with a comma). */
export function cmPrice(price: string | number): string {
  const n = Number(price);
  if (!Number.isFinite(n) || n <= 0) throw new Error(`Invalid price "${price}".`);
  return n.toFixed(2).replace(".", ",");
}

/** Order ids linked from a sales list page, in page order, without duplicates. */
export function parseSalesList(doc: Document): string[] {
  const ids: string[] = [];
  for (const a of doc.querySelectorAll(SEL.salesOrderLink)) {
    const m = /\/Orders\/(\d+)(?:[/?#]|$)/.exec(a.getAttribute("href") ?? "");
    if (m && !ids.includes(m[1]!)) ids.push(m[1]!);
  }
  return ids;
}

// VERIFIED (2026-12-11): an order's articles are SEL.order.articleRow rows whose data-* attributes carry everything
// (see there); the article id is the seller's stock article (the listing's market id). ASSUMPTION: a foil article has
// an icon titled "Foil" in its row, as on the product offers (no foil order yet to check).
function articleRow(row: Element, orderId: string, index: number): OrderItemRow {
  const attr = (n: string) => row.getAttribute(`data-${n}`) ?? "";
  const articleId = attr("article-id");
  return {
    market_item_id: articleId ? `${orderId}-${articleId}` : `${orderId}-${index + 1}`,
    market_listing_id: articleId || undefined,
    name: attr("name"),
    expansion: attr("expansion-name"),
    condition: conditionFromCm(attr("condition")),
    language: languageFromCm(attr("language")),
    foil: !!row.querySelector("[title='Foil']"),
    quantity: Number.parseInt(attr("amount"), 10) || 1,
    price: parseCmMoney(attr("price")),
  };
}

/** A data-* amount of the order summary ("8.63", "48"), as "8.63"; null when absent. */
function summaryAmount(summary: Element | null, name: string): string | null {
  const raw = summary?.getAttribute(`data-${name}`);
  const n = raw ? Number(raw) : Number.NaN;
  return Number.isFinite(n) ? n.toFixed(2) : null;
}

/** Parse an order page. state comes from the sales list it was found on (Paid / Sent). */
export function parseOrderPage(doc: Document, orderId: string, state: OrderState): OrderRow {
  const o = SEL.order;
  const address = doc.querySelector(o.address);
  const part = (sel: string) => text(address?.querySelector(sel));
  const cityLine = part(o.addressCity);
  const cityMatch = /^(\S*\d\S*)\s+(.*)$/.exec(cityLine);
  const method = text(doc.querySelector(o.shippingMethod));

  const dates: { paid: string | null; sent: string | null } = { paid: null, sent: null };
  for (const box of doc.querySelectorAll(o.timelineBox)) {
    const [labelDiv, dateDiv] = box.querySelectorAll(":scope > div");
    const label = text(labelDiv);
    // Date and time are two spans with no space between them in the markup.
    const date = parseCmDate([...(dateDiv?.querySelectorAll("span") ?? [])].map((s) => text(s)).join(" "));
    if (LABELS.paid.test(label)) dates.paid = date;
    else if (LABELS.sent.test(label)) dates.sent = date;
  }

  const summary = doc.querySelector(o.summary);
  const sums = {
    items: summaryAmount(summary, "item-value"),
    shipping: summaryAmount(summary, "shipping-price"),
    fee: null as string | null,
    total: summaryAmount(summary, "total-price"),
    currency: parseCmCurrency(text(summary?.querySelector(o.summaryTotal))),
  };

  const tracking = doc.querySelector(o.trackingCode);
  const name = part(o.addressName);
  const country = part(o.addressCountry);
  return {
    market_order_id: orderId,
    state,
    buyer_username: text(doc.querySelector(o.buyer)),
    buyer_name: name,
    ship_name: name,
    ship_street: [part(o.addressStreet), part(o.addressExtra)].filter(Boolean).join(", "),
    ship_zip: cityMatch ? cityMatch[1]! : "",
    ship_city: cityMatch ? cityMatch[2]! : cityLine,
    ship_province: "",
    ship_country: country,
    ship_country_code: countryCodeFromCm(country),
    ship_note: "",
    shipping_method: method,
    tracked: LABELS.trackedMethod.test(method),
    tracking_code: (tracking instanceof HTMLInputElement ? tracking.value : text(tracking)).trim(),
    paid_at: dates.paid,
    sent_at: dates.sent,
    items_total: sums.items,
    shipping_cost: sums.shipping,
    market_fee: sums.fee,
    total: sums.total,
    net: sums.total !== null && sums.fee !== null ? (Number(sums.total) - Number(sums.fee)).toFixed(2) : null,
    currency: sums.currency,
    items: [...doc.querySelectorAll(o.articleRow)].map((row, i) => articleRow(row, orderId, i)),
  };
}

// VERIFIED (2026-12-11, a real sent order, fixture transactions-order.html): Account → Transactions → "Show all
// transactions" filtered with ?referenceId=<order id> lists the order's movements in #TransactionDetails: one tbody row
// each, whose cells follow the header (Date, -, Transaction, Category, Subcategory, Counterpart, -, Reference, -,
// Amount): the 5th cell is the subcategory ("Sales", "Commissions", "Revert Commission", "Commission Refunds"), the
// reference cell links to /Orders/<id>, the amount is a .text-end span ("-0,23 €"). The commission is posted with the
// sale when the order is sent; date-range filters are not used (they answer nothing across months).
const COMMISSION = "Commissions";
const COMMISSION_BACK = ["Revert Commission", "Commission Refunds"];

/** The commission Cardmarket took on order orderId, in euros ("0.23"): commissions less reverts and refunds, never
 * below 0; null when the page has no commission for it (not posted yet). */
export function parseOrderCommission(doc: Document, orderId: string): string | null {
  let taken = 0;
  let back = 0;
  let found = false;
  for (const row of doc.querySelectorAll("#TransactionDetails tbody tr")) {
    const ref = [...row.querySelectorAll("a[href*='/Orders/']")].some((a) => /\/Orders\/(\d+)/.exec(a.getAttribute("href") ?? "")?.[1] === orderId);
    if (!ref) continue;
    const subcategory = text(row.querySelector("td:nth-child(5)"));
    const amount = Math.abs(Number(parseCmMoney(text(row.querySelector("td.text-end span")))) || 0);
    if (subcategory === COMMISSION) {
      taken += amount;
      found = true;
    } else if (COMMISSION_BACK.includes(subcategory)) back += amount;
  }
  return found ? Math.max(0, taken - back).toFixed(2) : null;
}

// --- bulk listing and direct edit -------------------------------------------------------------------------------------

// VERIFIED (2026-11-29/30, a private account, real listings removed afterwards):
// - "List bulk cards" (/Stock/ListingMethods/BulkListing?idExpansion=<id>&idRarity=&sortBy=number[&site=N]) shows an
//   expansion's products 100 per page: rows tr#BulkListingRow<i> with the English name ("Forest (V.4)" when the
//   expansion has several versions of a name; no collector number), a rarity title, and the inputs idProduct[i],
//   idLanguage[i], idCondition[i], isFoil[i], isSigned[i], comments[i], amount[i] (max 32), price[i]. The page warns:
//   "If you try to list more than 100 different articles, some articles may not be listed. Please list no more than
//   100 single articles." The page without an expansion has only the expansion select (no __cmtkn).
// - The rows are posted (form #BulkListingForm, data-ajax-action) to URLS.ajax(game, BULK_ACTION) with the session's
//   __cmtkn: any products of the game (rows of several expansions, the same product twice with other conditions), the
//   bulk page need not be open. isFoil[i]=on lists a foil article (the offers row then has an icon titled "Foil").
// - The answer is the usual <ajaxResponse>: resultType "success" ("Your articles are on sale now.") with
//   newArticleRows, the new articles as "My Offers" rows. When some rows are refused, resultType is "error" with a
//   systemMessage naming them ("Lightning Bolt: This product does not exist as specified. Please try again.") and
//   newArticleRows still holds the articles created. Without (or with a stale) __cmtkn: "error", "The form has
//   expired. Please try again. Please refresh the page" (Italian site: "Il form non è più valido"), nothing created.
// - __cmtkn is on pages with a form (product pages, a bulk page of an expansion, "My Offers" with articles), not on
//   an empty "My Offers" nor on the bulk page without an expansion.
// - An article is edited with one post to URLS.ajax(game, EDIT_ACTION): __cmtkn, idArticle and editFields() (no need
//   to open the "Edit article" modal): resultType "success", "Your request was executed successfully".

export const BULK_MAX_ROWS = 100;
export const BULK_MAX_AMOUNT = 32;
export const BULK_ACTION = "Article_BulkListProduct";
export const EDIT_ACTION = "Article_EditSingleArticle";

export interface CmExpansionOption {
  id: number;
  name: string;
}

/** The game's expansions in the bulk listing's select (the page has it twice: desktop and mobile). */
export function parseBulkExpansions(doc: Document): CmExpansionOption[] {
  const out: CmExpansionOption[] = [];
  for (const o of doc.querySelectorAll<HTMLOptionElement>("select[name='idExpansion'] option")) {
    const id = Number(o.getAttribute("value"));
    if (Number.isInteger(id) && id > 0 && !out.some((e) => e.id === id)) out.push({ id, name: text(o) });
  }
  return out;
}

export interface CmBulkRow {
  productId: number;
  /** The English name, with " (V.n)" when the expansion has several versions of it. */
  name: string;
  rarity: string;
  path: string;
}

/** The products of one bulk listing page, in page order. */
export function parseBulkPage(doc: Document): CmBulkRow[] {
  const rows: CmBulkRow[] = [];
  for (const tr of doc.querySelectorAll("#BulkListingForm tr[id^='BulkListingRow']")) {
    if (!/^BulkListingRow\d+$/.test(tr.id)) continue;
    const productId = Number(tr.querySelector<HTMLInputElement>("input[name^='idProduct[']")?.value);
    if (!Number.isInteger(productId) || productId <= 0) continue;
    const link = tr.querySelector(".col-product a");
    rows.push({
      productId,
      name: text(link),
      rarity: tr.querySelector(".rarity-symbol")?.getAttribute("title")?.trim() ?? "",
      path: pathOf(link?.getAttribute("href") ?? ""),
    });
  }
  return rows;
}

/** The session's form token on a page, or null when the page has no form carrying it. */
export function parseCmToken(doc: Document): string | null {
  return doc.querySelector<HTMLInputElement>("input[name='__cmtkn']")?.value || null;
}

/** One article of a bulk listing (CardLedger codes). */
export interface BulkRow {
  productId: number;
  quantity: number;
  price: string | number;
  language: string;
  condition: string;
  foil: boolean;
  comment: string;
}

/** The posted fields of bulk rows, in order (row i: idProduct[i], ...; isFoil[i] only for a foil article). */
export function bulkFields(rows: BulkRow[]): Array<[string, string]> {
  if (rows.length > BULK_MAX_ROWS) throw new Error(`A bulk listing takes at most ${BULK_MAX_ROWS} articles (got ${rows.length}).`);
  const out: Array<[string, string]> = [];
  rows.forEach((r, i) => {
    if (r.quantity > BULK_MAX_AMOUNT) throw new Error(`A bulk listing row takes at most ${BULK_MAX_AMOUNT} copies (got ${r.quantity}).`);
    if (r.quantity < 1) throw new Error(`A bulk listing row takes at least 1 copy (got ${r.quantity}).`);
    const language = LANGUAGE_IDS[r.language];
    const condition = CONDITION_IDS[r.condition];
    if (!language) throw new Error(`Language "${r.language}" is not known on Cardmarket.`);
    if (!condition) throw new Error(`Condition "${r.condition}" is not known on Cardmarket.`);
    const price = Number(r.price);
    if (!Number.isFinite(price) || price <= 0) throw new Error(`Invalid price "${r.price}".`);
    out.push(
      [`idProduct[${i}]`, String(r.productId)],
      [`idLanguage[${i}]`, String(language)],
      [`idCondition[${i}]`, String(condition)],
      [`comments[${i}]`, r.comment ?? ""],
      [`amount[${i}]`, String(r.quantity)],
      [`price[${i}]`, price.toFixed(2)],
    );
    if (r.foil) out.push([`isFoil[${i}]`, "on"]);
  });
  return out;
}

/** A bulk listing's answer: success, the message, and the articles it created ("My Offers" rows). */
export function parseBulkAnswer(xml: string): { ok: boolean; message: string | null; rows: StockRow[] } {
  const { ok, message } = parseAjaxResponse(xml);
  const doc = new DOMParser().parseFromString(xml, "text/xml");
  const raw = doc.querySelector("ajaxResponse > newArticleRows")?.textContent ?? "";
  let rowsHtml = "";
  try {
    rowsHtml = raw ? decodeBase64(raw) : "";
  } catch {
    rowsHtml = "";
  }
  const rows = rowsHtml ? parseOffersPage(new DOMParser().parseFromString(rowsHtml, "text/html")) : [];
  return { ok, message, rows };
}

/** Is this Cardmarket's answer to a post without a valid form token? */
export function isInvalidFormMessage(message: string | null): boolean {
  return /form has expired|form is no longer valid|form non è più valido/i.test(message ?? "");
}

/** Fields of a direct edit post (EDIT_ACTION): the edit form's fields plus the article id. */
export function directEditFields(articleId: string, a: Parameters<typeof editFields>[0]): Record<string, string> {
  return { idArticle: articleId, ...editFields(a) };
}

// ASSUMPTION: Cardmarket's forms are plain HTML forms posted to their action with the session cookie (the generic
// helpers live in lib/forms.ts).
export { formAction, formData } from "../../lib/forms";
