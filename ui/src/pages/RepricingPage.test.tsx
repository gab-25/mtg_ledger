import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../api/repricing";
import type { RepricingPreview, Rule } from "../api/repricing";
import { useShownUrl } from "@/test/location";
import { mockMe, renderPage } from "../test/renderPage";
import { conditionText, thenText } from "./RuleDialog";

vi.mock("../api/account");
vi.mock("../api/repricing");
vi.mock("../api/collection");

/** The URL on screen. */
function Probe() {
  const { pathname, search } = useShownUrl();
  return <output data-testid="location">{pathname + search}</output>;
}

const rule = (over: Partial<Rule> = {}): Rule => ({
  id: 1, name: "High value: match trend", kind: "price", markets: "all",
  conditions: [{ field: "condition", op: "in", value: ["NM", "EX"] }, { field: "market", op: "gte", value: "20.00" }],
  reference: "market", adjust_pct: "-2.00", adjust_abs: "0.00", round_to: "", interval_days: null, enabled: true, draft: false,
  position: 1, created_at: "2026-11-01T10:00:00Z", updated_at: "2026-11-01T10:00:00Z",
  stats: { matched: 2140, last_moved: 61, last_blocked: null }, ...over,
});

const RULES: Rule[] = [
  rule(),
  rule({ id: 2, name: "Same net as Cardmarket", markets: "ct", position: 2, conditions: [{ field: "both_markets", op: "eq", value: true }],
    reference: "other_market", adjust_pct: "0.00", adjust_abs: "0.30", stats: { matched: 7820, last_moved: null, last_blocked: null } }),
  rule({ id: 3, name: "Stale stock discount", kind: "over_time", position: 3, enabled: false,
    conditions: [{ field: "listed_days", op: "gte", value: "90" }], reference: "current", adjust_pct: "-10.00", interval_days: 30,
    stats: { matched: 2031, last_moved: 0, last_blocked: null } }),
  rule({ id: 4, name: "Never below cost", kind: "floor", position: 4, conditions: [], reference: "cost", adjust_pct: "15.00",
    stats: { matched: 20246, last_moved: 0, last_blocked: 37 } }),
  rule({ id: 5, name: "Foils premium", position: 5, enabled: false, draft: true, conditions: [{ field: "foil", op: "eq", value: true }],
    adjust_pct: "5.00", stats: { matched: 1310, last_moved: null, last_blocked: null } }),
];

const preview = (over: Partial<RepricingPreview> = {}): RepricingPreview => ({
  totals: { changes: 486, raised: 173, lowered: 313, value_delta: "1212.40", blocked: 37, by_market: { cm: 312, ct: 174 } },
  biggest: [
    { listing_id: 9, name: "Mana Crypt", set_code: "EMA", condition: "NM", foil: false, market: "cm", from: "159.00", to: "164.60" },
    { listing_id: 8, name: "Sheoldred", set_code: "DMU", condition: "EX", foil: true, market: "ct", from: "61.00", to: "57.00" },
  ],
  results: [], count: 486, page: 1, num_pages: 10, ...over,
});

describe("RepricingPage", () => {
  beforeEach(() => {
    localStorage.clear();
    mockMe();
    vi.mocked(api.getRules).mockResolvedValue({ results: RULES });
    vi.mocked(api.getPreview).mockResolvedValue(preview());
    vi.mocked(api.updateRule).mockResolvedValue({ messages: [{ level: "success", text: "Rule updated." }] });
    vi.mocked(api.reorderRules).mockResolvedValue({ messages: [] });
    vi.mocked(api.deleteRule).mockResolvedValue({ messages: [{ level: "success", text: "Rule deleted." }] });
    vi.mocked(api.runRepricing).mockResolvedValue({ messages: [{ level: "success", text: "486 prices changed." }], run_id: 3, changes: 486, raised: 173, lowered: 313 });
  });

  it("shows the rules in order with their pills, conditions, action and stats", async () => {
    renderPage("/mtg/repricing");
    expect(await screen.findByRole("heading", { level: 1, name: "Repricing rules" })).toBeInTheDocument();
    expect(document.title).toBe("Repricing rules · MTG Ledger");
    expect(screen.getByRole("link", { name: "History" })).toHaveAttribute("href", "/mtg/repricing/history");
    expect(screen.getByRole("link", { name: "+ New rule" })).toHaveAttribute("href", "/mtg/repricing?rule=new");
    expect(screen.getByText(/first rule that matches a listing sets its price/)).toBeInTheDocument();

    const cards = within(screen.getByRole("region", { name: "Rules" })).getAllByRole("listitem");
    expect(cards.map((c) => c.getAttribute("aria-label"))).toEqual(RULES.map((r) => r.name));
    const first = cards[0];
    expect(first).toHaveTextContent(/^1High value: match trendAll marketsPrice/);
    expect(within(first).getByText("Price")).toHaveAttribute("data-tone", "info");
    expect(within(first).getAllByText(/./, { selector: "[data-slot=condition]" }).map((e) => e.textContent)).toEqual(["NM or EX", "market ≥ €20"]);
    expect(within(first).getByText("market −2%", { selector: "[data-slot=then]" })).toBeInTheDocument();
    expect(first).toHaveTextContent("2,140 listings · last run moved 61 prices");
    expect(within(first).getByRole("switch", { name: "Rule High value: match trend on" })).toHaveAttribute("aria-checked", "true");
    expect(within(first).getByRole("link", { name: "Edit High value: match trend" })).toHaveAttribute("href", "/mtg/repricing?rule=1");
    expect(within(first).getByRole("button", { name: /up/ })).toBeDisabled();

    expect(within(cards[1]).getByText("CardTrader")).toHaveAttribute("data-market", "ct");
    expect(within(cards[1]).getByText("listed on both markets")).toBeInTheDocument();
    expect(within(cards[1]).getByText("other market's price +€0.30")).toBeInTheDocument();
    expect(cards[1]).toHaveTextContent("7,820 listings");
    expect(within(cards[2]).getByText("Over time")).toHaveAttribute("data-tone", "off");
    expect(within(cards[2]).getByText("listed ≥ 90 days")).toBeInTheDocument();
    expect(within(cards[2]).getByText("−10% every 30 days")).toBeInTheDocument();
    expect(cards[2]).toHaveAttribute("data-state", "off");
    expect(cards[2]).toHaveTextContent("Off");
    expect(within(cards[3]).getByText("Floor")).toHaveAttribute("data-tone", "warn");
    expect(within(cards[3]).getByText("any listing")).toBeInTheDocument();
    expect(within(cards[3]).getByText("at least cost +15%")).toBeInTheDocument();
    expect(cards[3]).toHaveTextContent("blocked 37 price drops last run");
    expect(cards[4]).toHaveAttribute("data-state", "draft");
    expect(cards[4]).toHaveTextContent("Draft");
    expect(within(cards[4]).getByRole("button", { name: /down/ })).toBeDisabled();
    expect(screen.getByRole("link", { name: "+ Add rule" })).toHaveAttribute("href", "/mtg/repricing?rule=new");
  });

  it("the switch turns a rule off, on, and a draft on", async () => {
    renderPage("/mtg/repricing");
    await userEvent.click(await screen.findByRole("switch", { name: "Rule High value: match trend on" }));
    await waitFor(() => expect(api.updateRule).toHaveBeenCalledWith(1, { enabled: false }));
    await userEvent.click(screen.getByRole("switch", { name: "Rule Stale stock discount on" }));
    await waitFor(() => expect(api.updateRule).toHaveBeenCalledWith(3, { enabled: true }));
    await userEvent.click(screen.getByRole("switch", { name: "Rule Foils premium on" }));
    await waitFor(() => expect(api.updateRule).toHaveBeenCalledWith(5, { enabled: true, draft: false }));
    expect(await screen.findByText("Rule updated.")).toBeInTheDocument();
  });

  it("moves a rule up or down and deletes one after confirming", async () => {
    renderPage("/mtg/repricing");
    await userEvent.click(await screen.findByRole("button", { name: "Move Same net as Cardmarket up" }));
    await waitFor(() => expect(api.reorderRules).toHaveBeenCalledWith([2, 1, 3, 4, 5]));
    await userEvent.click(screen.getByRole("button", { name: "Move Same net as Cardmarket down" }));
    await waitFor(() => expect(api.reorderRules).toHaveBeenLastCalledWith([1, 3, 2, 4, 5]));

    const confirm = vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValueOnce(true);
    await userEvent.click(screen.getByRole("button", { name: "Delete Never below cost" }));
    expect(confirm).toHaveBeenCalledWith('Delete the rule "Never below cost"?');
    expect(api.deleteRule).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Delete Never below cost" }));
    await waitFor(() => expect(api.deleteRule).toHaveBeenCalledWith(4));
    expect(await screen.findByText("Rule deleted.")).toBeInTheDocument();
  });

  it("the preview shows the totals and the biggest changes; Run now runs the rules and reloads", async () => {
    renderPage("/mtg/repricing");
    const aside = await screen.findByRole("complementary", { name: "Preview" });
    expect(aside).toHaveTextContent("Runs when you press Run now, and on each market at every sync, once its prices are read.");
    expect(within(aside).queryByRole("link", { name: "Account" })).toBeNull();
    const dl = await within(aside).findByLabelText("Preview totals");
    expect(dl).toHaveTextContent("Prices to change486");
    expect(dl).toHaveTextContent("Raised173");
    expect(dl).toHaveTextContent("Lowered313");
    expect(dl).toHaveTextContent("Stock value+€1,212.40");
    expect(within(dl).getByText("+€1,212.40")).toHaveAttribute("data-tone", "ok");
    expect(within(dl).getByText("313")).toHaveAttribute("data-tone", "bad");
    expect(dl).toHaveTextContent("312 on Cardmarket, 174 on CardTrader · 37 price drops held by floors");

    const biggest = within(within(aside).getByRole("list", { name: "Biggest changes" })).getAllByRole("listitem");
    expect(biggest[0]).toHaveTextContent("Mana Crypt · EMA NM€159.00€164.60");
    expect(within(biggest[0]).getByText("€164.60")).toHaveAttribute("data-tone", "ok");
    expect(biggest[1]).toHaveTextContent("Sheoldred · DMU EX foil€61.00€57.00");
    expect(within(biggest[1]).getByText("€57.00")).toHaveAttribute("data-tone", "bad");
    expect(within(aside).getByRole("link", { name: "Full preview" })).toHaveAttribute("href", "/mtg/repricing/preview");

    expect(api.getRules).toHaveBeenCalledTimes(1);
    await userEvent.click(within(aside).getByRole("button", { name: "Run now" }));
    await waitFor(() => expect(api.runRepricing).toHaveBeenCalledTimes(1));
    expect(await screen.findByText("486 prices changed.")).toBeInTheDocument();
    await waitFor(() => expect(api.getRules).toHaveBeenCalledTimes(2));
    expect(api.getPreview).toHaveBeenCalledTimes(2);
  });

  it("without rules or changes it says so", async () => {
    vi.mocked(api.getRules).mockResolvedValue({ results: [] });
    vi.mocked(api.getPreview).mockResolvedValue(preview({ biggest: [], totals: { changes: 0, raised: 0, lowered: 0, value_delta: "0.00", blocked: 0, by_market: { cm: 0, ct: 0 } } }));
    renderPage("/mtg/repricing");
    expect(await screen.findByText("No rules yet: prices change only when you edit them.")).toBeInTheDocument();
    expect(await screen.findByText("No price would change now.")).toBeInTheDocument();
    expect(screen.getByLabelText("Preview totals")).toHaveTextContent("Stock value€0.00");
  });

  it("the full preview lists every change, by market and page", async () => {
    vi.mocked(api.getPreview).mockResolvedValue(preview({
      results: [{ listing_id: 9, item_id: 90, name: "Mana Crypt", set_code: "EMA", condition: "NM", language: "EN", foil: false, market: "cm",
        from: "159.00", to: "164.60", rule: "High value: match trend", floor_rule: null, blocked_by_floor: false },
      { listing_id: 7, item_id: 70, name: "Llanowar Elves", set_code: "M19", condition: "EX", language: "IT", foil: true, market: "ct",
        from: "0.40", to: "0.25", rule: null, floor_rule: "Bulk floor", blocked_by_floor: true }],
      page: 2,
    }));
    renderPage("/mtg/repricing/preview?market=ct&page=2");
    expect(await screen.findByRole("heading", { level: 1, name: "Full preview" })).toBeInTheDocument();
    expect(api.getPreview).toHaveBeenCalledWith(new URLSearchParams("market=ct&page=2"));
    expect(screen.getByText(/What Run now would change: 486 prices \(173 up, 313 down, stock value \+€1,212.40\)/)).toBeInTheDocument();
    const rows = within(screen.getByRole("region", { name: "Price changes" })).getAllByRole("row");
    expect(rows[1]).toHaveTextContent("Mana CryptEMA · NM · ENCM€159.00€164.60High value: match trend");
    expect(rows[2]).toHaveTextContent("Llanowar ElvesM19 · EX · ITfoilCT€0.40€0.25No price rule· floor: Bulk floorHeld by floor");
    expect(within(rows[2]).getByText("Held by floor")).toHaveAttribute("data-tone", "warn");
    expect(screen.getByText("Showing 2 of 486")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Next" })).toHaveAttribute("href", "/mtg/repricing/preview?market=ct&page=3");
  });

  it("the full preview sorts and filters from the headers (market, set, card search), back to the first page", async () => {
    vi.mocked(api.getPreview).mockResolvedValue(preview({
      results: [{ listing_id: 9, item_id: 90, name: "Mana Crypt", set_code: "EMA", condition: "NM", language: "EN", foil: false, market: "cm",
        from: "159.00", to: "164.60", rule: null, floor_rule: null, blocked_by_floor: false }],
      page: 2,
    }));
    const user = userEvent.setup();
    renderPage("/mtg/repricing/preview?page=2");
    await user.click(await screen.findByRole("button", { name: /^From, / }));
    await user.click(await screen.findByRole("button", { name: "Ascending" }));
    await waitFor(() => expect(api.getPreview).toHaveBeenLastCalledWith(new URLSearchParams("ordering=old")));
    await user.click(screen.getByRole("button", { name: /^Market, / }));
    await user.click(await screen.findByRole("checkbox", { name: "CardTrader" }));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getPreview).toHaveBeenLastCalledWith(new URLSearchParams("market=ct&ordering=old")));
    await user.click(screen.getByRole("button", { name: /^Card, / }));
    await user.click(await screen.findByRole("checkbox", { name: "EMA" }));
    await user.type(screen.getByRole("textbox", { name: "Card" }), "crypt");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getPreview).toHaveBeenLastCalledWith(new URLSearchParams("market=ct&q=crypt&set=EMA&ordering=old")));
    expect(screen.getByText("Card: crypt")).toBeInTheDocument();
  });

  it("no preview changes for a filter keep the headers and the chips", async () => {
    vi.mocked(api.getPreview).mockResolvedValue(preview({ results: [], count: 0, num_pages: 1 }));
    renderPage("/mtg/repricing/preview?market=ct");
    expect(await screen.findByText("No price changes match the filters.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Market, / })).toBeInTheDocument();
    expect(screen.getByText("Market: CardTrader")).toBeInTheDocument();
  });
});

describe("rule texts", () => {
  it("renders the conditions and the action as the cards say them", () => {
    const games = [{ slug: "pokemon", name: "Pokémon" }, { slug: "mtg", name: "Magic" }];
    expect(conditionText({ field: "game", op: "in", value: ["pokemon", "mtg"] }, games)).toBe("Pokémon or Magic");
    expect(conditionText({ field: "set", op: "in", value: ["MH2", "LTR"] })).toBe("set MH2 or LTR");
    expect(conditionText({ field: "foil", op: "eq", value: false })).toBe("Not foil");
    expect(conditionText({ field: "is_product", op: "eq", value: true })).toBe("Sealed");
    expect(conditionText({ field: "cost_known", op: "eq", value: true })).toBe("cost known");
    expect(conditionText({ field: "market", op: "between", value: ["1", "20.00"] })).toBe("market €1–€20");
    expect(conditionText({ field: "market", op: "lte", value: "0.25" })).toBe("market ≤ €0.25");
    const base = { kind: "price", reference: "market", adjust_pct: "0", adjust_abs: "0", interval_days: null } as const;
    expect(thenText(base)).toBe("market");
    expect(thenText({ ...base, adjust_pct: "5.00", adjust_abs: "-0.01" })).toBe("market +5% −€0.01");
    expect(thenText({ ...base, kind: "floor", reference: "cost", adjust_abs: "0.20" })).toBe("at least cost +€0.20");
  });
});

describe("URL", () => {
  beforeEach(() => {
    vi.mocked(api.getRules).mockResolvedValue({ results: RULES });
    vi.mocked(api.getPreview).mockResolvedValue(preview());
  });

  it("?rule=abc opens no dialog and is dropped, with the unknown params", async () => {
    mockMe();
    renderPage("/mtg/repricing?rule=abc&zzz=1", <Probe />);
    await screen.findByRole("heading", { level: 1, name: "Repricing rules" });
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/repricing$/));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("?rule=new opens the new rule dialog", async () => {
    mockMe();
    renderPage("/mtg/repricing?rule=new");
    expect(await screen.findByRole("heading", { name: "New repricing rule" })).toBeInTheDocument();
  });
});
