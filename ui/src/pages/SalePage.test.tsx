import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { useRouter } from "@tanstack/react-router";
import userEvent from "@testing-library/user-event";
import * as account from "../api/account";
import * as collection from "../api/collection";
import * as repricing from "../api/repricing";
import * as api from "../api/sale";
import type { ListingStats, Listings, SaleRow } from "../api/sale";
import { useShownUrl } from "@/test/location";
import { useExtension } from "../extension";
import { me, mockMe, renderPage } from "../test/renderPage";

vi.mock("../api/account");
vi.mock("../api/collection");
vi.mock("../api/repricing");
vi.mock("../api/sale");
vi.mock("../extension");

function mockExtension(over: Partial<ReturnType<typeof useExtension>> = {}) {
  vi.mocked(useExtension).mockReturnValue({
    available: true, checking: false, paired: true, version: "1.0.0", ship: vi.fn(), ...over,
  });
}

const STATUSES: [string, string][] = [
  ["published", "Published"], ["to_publish", "To publish"], ["paused", "Paused"], ["error", "Error"], ["sold", "Sold"],
];

function sale(over: Partial<SaleRow> = {}): SaleRow {
  return {
    item_id: 7, market: "ct", name: "Counterspell", set_code: "DMR", condition: "NM", language: "EN", foil: false, quantity: 1,
    price: "0.80", status: "to_publish", error_message: "", listed_at: null, badge: { label: "To publish", tone: "pending" },
    market_price: null, market_offers: null, market_price_at: null, vs_market: null, ...over,
  };
}

function listings(over: Partial<Listings> = {}): Listings {
  return {
    stats: { active: 4, value: "123.40", sold_month: 2, to_publish: 1, paused: 0, error: 0, below_market: 0 },
    market: "", status: "", below_market: false, results: [sale()],
    by_market: {
      cm: { active: 1, value: "23.40", sold_month: 0, to_publish: 0, paused: 0, error: 0, below_market: 0 },
      ct: { active: 3, value: "100.00", sold_month: 2, to_publish: 1, paused: 0, error: 0, below_market: 0 },
    },
    ...over,
  };
}

const ZERO: ListingStats = { active: 0, value: "0", sold_month: 0, to_publish: 0, paused: 0, error: 0, below_market: 0 };

beforeEach(() => {
  mockMe();
  mockExtension();
  vi.mocked(collection.getChoices).mockResolvedValue({ conditions: [], languages: [], listing_statuses: STATUSES });
});

/** The URL on screen, and a Back button. */
function Probe({ back }: { back?: boolean }) {
  const router = useRouter();
  const { pathname, search } = useShownUrl();
  return (
    <>
      <output data-testid="location">{pathname + search}</output>
      {back && <button type="button" data-testid="back" onClick={() => router.history.back()}>router back</button>}
    </>
  );
}

describe("SalePage", () => {
  it("pending badge is per game", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    renderPage("/pokemon/sale");
    await screen.findByRole("heading", { name: "Listings" });
    expect(account.getMe).toHaveBeenCalledWith("pokemon");
  });

  it("shows stats and listings, no Sync button (the extension's popup syncs)", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    renderPage("/mtg/sale/");
    expect(await screen.findByRole("heading", { name: "Listings" })).toBeInTheDocument();
    const stats = screen.getByRole("region", { name: "Sales summary" });
    expect(within(stats).getByText("€123")).toBeInTheDocument();
    expect(within(stats).getByText("1 Cardmarket · 3 CardTrader")).toBeInTheDocument();
    expect(within(stats).getByText("€23 Cardmarket · €100 CardTrader")).toBeInTheDocument();
    expect(within(stats).getByText("0 Cardmarket · 1 CardTrader")).toBeInTheDocument();
    expect(within(stats).getByText("1")).toHaveAttribute("data-tone", "warn");
    expect(screen.queryByRole("button", { name: /^Sync/ })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Publish/ })).not.toBeInTheDocument();
    const table = screen.getByRole("table");
    for (const header of ["Card", "Market", "Qty", "Your price", "Market price", "Listed", "Status", "Actions"]) {
      expect(within(table).getByRole("columnheader", { name: new RegExp(`^${header}(,|$)`) })).toBeInTheDocument();
    }
    const names = within(table).getAllByRole("columnheader").map((h) => h.textContent);
    expect(names.indexOf("Market price")).toBe(names.indexOf("Your price") + 1);
    const [, row] = within(table).getAllByRole("row");
    expect(within(row).getByText("Counterspell")).toBeInTheDocument();
    expect(within(row).getByText("DMR · NM · EN")).toBeInTheDocument();
    expect(within(row).getByLabelText("CardTrader")).toHaveAttribute("data-market", "ct");
    expect(within(row).getByText("€0.80")).toBeInTheDocument();
    expect(within(row).getByText("To publish")).toHaveAttribute("data-tone", "warn");
    const edit = within(row).getByRole("link", { name: "Edit Counterspell on CardTrader" });
    expect(edit).toHaveAttribute("href", "/mtg/sale?sell=7");
    expect(screen.getByRole("link", { name: "All" })).toHaveAttribute("aria-current", "true");
    expect(screen.getByText("Showing 1 listing")).toBeInTheDocument();
    expect(document.title).toBe("Listings · CardLedger");
  });

  it("filters by status and shows foil and copies", async () => {
    vi.mocked(api.getListings).mockResolvedValue(
      listings({ status: "paused", results: [sale({ foil: true, quantity: 2, status: "paused", badge: { label: "Paused", tone: "neutral" } })] }),
    );
    renderPage("/mtg/sale/?status=paused");
    const row = within(await screen.findByRole("table")).getAllByRole("row")[1];
    expect(within(row).getByText("Foil")).toBeInTheDocument();
    expect(within(row).getByText("2")).toBeInTheDocument();
    expect(within(row).getByText("Paused", { selector: "[data-tone]" })).toHaveAttribute("data-tone", "off");
    expect(api.getListings).toHaveBeenCalledWith("mtg", new URLSearchParams("status=paused"));
    const tabs = screen.getByRole("navigation", { name: "Filter by status" });
    expect(within(tabs).getAllByRole("link").map((a) => a.textContent)).toEqual(["Live", "Underpriced", "To publish", "Paused", "Errors", "All"]);
    expect(within(tabs).getByRole("link", { name: "Paused" })).toHaveAttribute("aria-current", "true");
    expect(within(tabs).getByRole("link", { name: "Errors" })).toHaveAttribute("href", "/mtg/sale?status=error");
    expect(within(tabs).getByRole("link", { name: "All" })).toHaveAttribute("href", "/mtg/sale");
  });

  it("an invalid status, market or listing and an unknown param are ignored, as in the API call and the URL", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    renderPage("/mtg/sale?status=boh&market=zz&sell=abc&zzz=1", <Probe />);
    await screen.findByRole("heading", { name: "Listings" });
    expect(api.getListings).toHaveBeenLastCalledWith("mtg", new URLSearchParams());
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/sale$/));
  });

  it("the Market column replaces the market switch: one market's KPIs, totals with two, kept by the tabs", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    const user = userEvent.setup();
    renderPage("/mtg/sale/?status=published", <Probe />);
    await screen.findByRole("table");
    expect(screen.queryByRole("radiogroup", { name: "Market" })).not.toBeInTheDocument();
    vi.mocked(api.getListings).mockResolvedValue(listings({ market: "cm", status: "published", results: [sale({ market: "cm" })] }));
    await user.click(screen.getByRole("button", { name: /^Market, / }));
    await user.click(await screen.findByRole("checkbox", { name: "Cardmarket" }));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(api.getListings).toHaveBeenLastCalledWith("mtg", new URLSearchParams("status=published&market=cm")));
    const stats = screen.getByRole("region", { name: "Sales summary" });
    expect(await within(stats).findByText("on Cardmarket")).toBeInTheDocument();
    expect(within(stats).getByText("€23")).toBeInTheDocument();
    expect(within(stats).getByText("all up to date")).toBeInTheDocument();
    const tabs = screen.getByRole("navigation", { name: "Filter by status" });
    expect(within(tabs).getByRole("link", { name: "Errors" })).toHaveAttribute("href", "/mtg/sale?status=error&market=cm");
  });

  it("market=cm,ct shows the totals, not a market's KPIs", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    renderPage("/mtg/sale?market=cm,ct");
    const stats = await screen.findByRole("region", { name: "Sales summary" });
    expect(api.getListings).toHaveBeenCalledWith("mtg", new URLSearchParams("market=cm,ct"));
    expect(within(stats).getByText("€123")).toBeInTheDocument();
    expect(within(stats).getByText("1 Cardmarket · 3 CardTrader")).toBeInTheDocument();
  });

  it("to publish tab: its own status, between Live and Paused", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    renderPage("/mtg/sale?status=to_publish");
    const tabs = await screen.findByRole("navigation", { name: "Filter by status" });
    expect(api.getListings).toHaveBeenCalledWith("mtg", new URLSearchParams("status=to_publish"));
    expect(within(tabs).getAllByRole("link").map((a) => a.textContent)).toEqual(["Live", "Underpriced", "To publish", "Paused", "Errors", "All"]);
    expect(within(tabs).getByRole("link", { name: "To publish" })).toHaveAttribute("aria-current", "true");
    expect(within(tabs).getByRole("link", { name: "All" })).not.toHaveAttribute("aria-current");
  });

  it("Underpriced tab: the active listings under their market price, whatever their status, with the gap", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings({
      below_market: true,
      stats: { active: 4, value: "123.40", sold_month: 2, to_publish: 1, paused: 0, error: 0, below_market: 3 },
      by_market: {
        cm: { active: 1, value: "23.40", sold_month: 0, to_publish: 0, paused: 0, error: 0, below_market: 1 },
        ct: { active: 3, value: "100.00", sold_month: 2, to_publish: 1, paused: 0, error: 0, below_market: 2 },
      },
      results: [sale({ price: "9.00", market_price: "10.00", market_offers: 3, vs_market: "-10.0" })],
    }));
    renderPage("/mtg/sale?status=published", <Probe />);
    const tabs = await screen.findByRole("navigation", { name: "Filter by status" });
    const underpriced = within(tabs).getByRole("link", { name: "Underpriced" });
    expect(underpriced).toHaveAttribute("href", "/mtg/sale?below_market=1");
    await userEvent.click(underpriced);
    await vi.waitFor(() => expect(api.getListings).toHaveBeenLastCalledWith("mtg", new URLSearchParams("below_market=1")));
    await waitFor(() => expect(within(tabs).getByRole("link", { name: "Underpriced" })).toHaveAttribute("aria-current", "true"));
    expect(within(tabs).getByRole("link", { name: "Live" })).toHaveAttribute("href", "/mtg/sale?status=published");
    expect(within(tabs).getByRole("link", { name: "All" })).toHaveAttribute("href", "/mtg/sale");
    const stats = screen.getByRole("region", { name: "Sales summary" });
    const kpi = within(stats).getByText("Underpriced").parentElement!;
    expect(kpi).toHaveTextContent(/^Underpriced31 Cardmarket · 2 CardTrader$/);
    expect(within(kpi).getByText("3")).toHaveAttribute("data-tone", "danger");
    expect(within(stats).queryByText("Sold this month")).toBeNull();
    const table = screen.getByRole("table");
    const names = within(table).getAllByRole("columnheader").map((h) => h.textContent);
    expect(names.indexOf("vs market")).toBe(names.indexOf("Market price") + 1);
    const cells = within(within(table).getAllByRole("row")[1]).getAllByRole("cell");
    expect(cells[names.indexOf("vs market")]).toHaveTextContent(/^−10\.0%$/);
    expect(cells[names.indexOf("vs market")].querySelector("[data-tone]")).toHaveAttribute("data-tone", "danger");
  });

  it("Underpriced with nothing under the market says so; a status tab drops the filter", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings({ below_market: true, results: [] }));
    renderPage("/mtg/sale?below_market=1");
    expect(await screen.findByText("No listing is priced under its market price.")).toBeInTheDocument();
    const tabs = screen.getByRole("navigation", { name: "Filter by status" });
    expect(within(tabs).getByRole("link", { name: "Paused" })).toHaveAttribute("href", "/mtg/sale?status=paused");
  });

  it("vs market sorts and filters from its header; a dash without a gap", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings({ results: [sale({ vs_market: "4.0" }), sale({ item_id: 8, name: "Opt" })] }));
    const user = userEvent.setup();
    renderPage("/mtg/sale");
    const table = await screen.findByRole("table");
    const names = within(table).getAllByRole("columnheader").map((h) => h.textContent);
    const gap = (name: string) => within(within(table).getByText(name).closest("tr")!).getAllByRole("cell")[names.indexOf("vs market")];
    expect(gap("Counterspell")).toHaveTextContent(/^\+4\.0%$/);
    expect(gap("Counterspell").querySelector("[data-tone]")).toHaveAttribute("data-tone", "ok");
    expect(gap("Opt")).toHaveTextContent(/^—$/);
    await user.click(screen.getByRole("button", { name: /^vs market, / }));
    await user.type(await screen.findByLabelText("Max"), "-5");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(api.getListings).toHaveBeenLastCalledWith("mtg", new URLSearchParams("vs_market_max=-5")));
  });

  it("the Status column with two values: sent as a list, no tab active", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    const user = userEvent.setup();
    renderPage("/mtg/sale", <Probe />);
    await screen.findByRole("table");
    await user.click(screen.getByRole("button", { name: /^Status, / }));
    await user.click(await screen.findByRole("checkbox", { name: "To publish" }));
    await user.click(screen.getByRole("checkbox", { name: "Error" }));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(api.getListings).toHaveBeenLastCalledWith("mtg", new URLSearchParams("status=to_publish,error")));
    const tabs = screen.getByRole("navigation", { name: "Filter by status" });
    for (const link of within(tabs).getAllByRole("link")) expect(link).not.toHaveAttribute("aria-current");
  });

  it("the search box writes q and shows its chip", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    const user = userEvent.setup();
    renderPage("/mtg/sale", <Probe />);
    await user.type(await screen.findByRole("searchbox", { name: "Search listings" }), "bolt{Enter}");
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/sale\?q=bolt$/));
    expect(api.getListings).toHaveBeenLastCalledWith("mtg", new URLSearchParams("q=bolt"));
    expect(await screen.findByText("Search: bolt")).toBeInTheDocument();
  });

  it("typing refinements replace the history entry of the first search", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    renderPage("/mtg/sale", <Probe back />);
    const box = await screen.findByRole("searchbox", { name: "Search listings" });
    await userEvent.type(box, "bol");
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("?q=bol"));
    await userEvent.type(box, "t");
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("?q=bolt"));
    fireEvent.click(screen.getByTestId("back")); // the first search was pushed, the refinement replaced it
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/sale$/));
  });

  it("the search box keeps what is typed when it is the search just run", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    const user = userEvent.setup();
    renderPage("/mtg/sale", <Probe />);
    const box = await screen.findByRole("searchbox", { name: "Search listings" });
    await user.type(box, "bolt ");
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/sale\?q=bolt$/));
    await waitFor(() => expect(api.getListings).toHaveBeenLastCalledWith("mtg", new URLSearchParams("q=bolt")));
    expect(box).toHaveValue("bolt ");
  });

  it("with filters and no listings: says nothing matches", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings({ results: [] }));
    renderPage("/mtg/sale?cond=NM");
    expect(await screen.findByText("No listings match these filters.")).toBeInTheDocument();
    expect(screen.queryByText(/No listings yet/)).not.toBeInTheDocument();
  });

  it("the Set menu offers the sets of every listing, not only of the filtered ones", async () => {
    vi.mocked(api.getListings).mockImplementation(async (_game, params) =>
      params.toString() === "" ? listings({ results: [sale(), sale({ item_id: 8, set_code: "MH2" })] }) : listings());
    const user = userEvent.setup();
    renderPage("/mtg/sale?set=DMR");
    await screen.findByRole("table");
    await waitFor(() => expect(api.getListings).toHaveBeenCalledWith("mtg", new URLSearchParams()));
    await user.click(screen.getByRole("button", { name: /^Card, / }));
    expect(await screen.findByRole("checkbox", { name: "DMR" })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: "MH2" })).not.toBeChecked();
  });

  it("a legacy lower-case ?set= shows once, as the set code, checked", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    const user = userEvent.setup();
    renderPage("/mtg/sale?set=dmr");
    await screen.findByRole("table");
    await user.click(screen.getByRole("button", { name: /^Card, / }));
    expect(await screen.findByRole("checkbox", { name: "DMR" })).toBeChecked();
    expect(screen.getAllByRole("checkbox", { name: /^dmr$/i })).toHaveLength(1);
  });

  it("keeps the table and the search box while the next listings load", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    const user = userEvent.setup();
    renderPage("/mtg/sale");
    await screen.findByRole("table");
    vi.mocked(api.getListings).mockReturnValue(new Promise(() => {}));
    await user.click(screen.getByRole("button", { name: /^Your price, / }));
    await user.click(await screen.findByRole("button", { name: "Descending" }));
    await vi.waitFor(() => expect(api.getListings).toHaveBeenLastCalledWith("mtg", new URLSearchParams("ordering=-price")));
    expect(screen.getByText("Counterspell")).toBeInTheDocument();
    expect(screen.getByRole("searchbox", { name: "Search listings" })).toBeInTheDocument();
  });

  it("sorts by Your price from its header", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    const user = userEvent.setup();
    renderPage("/mtg/sale");
    await user.click(await screen.findByRole("button", { name: /^Your price, / }));
    await user.click(await screen.findByRole("button", { name: "Descending" }));
    await vi.waitFor(() => expect(api.getListings).toHaveBeenLastCalledWith("mtg", new URLSearchParams("ordering=-price")));
  });

  it("a rejected listing shows why, and when it was listed", async () => {
    vi.useFakeTimers({ now: new Date("2026-11-23T12:00:00Z"), toFake: ["Date"] });
    vi.mocked(api.getListings).mockResolvedValue(listings({
      status: "error",
      results: [sale({
        market: "cm", status: "error", error_message: "Price below the €0.02 minimum.", listed_at: "2026-11-23T08:00:00Z",
        badge: { label: "Rejected", tone: "danger" },
      })],
    }));
    renderPage("/mtg/sale/?status=error");
    const row = within(await screen.findByRole("table")).getAllByRole("row")[1];
    expect(within(row).getByText("Price below the €0.02 minimum.")).toBeInTheDocument();
    expect(within(row).getByText("Rejected")).toHaveAttribute("data-tone", "bad");
    expect(within(row).getByText("today")).toBeInTheDocument();
    vi.useRealTimers();
  });

  it("a listing whose product was not found on its market says why under the card", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings({
      results: [sale({ price: null, market_issue: { text: "no certain CardTrader blueprint (none found)", at: "2026-12-09T10:26:26Z", candidates: [
        { name: "Kirk, Commanding Officer - Borderless", expansion: "Star Trek Collectors", number: "355", id: 419873 },
        { name: "Kirk, Commanding Officer", expansion: "Star Trek", number: "243", id: null },
      ] } })],
    }));
    renderPage("/mtg/sale/");
    const row = within(await screen.findByRole("table")).getAllByRole("row")[1];
    expect(within(row).getByText("Not found on CardTrader: no certain CardTrader blueprint (none found)")).toBeInTheDocument();
  });

  it("a create that failed for a product not found shows the issue, not the error twice", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings({
      results: [sale({ status: "error", error_message: "no certain CardTrader blueprint (none found)", badge: { label: "Rejected", tone: "danger" },
        market_issue: { text: "no certain CardTrader blueprint (none found)", at: "2026-12-09T10:26:26Z", candidates: [
        { name: "Kirk, Commanding Officer - Borderless", expansion: "Star Trek Collectors", number: "355", id: 419873 },
        { name: "Kirk, Commanding Officer", expansion: "Star Trek", number: "243", id: null },
      ] } })],
    }));
    renderPage("/mtg/sale/");
    const row = within(await screen.findByRole("table")).getAllByRole("row")[1];
    expect(within(row).getAllByText(/no certain CardTrader blueprint/)).toHaveLength(1);
  });

  it("selected listings are paused, resumed or deleted per market", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings({
      results: [sale({ market: "cm" }), sale({ market: "ct" }), sale({ item_id: 8, name: "Opt", market: "ct" })],
    }));
    vi.mocked(api.bulkListings).mockResolvedValue({ messages: [{ level: "success", text: "Paused 1 listing." }] });
    renderPage("/mtg/sale/");
    await screen.findByRole("table");
    expect(screen.queryByRole("toolbar", { name: "Bulk actions" })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Counterspell on Cardmarket" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Opt on CardTrader" }));
    const bar = screen.getByRole("toolbar", { name: "Bulk actions" });
    expect(bar).toHaveTextContent("2 selected");
    expect(screen.getByRole("checkbox", { name: "Select all listings" })).toHaveAttribute("data-state", "indeterminate");
    await userEvent.click(within(bar).getByRole("button", { name: "Pause" }));
    expect(api.bulkListings).toHaveBeenCalledWith({ ids: [7], market: "cm", action: "pause" });
    expect(api.bulkListings).toHaveBeenCalledWith({ ids: [8], market: "ct", action: "pause" });
    expect((await screen.findAllByText("Paused 1 listing.")).length).toBe(2);
    expect(screen.queryByRole("toolbar", { name: "Bulk actions" })).not.toBeInTheDocument();

    vi.mocked(api.bulkListings).mockClear();
    const confirm = vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValueOnce(true);
    await userEvent.click(screen.getByRole("checkbox", { name: "Select all listings" }));
    await userEvent.click(within(screen.getByRole("toolbar", { name: "Bulk actions" })).getByRole("button", { name: "Delete" }));
    expect(api.bulkListings).not.toHaveBeenCalled();
    await userEvent.click(within(screen.getByRole("toolbar", { name: "Bulk actions" })).getByRole("button", { name: "Delete" }));
    expect(confirm).toHaveBeenCalledWith("Delete 3 listings?");
    expect(api.bulkListings).toHaveBeenCalledWith({ ids: [7], market: "cm", action: "delete" });
    expect(api.bulkListings).toHaveBeenCalledWith({ ids: [7, 8], market: "ct", action: "delete" });
  });

  it("Reprice… reprices the selected listings' items on their markets, previewed by the server", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings({
      results: [
        sale({ market: "ct", price: "11.00", quantity: 3, status: "published" }),
        sale({ item_id: 8, name: "Opt", market: "ct", price: null, quantity: 2 }),
        sale({ item_id: 9, name: "Solitude", market: "cm" }),
      ],
    }));
    vi.mocked(repricing.adhocReprice).mockImplementation((async (data: repricing.AdhocFields) => data.dry_run
      ? { results: [{ item_id: 7, name: "Counterspell", now: { cm: null, ct: "11.00" }, new: { cm: null, ct: "11.75" }, note: "" }] }
      : { messages: [{ level: "success", text: "Repriced 1 listing." }] }) as typeof repricing.adhocReprice);
    renderPage("/mtg/sale");
    await screen.findByRole("table");
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Counterspell on CardTrader" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Select Opt on CardTrader" }));
    const bar = screen.getByRole("toolbar", { name: "Bulk actions" });
    expect(within(bar).getAllByRole("button").map((b) => b.textContent)).toEqual(["Reprice…", "Pause", "Resume", "Delete"]);
    await userEvent.click(within(bar).getByRole("button", { name: "Reprice…" }));
    const dialog = await screen.findByRole("dialog", { name: "Reprice 2 listings" });
    expect(dialog).toHaveTextContent("2 selected · 5 copies · €33.00 at your price");
    // Apply to: CardTrader, the only market of the selection.
    expect(within(dialog).getByLabelText("Apply to")).toHaveTextContent("CardTrader");
    const prices = within(dialog).getByRole("table", { name: "New prices" });
    expect(await within(prices).findByText("Counterspell")).toBeInTheDocument();
    const apply = within(dialog).getByRole("button", { name: "Apply new prices" });
    await waitFor(() => expect(apply).toBeEnabled());
    await userEvent.click(apply);
    expect(repricing.adhocReprice).toHaveBeenCalledWith({
      ids: [7, 8], mode: "market_pct", value: "-2", basis: "market", markets: ["ct"], dry_run: false,
    });
    expect(await screen.findByText("Repriced 1 listing.")).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.queryByRole("toolbar", { name: "Bulk actions" })).not.toBeInTheDocument();
  });

  it("no listings: an empty state", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings({ stats: ZERO, by_market: { cm: ZERO, ct: ZERO }, results: [] }));
    renderPage("/mtg/sale/");
    const empty = await screen.findByText(/Press “Sell” on a card of your/);
    expect(within(empty).getByRole("link", { name: "inventory" })).toHaveAttribute("href", "/mtg/inventory");
    expect(screen.queryByRole("button", { name: "List cards" })).not.toBeInTheDocument();
  });

  it("a sold listing is a grey pill", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings({ results: [sale({ status: "sold", badge: { label: "Sold", tone: "neutral" } })] }));
    renderPage("/mtg/sale/");
    const row = within(await screen.findByRole("table")).getAllByRole("row")[1];
    expect(within(row).getByText("Sold")).toHaveAttribute("data-tone", "off");
  });

  it("CardTrader not connected: a banner links to the account", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings());
    renderPage("/mtg/sale/");
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveAttribute("data-variant", "warning");
    expect(alert).toHaveTextContent("CardTrader is not connected.");
    expect(alert).toHaveTextContent("sync it with the CardLedger extension in a logged-in CardTrader tab");
    expect(within(alert).getByRole("link", { name: "Connect CardTrader" })).toHaveAttribute("href", "/mtg/account#markets");
  });

  it("CardTrader sync failed: a red banner to reconnect", async () => {
    vi.useFakeTimers({ now: new Date("2026-11-23T12:00:00Z"), toFake: ["Date"] });
    mockMe({ ...me(), markets: [{ code: "ct", name: "CardTrader", connected: true, status: "error", last_sync: "2026-11-23T10:00:00Z" }] });
    vi.mocked(api.getListings).mockResolvedValue(listings());
    renderPage("/mtg/sale/");
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveAttribute("data-variant", "error");
    expect(alert).toHaveTextContent("CardTrader stopped syncing.");
    expect(alert).toHaveTextContent("Last sync 2 hours ago.");
    expect(within(alert).getByRole("link", { name: "Reconnect CardTrader" })).toHaveAttribute("href", "/mtg/account#markets");
    expect(within(alert).queryByRole("button")).not.toBeInTheDocument();
    expect(screen.getByText("Last CardTrader sync 2 hours ago")).toBeInTheDocument();
    vi.useRealTimers();
  });

  it("CardTrader in sync: no banner", async () => {
    mockMe({ ...me(), markets: [{ code: "ct", name: "CardTrader", connected: true, status: "ok", last_sync: null }] });
    vi.mocked(api.getListings).mockResolvedValue(listings());
    renderPage("/mtg/sale/");
    await screen.findByRole("table");
    await screen.findByText("Counterspell");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("the Market price column shows the listing's reading; never read is a dash", async () => {
    const at = new Date(Date.now() - 3600 * 1000).toISOString();
    vi.mocked(api.getListings).mockResolvedValue(listings({
      results: [
        sale({ market_price: "0.75", market_offers: 6, market_price_at: at }),
        sale({ item_id: 8, name: "Brainstorm", market: "cm" }),
      ],
    }));
    renderPage("/mtg/sale/");
    const table = await screen.findByRole("table");
    const names = within(table).getAllByRole("columnheader").map((h) => h.textContent);
    const col = names.indexOf("Market price");
    const [, read, never] = within(table).getAllByRole("row");
    const readCell = within(read).getAllByRole("cell")[col];
    expect(within(readCell).getByText("€0.75")).toBeInTheDocument();
    expect(within(readCell).queryByText(/offers/)).not.toBeInTheDocument(); // compact
    expect(within(never).getAllByRole("cell")[col]).toHaveTextContent(/^—$/);
  });

  it("a listing without a price waits for the next sync", async () => {
    vi.mocked(api.getListings).mockResolvedValue(listings({ results: [sale({ price: null })] }));
    renderPage("/mtg/sale/");
    const table = await screen.findByRole("table");
    const names = within(table).getAllByRole("columnheader").map((h) => h.textContent);
    const [, row] = within(table).getAllByRole("row");
    const cell = within(row).getAllByRole("cell")[names.indexOf("Your price")];
    expect(within(cell).getByText("—")).toBeInTheDocument();
    expect(within(cell).getByText("priced at the next sync")).toBeInTheDocument();
    expect(cell).not.toHaveTextContent(/€|NaN/);
  });
});
