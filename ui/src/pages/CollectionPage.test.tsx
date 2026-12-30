import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useRouter } from "@tanstack/react-router";
import { useShownUrl } from "@/test/location";
import { chooseOption } from "@/test/select";
import { ApiError } from "../api/client";
import * as api from "../api/collection";
import * as locations from "../api/locations";
import type { Collection } from "../api/collection";
import { collectionItem, collectionRow } from "../test/fixtures";
import { mockMe, renderPage } from "../test/renderPage";

vi.mock("../api/account");
vi.mock("../api/collection");
vi.mock("../api/sale");
vi.mock("../api/locations");

/** An ISO moment `days` days (and a bit) before now. */
const daysAgo = (days: number) => new Date(Date.now() - days * 86_400_000 - 60_000).toISOString();

const row = collectionRow;

function collection(over: Partial<Collection> = {}): Collection {
  return {
    results: [row()], count: 1, page: 1, num_pages: 1,
    stats: { total: 1234, unique: 12, for_sale: 3, cost_value: null, below_market: 4, not_listed: 9, stale: 2, value_on_sale: "1234.50" },
    views: { all: 1, below_market: 0, not_listed: 1, stale: 0, bulk: 0 }, view: "all",
    sets: ["2XM", "LTR"], filtered: false,
    categories: ["booster_box", "Booster Box"],
    ...over,
  };
}

/** The URL on screen; with `back`, a button that goes Back in the router's history. */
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

const lastParams = () => vi.mocked(api.getCollection).mock.lastCall![1].toString();

beforeEach(() => {
  mockMe();
  vi.mocked(api.getViews).mockResolvedValue({ results: [] });
  vi.mocked(locations.getLocations).mockResolvedValue({ results: [] });
  vi.mocked(api.exportUrl).mockImplementation((game) => `/api/collection/export/?game=${game}`);
  vi.mocked(api.getChoices).mockResolvedValue({
    conditions: [["NM", "Near Mint"], ["EX", "Excellent"]],
    languages: [["EN", "English"], ["IT", "Italian"]],
    listing_statuses: [["published", "Published"], ["to_publish", "To publish"], ["sold", "Sold"]],
  });
});

describe("CollectionPage", () => {
  it("shows the stats and the cards", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [row({ cost: "12.00" })] }));
    renderPage("/mtg/inventory");
    expect(await screen.findByRole("heading", { name: "Inventory" })).toBeInTheDocument();
    expect(screen.getByText("Every copy you hold: what it cost, where it is, whether it is on sale.")).toBeInTheDocument();
    const stats = screen.getByRole("region", { name: "Summary" });
    expect(within(stats).getByText("Stock at cost").nextElementSibling).toHaveTextContent(/^—$/);
    expect(within(stats).getByText("1,234")).toBeInTheDocument();
    expect(within(stats).getByText("12 unique")).toBeInTheDocument();
    expect(within(stats).getByText("On sale").nextElementSibling).toHaveTextContent("0.2%");
    expect(within(stats).queryByText("Value on sale")).toBeNull();
    const table = screen.getByRole("table");
    expect(within(table).getByRole("link", { name: "Thoughtseize" })).toHaveAttribute("href", "/mtg/inventory?edit=7");
    expect(within(table).getByRole("link", { name: /Not listed/ })).toHaveAttribute("href", "/mtg/inventory?sell=7");
    expect(within(table).getByTitle("Near Mint")).toHaveTextContent("NM");
    expect(screen.getAllByRole("columnheader").map((h) => h.textContent)).toEqual(["", "Card", "Cond.", "Lang", "Location", "Lot", "Qty", "Cost", "Margin", "Listing", "Age"]);
    expect(within(table).getByText("2XM")).toBeInTheDocument();
    expect(within(table).getByText("€12.00")).toBeInTheDocument();
    expect(screen.getByText("Showing 1–1 of 1 SKUs")).toBeInTheDocument();
    expect(screen.getByRole("combobox", { name: "Game" })).toHaveTextContent("Magic: The Gathering");
    expect(screen.getByRole("link", { name: "Export" })).toHaveAttribute("href", "/api/collection/export/?game=mtg");
    expect(screen.getByRole("link", { name: "Import CSV" })).toHaveAttribute("href", "/mtg/inventory?import=1");
    expect(screen.getByRole("link", { name: "Scan batch" })).toHaveAttribute("href", "/mtg/scan");
    expect(screen.getByRole("link", { name: "Add stock" })).toHaveAttribute("href", "/mtg/catalog");
    expect(document.title).toBe("Inventory · MTG Ledger");
  });

  it("the views tabs show their counts and keep the filters, dropping the page", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({
      filtered: true, view: "not_listed", views: { all: 1240, below_market: 31, not_listed: 117, stale: 203, bulk: 690 },
    }));
    renderPage("/mtg/inventory?set=2XM&view=not_listed&page=2");
    const views = await screen.findByRole("navigation", { name: "Show" });
    // Below market is the Listings' Underpriced tab, not a view of the stock.
    expect(within(views).getAllByRole("link").map((l) => [l.textContent, l.getAttribute("href")])).toEqual([
      ["All stock1,240", "/mtg/inventory?set=2XM"],
      ["Not listed117", "/mtg/inventory?view=not_listed&set=2XM"],
      ["Stale > 90 days203", "/mtg/inventory?view=stale&set=2XM"],
      ["Bulk (< €0.50)690", "/mtg/inventory?view=bulk&set=2XM"],
    ]);
    expect(within(views).getByRole("link", { name: /Not listed/ })).toHaveAttribute("aria-current", "page");
    expect(within(views).getByRole("link", { name: /All stock/ })).not.toHaveAttribute("aria-current");
    expect(within(views).queryByRole("link", { name: "Sold" })).toBeNull();
    expect(lastParams()).toBe("view=not_listed&set=2XM&page=2");
    await userEvent.click(within(views).getByRole("link", { name: /Stale/ }));
    await vi.waitFor(() => expect(lastParams()).toBe("view=stale&set=2XM"));
  });

  it("an invalid view or page and an unknown param are ignored: All, and the server isn't asked for them", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    vi.mocked(api.getItem).mockResolvedValue(collectionItem({ cost: "" }));
    renderPage("/mtg/inventory?view=boh&page=abc&zzz=1", <Probe />);
    const views = await screen.findByRole("navigation", { name: "Show" });
    expect(within(views).getByRole("link", { name: /All stock/ })).toHaveAttribute("aria-current", "page");
    expect(lastParams()).toBe("");
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/inventory$/));
    const name = screen.getByRole("link", { name: "Thoughtseize" });
    expect(name).toHaveAttribute("href", "/mtg/inventory?edit=7");
    await userEvent.click(name);
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/inventory\?edit=7$/));
    // The row's link is to the URL on screen now, but it is no tab: it isn't current.
    expect(await screen.findByRole("dialog", { name: "Thoughtseize" })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Thoughtseize", hidden: true })).not.toHaveAttribute("aria-current");
  });

  it("a filter changed from a paginated view keeps the view and drops the page", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ view: "stale", page: 3, num_pages: 4 }));
    renderPage("/mtg/inventory?view=stale&page=3", <Probe />);
    await chooseOption(await screen.findByLabelText("Type"), "Sealed");
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/inventory\?view=stale&kind=sealed$/));
  });

  it("a search with special characters reaches the server as typed", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ filtered: true }));
    renderPage("/mtg/inventory?q=a%26b+c");
    await screen.findByRole("table");
    expect(vi.mocked(api.getCollection).mock.lastCall![1].get("q")).toBe("a&b c");
    expect(screen.getByLabelText("Search inventory")).toHaveValue("a&b c");
  });

  it("Back closes a dialog opened from a filtered page, keeping filters, page and scroll", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ view: "stale", page: 2, num_pages: 3 }));
    vi.mocked(api.getItem).mockResolvedValue(collectionItem({ cost: "" }));
    renderPage("/mtg/inventory?view=stale&page=2", <Probe back />);
    const scrollTo = vi.spyOn(window, "scrollTo").mockImplementation(() => {});
    await userEvent.click(await screen.findByRole("link", { name: "Thoughtseize" }));
    expect(await screen.findByRole("dialog", { name: "Thoughtseize" })).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("back")); // the modal makes the page inert to pointers
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/inventory\?view=stale&page=2$/);
    expect(scrollTo).not.toHaveBeenCalled();
    expect(api.getCollection).toHaveBeenCalledTimes(1);
  });

  it("an empty view says so", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [], count: 0, view: "stale" }));
    renderPage("/mtg/inventory?view=stale");
    expect(await screen.findByText("No cards in this view.")).toBeInTheDocument();
  });

  it("the KPIs: the stock at cost, copies, share on sale, stale; no prices of the markets", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({
      stats: { total: 1234, unique: 12, for_sale: 617, cost_value: "800.00", below_market: 4, not_listed: 9, stale: 2, value_on_sale: "1234.50" },
    }));
    renderPage("/mtg/inventory");
    const stats = await screen.findByRole("region", { name: "Summary" });
    const kpi = (label: string) => within(stats).getByText(label).parentElement!;
    expect(kpi("Stock at cost")).toHaveTextContent(/^Stock at cost€800what you paid for it$/);
    expect(kpi("Copies")).toHaveTextContent("1,23412 unique");
    expect(kpi("On sale")).toHaveTextContent("50.0%9 not listed");
    expect(kpi("On sale")).not.toHaveAttribute("data-tone");
    expect(kpi("Stale > 90 days")).toHaveTextContent(/^Stale > 90 days2in stock for over 90 days$/);
    expect(kpi("Stale > 90 days")).toHaveAttribute("data-tone", "warn");
    expect(within(stats).queryByText("Value on sale")).toBeNull();
    expect(within(stats).queryByText("Below market")).toBeNull();
  });

  it("the columns: location, lot, cost, margin and age; the prices against the market are the Listings'", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({
      results: [
        row({ id: 1, name: "Under", location: "A3·12", cost: "8.00", market_price: "10.00", listing_price: "9.00", margin: "13", added_at: daysAgo(12) }),
        row({ id: 2, name: "Over", cost: "12.00", listing_price: "10.50", margin: "-13", added_at: daysAgo(0) }),
        row({ id: 3, name: "Close", cost: null, listing_price: "9.80", added_at: daysAgo(133) }),
      ],
    }));
    renderPage("/mtg/inventory");
    const table = await screen.findByRole("table");
    const header = screen.getAllByRole("columnheader").map((h) => h.textContent);
    for (const col of ["Market", "Your price", "vs market"]) expect(header).not.toContain(col);
    const cellsOf = (name: string) => within(within(table).getByText(name).closest("tr")!).getAllByRole("cell");
    const cell = (name: string, col: string) => cellsOf(name)[header.indexOf(col)];
    expect(cell("Under", "Location")).toHaveTextContent("A3·12");
    expect(cell("Under", "Cost")).toHaveTextContent("€8.00");
    expect(cell("Under", "Margin")).toHaveTextContent("+13%");
    expect(cell("Under", "Age")).toHaveTextContent("12d");
    expect(cell("Over", "Margin")).toHaveTextContent("−13%");
    expect(cell("Over", "Age")).toHaveTextContent("0d");
    expect(cell("Over", "Location")).toHaveTextContent("—");
    expect(cell("Close", "Margin")).toHaveTextContent(/^—$/);
    expect(cell("Close", "Cost")).toHaveTextContent(/^—$/);
    expect(cell("Close", "Age")).toHaveTextContent("133d");
  });

  it("the listing column: a market tag and a state per listing (Live, Underpriced, To publish, Paused, Error), else Not listed", async () => {
    const reading = (market: "cm" | "ct", price: string) => ({ market, price, offers: 3, at: null });
    vi.mocked(api.getCollection).mockResolvedValue(collection({
      results: [
        row({ id: 1, name: "Live one", badge: { label: "For sale", tone: "gold" }, market_price: "10.00", listing_price: "10.00",
          listings: [{ market: "cm", status: "published", price: "10.00" }, { market: "ct", status: "sold", price: "11.00" }],
          market: [reading("cm", "10.00")] }),
        row({ id: 2, name: "Cheap one", badge: { label: "For sale", tone: "gold" }, market_price: "10.00", listing_price: "9.00",
          listings: [{ market: "cm", status: "published", price: "9.00" }], market: [reading("cm", "10.00")] }),
        // Under CardTrader's price, though not under the lowest market price (Cardmarket's): each listing against its own market.
        row({ id: 6, name: "Under on one", badge: { label: "For sale", tone: "gold" }, market_price: "1.00", listing_price: "1.00",
          listings: [{ market: "cm", status: "published", price: "1.00" }, { market: "ct", status: "published", price: "2.00" }],
          market: [reading("cm", "1.00"), reading("ct", "2.55")] }),
        row({ id: 3, name: "Queued one", badge: { label: "Sync pending", tone: "pending" }, listing_price: "12.00",
          listings: [{ market: "ct", status: "to_publish", price: "12.00" }] }),
        row({ id: 7, name: "Odd one", badge: { label: "For sale", tone: "gold" },
          listings: [{ market: "cm", status: "paused", price: "5.00" }, { market: "ct", status: "error", price: "5.00" }] }),
        row({ id: 4, name: "Kept one" }),
      ],
    }));
    renderPage("/mtg/inventory");
    const table = await screen.findByRole("table");
    const listing = (name: string) => within(within(table).getByText(name).closest("tr")!).getByTitle(`Listing of ${name}`);
    const states = (name: string) =>
      [...listing(name).querySelectorAll("[data-tone]")].map((pill) => [pill.closest("[data-market]")?.getAttribute("data-market") ?? "", pill.textContent, pill.getAttribute("data-tone")]);
    expect(states("Live one")).toEqual([["cm", "Cardmarket: Live", "ok"]]); // a sold listing is not on sale
    expect(states("Cheap one")).toEqual([["cm", "Cardmarket: Underpriced", "warn"]]);
    expect(states("Under on one")).toEqual([["cm", "Cardmarket: Live", "ok"], ["ct", "CardTrader: Underpriced", "warn"]]);
    expect(states("Queued one")).toEqual([["ct", "CardTrader: To publish", "warn"]]);
    expect(states("Odd one")).toEqual([["cm", "Cardmarket: Paused", "off"], ["ct", "CardTrader: Error", "bad"]]);
    expect(states("Kept one")).toEqual([["", "Not listed", "off"]]);
    expect(within(listing("Live one")).getByLabelText("Cardmarket")).toHaveTextContent("CM");
    expect(listing("Kept one")).toHaveAttribute("href", "/mtg/inventory?sell=4");
  });

  it("the footer counts the rows shown on the page", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [row({ id: 1 }), row({ id: 2 })], count: 5, page: 2, num_pages: 3 }));
    renderPage("/mtg/inventory?page=2");
    expect(await screen.findByText("Showing 3–4 of 5 SKUs")).toBeInTheDocument();
  });

  it("the last page ends at the count", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [row({ id: 1 })], count: 1251, page: 26, num_pages: 26 }));
    renderPage("/mtg/inventory?page=26");
    expect(await screen.findByText("Showing 1,251–1,251 of 1,251 SKUs")).toBeInTheDocument();
  });

  it("Import CSV opens the import dialog over the list, without reloading it", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    vi.mocked(api.getImportColumns).mockResolvedValue({ columns: ["name", "set"] });
    renderPage("/mtg/inventory?set=2XM");
    await userEvent.click(await screen.findByRole("link", { name: "Import CSV" }));
    expect(await screen.findByRole("dialog", { name: "Import stock from CSV" })).toBeInTheDocument();
    expect(api.getCollection).toHaveBeenCalledTimes(1);
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(lastParams()).toBe("set=2XM");
  });

  it("Scan batch opens the scan start over the page", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    renderPage("/mtg/inventory");
    await userEvent.click(await screen.findByRole("link", { name: "Scan batch" }));
    expect(await screen.findByRole("dialog", { name: "Scan cards" })).toBeInTheDocument();
  });

  it("the column filters show as chips with their name and value", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ filtered: true }));
    renderPage("/mtg/inventory?set=LTR&foil=1");
    const chips = await screen.findByRole("list", { name: "Active filters" });
    expect(within(chips).getAllByRole("listitem").map((c) => c.textContent)).toEqual(["Set: LTR", "Foil: Foil"]);
    expect(screen.getByRole("button", { name: /^Card, / })).toHaveAttribute("data-filtered", "true");
    expect(screen.getByRole("button", { name: /^Cond\., / })).not.toHaveAttribute("data-filtered");
  });

  it("shows a thumbnail that opens the card enlarged", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [row(), row({ id: 8, name: "Loose Card", image_url: "" })] }));
    renderPage("/mtg/inventory");
    const [, card, loose] = within(await screen.findByRole("table")).getAllByRole("row");
    expect(card.querySelector("img")).toHaveAttribute("src", "https://img/preview_thoughtseize.jpg");
    expect(loose.querySelector("img")).toBeNull();
    expect(within(loose).queryByRole("button", { name: "Show Loose Card" })).not.toBeInTheDocument();
    await userEvent.click(within(card).getByRole("button", { name: "Show Thoughtseize" }));
    const dialog = await screen.findByRole("dialog", { name: "Thoughtseize" });
    expect(within(dialog).getByRole("img", { name: "Thoughtseize" })).toHaveAttribute("src", "https://img/show_thoughtseize.jpg");
    await userEvent.click(within(dialog).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });

  it("the enlarged card falls back to the thumbnail when the large image is missing", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [row()] }));
    renderPage("/mtg/inventory");
    await userEvent.click(await screen.findByRole("button", { name: "Show Thoughtseize" }));
    const large = within(await screen.findByRole("dialog", { name: "Thoughtseize" })).getByRole("img", { name: "Thoughtseize" });
    fireEvent.error(large);
    expect(large).toHaveAttribute("src", "https://img/preview_thoughtseize.jpg");
  });

  it("a cold link with filters asks the server for them", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ filtered: true, page: 2, num_pages: 3 }));
    renderPage("/mtg/inventory?category=booster_box&q=seize&page=2");
    await screen.findByRole("table");
    expect(lastParams()).toBe("q=seize&category=booster_box&page=2");
    expect(screen.getByLabelText("Search inventory")).toHaveValue("seize");
    expect(screen.getByLabelText("Category")).toHaveTextContent("Booster box");
    const pager = screen.getByRole("navigation", { name: "Pagination" });
    expect(within(pager).getByRole("link", { name: "Next" })).toHaveAttribute("href", "/mtg/inventory?q=seize&category=booster_box&page=3");
    const chips = screen.getByRole("list", { name: "Active filters" });
    expect(within(chips).getAllByRole("listitem").map((c) => c.textContent)).toEqual(["Category: Booster box", "Search: seize"]);
    expect(screen.queryByRole("link", { name: "Clear filters" })).toBeNull();
  });

  it("Clear all clears the column filters, the type, the category and the search, keeping the view", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ filtered: true, view: "stale" }));
    renderPage("/mtg/inventory?view=stale&q=bolt&kind=card&cond=NM&ordering=name");
    const chips = await screen.findByRole("list", { name: "Active filters" });
    expect(within(chips).getAllByRole("listitem").map((c) => c.textContent)).toEqual(["Condition: NM", "Type: Cards", "Search: bolt"]);
    await userEvent.click(screen.getByRole("button", { name: "Clear all" }));
    await vi.waitFor(() => expect(lastParams()).toBe("view=stale&ordering=name"));
  });

  it("a listing under its market price is Underpriced even when the server's gap rounds to 0.0", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({
      results: [row({ name: "Penny under", badge: { label: "For sale", tone: "gold" }, listing_price: "99.99", vs_market: "0.0",
        listings: [{ market: "cm", status: "published", price: "99.99" }], market: [{ market: "cm", price: "100.00", offers: 3, at: null }] })],
    }));
    renderPage("/mtg/inventory");
    const table = await screen.findByRole("table");
    expect(within(table).getByTitle("Listing of Penny under")).toHaveTextContent("Underpriced");
  });

  it("the Card column filters foils, keeping the other filters and dropping the page", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ filtered: true }));
    const user = userEvent.setup();
    renderPage("/mtg/inventory?category=booster_box&page=2");
    await user.click(await screen.findByRole("button", { name: /^Card, / }));
    await user.click(await screen.findByRole("checkbox", { name: "Foil" }));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(lastParams()).toBe("category=booster_box&foil=1"));
    await user.click(await screen.findByRole("button", { name: "Remove Foil: Foil" }));
    await vi.waitFor(() => expect(lastParams()).toBe("category=booster_box"));
  });

  it("has no color filters, pips or type line", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    renderPage("/mtg/inventory");
    await screen.findByRole("table");
    expect(screen.queryByRole("link", { name: "All" })).toBeNull();
    expect(screen.queryByRole("link", { name: "Black" })).toBeNull();
    expect(screen.queryByText("Sorcery")).toBeNull();
    expect(screen.getByPlaceholderText("Search name or set code")).toBeInTheDocument();
  });

  it("filters by category", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    renderPage("/mtg/inventory?q=bolt");
    await chooseOption(await screen.findByLabelText("Category"), "Booster box");
    await vi.waitFor(() => expect(lastParams()).toBe("q=bolt&category=booster_box"));
    await chooseOption(screen.getByLabelText("Category"), "All categories");
    await vi.waitFor(() => expect(lastParams()).toBe("q=bolt"));
  });

  it("filters by type", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    renderPage("/mtg/inventory");
    await screen.findByRole("table");
    await chooseOption(screen.getByLabelText("Type"), "Sealed");
    await vi.waitFor(() => expect(lastParams()).toBe("kind=sealed"));
  });

  it("filters by a category with a space", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    renderPage("/mtg/inventory?q=box");
    await screen.findByRole("table");
    await chooseOption(screen.getByLabelText("Category"), "Booster Box");
    await vi.waitFor(() => expect(lastParams()).toBe("q=box&category=Booster+Box"));
    expect(screen.getByLabelText("Category")).toHaveTextContent("Booster Box");
  });

  it("a sealed item shows its category, no number nor condition", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [
      row({ id: 9, name: "Play Booster", set_code: "BLB", kind: "sealed", number: "", category: "booster_box" })] }));
    renderPage("/mtg/inventory");
    const tr = within(await screen.findByRole("table")).getByText("Play Booster").closest("tr")!;
    const header = screen.getAllByRole("columnheader").map((h) => h.textContent);
    expect(tr).toHaveTextContent("BLB · Booster box");
    expect(within(tr).getAllByRole("cell")[header.indexOf("Cond.")]).toHaveTextContent(/^—$/);
  });

  it("shows the variant", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [row({ variant: "borderless" })] }));
    renderPage("/mtg/inventory");
    const tr = within(await screen.findByRole("table")).getByText("2XM").closest("tr")!;
    expect(tr).toHaveTextContent("2XM · borderless");
  });

  it("marks a retired printing", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [row({ in_catalog: false }), row({ id: 8, name: "Opt" })] }));
    renderPage("/mtg/inventory");
    const table = await screen.findByRole("table");
    expect(within(within(table).getByText("Thoughtseize").closest("tr")!).getByText("Out of catalog")).toBeInTheDocument();
    expect(within(within(table).getByText("Opt").closest("tr")!).queryByText("Out of catalog")).toBeNull();
  });

  it("shows products without condition or foil", async () => {
    const booster = row({ id: 9, name: "Play Booster", set_code: "BLB", kind: "sealed", number: "", category: "booster_box", quantity: 1 });
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [booster] }));
    renderPage("/mtg/inventory");
    const table = await screen.findByRole("table");
    const [, product] = within(table).getAllByRole("row");
    expect(within(product).queryByText("NM")).toBeNull();
    const header = screen.getAllByRole("columnheader").map((h) => h.textContent);
    expect(within(product).getAllByRole("cell")[header.indexOf("Cond.")]).toHaveTextContent(/^—$/);
  });

  it("search and column filters reload with the filters", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    const user = userEvent.setup();
    renderPage("/mtg/inventory?foil=1");
    await user.type(await screen.findByLabelText("Search inventory"), "bolt{Enter}");
    await vi.waitFor(() => expect(lastParams()).toBe("q=bolt&foil=1"));
    expect(await screen.findByText("Search: bolt")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /^Card, / }));
    await user.click(await screen.findByRole("checkbox", { name: "LTR" }));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(lastParams()).toBe("q=bolt&set=LTR&foil=1"));
  });

  it("searches as you type from the third character, and again when cleared", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    renderPage("/mtg/inventory?foil=1");
    const box = await screen.findByLabelText("Search inventory");
    await userEvent.type(box, "bo");
    await new Promise((r) => setTimeout(r, 400));
    expect(lastParams()).toBe("foil=1");
    await userEvent.type(box, "lt");
    await vi.waitFor(() => expect(lastParams()).toBe("q=bolt&foil=1"));
    expect(vi.mocked(api.getCollection).mock.calls.filter(([, p]) => p.toString().includes("q="))).toHaveLength(1); // debounced
    expect(box).toHaveFocus();
    await userEvent.clear(box);
    await vi.waitFor(() => expect(lastParams()).toBe("foil=1"));
  });

  it("the search box has no browser autocomplete and clears with its button or Escape", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    renderPage("/mtg/inventory?q=bolt");
    const box = await screen.findByLabelText("Search inventory");
    expect(box).toHaveAttribute("autocomplete", "off");
    await userEvent.click(screen.getByRole("button", { name: "Clear search" }));
    expect(box).toHaveValue("");
    expect(box).toHaveFocus();
    await vi.waitFor(() => expect(lastParams()).toBe(""));
    expect(screen.queryByRole("button", { name: "Clear search" })).not.toBeInTheDocument();
    await userEvent.type(box, "bolt{Enter}");
    await vi.waitFor(() => expect(lastParams()).toBe("q=bolt"));
    await userEvent.keyboard("{Escape}");
    await vi.waitFor(() => expect(lastParams()).toBe(""));
  });

  it("a chip's button clears its filter", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    renderPage("/mtg/inventory?set=LTR&cond=NM");
    await userEvent.click(await screen.findByRole("button", { name: "Remove Set: LTR" }));
    await vi.waitFor(() => expect(lastParams()).toBe("cond=NM"));
    await userEvent.click(await screen.findByRole("button", { name: "Remove Condition: NM" }));
    await vi.waitFor(() => expect(lastParams()).toBe(""));
  });

  it("with no stock at all it shows the ways to bring it in, not the table", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [], count: 0 }));
    renderPage("/mtg/inventory");
    const empty = await screen.findByRole("region", { name: "No stock yet" });
    expect(within(empty).getByRole("link", { name: /Upload a CSV/ })).toHaveAttribute("href", "/mtg/inventory?import=1");
    expect(within(empty).getByRole("link", { name: /Scan with your webcam/ })).toHaveAttribute("href", "/mtg/scan");
    expect(within(empty).getByRole("link", { name: /Add from the catalog/ })).toHaveAttribute("href", "/mtg/catalog");
    expect(screen.getByRole("link", { name: "Import CSV" })).toHaveAttribute("href", "/mtg/inventory?import=1");
    expect(screen.getByRole("link", { name: "Add stock" })).toHaveAttribute("href", "/mtg/catalog");
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Summary" })).not.toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Clear filters" })).not.toBeInTheDocument();
  });

  it("the empty state's scanner card opens the scan start over the page", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [], count: 0 }));
    renderPage("/mtg/inventory");
    await userEvent.click(await screen.findByRole("link", { name: /Scan with your webcam/ }));
    expect(await screen.findByRole("dialog", { name: "Scan cards" })).toBeInTheDocument();
  });

  it("empty filtered result", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [], count: 0, filtered: true }));
    renderPage("/mtg/inventory?q=zzz");
    expect(await screen.findByText("No cards match these filters.")).toBeInTheDocument();
  });

  it("the row buttons keep the search, filters and page", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ page: 2, num_pages: 3 }));
    renderPage("/mtg/inventory?q=thought&set=2XM&page=2");
    expect(await screen.findByRole("link", { name: "Thoughtseize" })).toHaveAttribute("href", "/mtg/inventory?q=thought&set=2XM&page=2&edit=7");
    expect(within(screen.getByRole("table")).getByRole("link", { name: /Not listed/ })).toHaveAttribute("href", "/mtg/inventory?q=thought&set=2XM&page=2&sell=7");
  });

  it("opening a dialog doesn't reload the list, and Back closes it", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    vi.mocked(api.getItem).mockResolvedValue(collectionItem({ cost: "" }));
    renderPage("/mtg/inventory?q=thought");
    await userEvent.click(await screen.findByRole("link", { name: "Thoughtseize" }));
    expect(await screen.findByRole("dialog", { name: "Thoughtseize" })).toBeInTheDocument();
    expect(api.getCollection).toHaveBeenCalledTimes(1);
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByRole("searchbox", { name: "Search inventory" })).toHaveValue("thought");
    expect(screen.getByRole("link", { name: "Thoughtseize" })).toHaveAttribute("href", "/mtg/inventory?q=thought&edit=7");
    expect(api.getCollection).toHaveBeenCalledTimes(1);
  });

  it("the Location column filters by the known locations, keeping the filters", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    vi.mocked(locations.getLocations).mockResolvedValue({
      results: [{ id: 1, code: "A2·19", capacity: 100, used: 88, free: 12, note: "" }, { id: 2, code: "B2·03", capacity: 10, used: 0, free: 10, note: "" }],
    });
    const user = userEvent.setup();
    renderPage("/mtg/inventory?set=2XM&page=2");
    await user.click(await screen.findByRole("button", { name: /^Location, / }));
    await user.click(await screen.findByRole("checkbox", { name: "B2·03" }));
    expect(screen.getByRole("checkbox", { name: "A2·19" })).not.toBeChecked();
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(vi.mocked(api.getCollection).mock.lastCall![1].get("location")).toBe("B2·03"));
    expect(lastParams()).toBe(`location=${encodeURIComponent("B2·03")}&set=2XM`);
    expect(await screen.findByText("Location: B2·03")).toBeInTheDocument();
  });

  it("the Lot column links to the lot filter, whose chip clears it", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [row({ lot: "PL-0412" })] }));
    renderPage("/mtg/inventory?set=2XM");
    const link = await within(await screen.findByRole("table")).findByRole("link", { name: "PL-0412" });
    expect(link).toHaveAttribute("href", "/mtg/inventory?set=2XM&lot=PL-0412");
    await userEvent.click(link);
    await vi.waitFor(() => expect(lastParams()).toBe("set=2XM&lot=PL-0412"));
    await userEvent.click(await screen.findByRole("button", { name: "Remove Lot: PL-0412" }));
    await vi.waitFor(() => expect(lastParams()).toBe("set=2XM"));
  });

  it("the Lot column filters by a lot code typed in its menu", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ results: [row({ lot: "PL-0412" }), row({ id: 8, name: "Opt", lot: null })] }));
    const user = userEvent.setup();
    renderPage("/mtg/inventory?lot=PL-0001");
    await user.click(await screen.findByRole("button", { name: /^Lot, / }));
    const menu = await screen.findByRole("dialog", { name: "Lot" });
    expect(within(menu).queryByRole("checkbox")).not.toBeInTheDocument();
    const box = within(menu).getByRole("textbox", { name: "Lot" });
    expect(box).toHaveValue("PL-0001");
    await user.clear(box);
    await user.type(box, "PL-0412{Enter}");
    await vi.waitFor(() => expect(vi.mocked(api.getCollection).mock.lastCall![1].get("lot")).toBe("PL-0412"));
  });

  it("a legacy lower-case ?set= shows once in the Set menu, as the set code, checked", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ sets: ["M21", "2XM"] }));
    const user = userEvent.setup();
    renderPage("/mtg/inventory?set=m21");
    await user.click(await screen.findByRole("button", { name: /^Card, / }));
    const menu = await screen.findByRole("dialog", { name: "Card" });
    expect(within(menu).getByRole("checkbox", { name: "M21" })).toBeChecked();
    expect(within(menu).getAllByRole("checkbox", { name: /^m21$/i })).toHaveLength(1);
    expect(within(menu).getByRole("checkbox", { name: "2XM" })).not.toBeChecked();
  });

  it("cond in header: the Cond. column filters several conditions; the toolbar has no set, condition, finish or location", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    const user = userEvent.setup();
    renderPage("/mtg/inventory", <Probe />);
    await screen.findByRole("table");
    for (const name of ["Set", "Condition", "Finish"]) expect(screen.queryByRole("combobox", { name })).toBeNull();
    expect(screen.queryByRole("button", { name: "Location" })).toBeNull();
    await user.click(screen.getByRole("button", { name: /^Cond\., / }));
    await user.click(await screen.findByRole("checkbox", { name: "NM" }));
    await user.click(screen.getByRole("checkbox", { name: "LP" }));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(vi.mocked(api.getCollection).mock.lastCall![1].get("cond")).toBe("NM,LP"));
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/inventory\?cond=NM,LP$/));
  });

  it("legacy links: cond and location show their chips and reach the server as they are", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ filtered: true }));
    renderPage("/mtg/inventory?cond=NM&location=A1");
    const chips = await screen.findByRole("list", { name: "Active filters" });
    expect(within(chips).getByText("Condition: NM")).toBeInTheDocument();
    expect(within(chips).getByText("Location: A1")).toBeInTheDocument();
    expect(lastParams()).toBe("location=A1&cond=NM");
  });

  it("cost sort: the Cost header sorts ascending", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({ page: 2, num_pages: 3 }));
    const user = userEvent.setup();
    renderPage("/mtg/inventory?page=2");
    await user.click(await screen.findByRole("button", { name: /^Cost, / }));
    await user.click(await screen.findByRole("button", { name: "Ascending" }));
    await vi.waitFor(() => expect(lastParams()).toBe("ordering=cost"));
    await waitFor(() => expect(screen.getByRole("button", { name: /^Cost, / }).closest("th")).toHaveAttribute("aria-sort", "ascending"));
  });

  it("the Age column sorts newest first as ascending, and filters by the date added", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    const user = userEvent.setup();
    renderPage("/mtg/inventory");
    await user.click(await screen.findByRole("button", { name: /^Age, / }));
    await user.click(await screen.findByRole("button", { name: "Ascending" }));
    await vi.waitFor(() => expect(lastParams()).toBe("ordering=-added"));
    await user.click(screen.getByRole("button", { name: /^Age, / }));
    await user.type(await screen.findByLabelText("From"), "2026-01-01");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(lastParams()).toBe("added_from=2026-01-01&ordering=-added"));
  });

  it("the number columns filter by ranges", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    const user = userEvent.setup();
    renderPage("/mtg/inventory");
    await user.click(await screen.findByRole("button", { name: /^Margin, / }));
    await user.type(await screen.findByLabelText("Max"), "-5");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(lastParams()).toBe("margin_max=-5"));
    expect(await screen.findByText("Margin (%): ≤ -5")).toBeInTheDocument();
  });

  it("the margin from the server, as it computed it", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection({
      results: [row({ id: 1, name: "Server", cost: null, listing_price: "9.00", vs_market: "-10.0", margin: "50",
        listings: [{ market: "cm", status: "published", price: "9.00" }], market: [], badge: { label: "For sale", tone: "gold" } })],
    }));
    renderPage("/mtg/inventory");
    const table = await screen.findByRole("table");
    const header = screen.getAllByRole("columnheader").map((h) => h.textContent);
    const cells = within(within(table).getByText("Server").closest("tr")!).getAllByRole("cell");
    expect(cells[header.indexOf("Margin")]).toHaveTextContent(/^\+50%$/);
  });

  it("old links with the prices' params (the Listings' now) drop them", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    renderPage("/mtg/inventory?view=below_market&ordering=-vs_market&price_max=5", <Probe />);
    await screen.findByRole("table");
    expect(lastParams()).toBe("");
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/inventory$/));
  });

  it("listing column sorts, does not filter", async () => {
    vi.mocked(api.getCollection).mockResolvedValue(collection());
    const user = userEvent.setup();
    renderPage("/mtg/inventory");
    await user.click(await screen.findByRole("button", { name: "Listing, sort" }));
    const menu = await screen.findByRole("dialog", { name: "Listing" });
    expect(within(menu).getByRole("group", { name: "Sort" })).toBeInTheDocument();
    expect(within(menu).queryByRole("checkbox")).toBeNull();
    expect(within(menu).queryByRole("textbox")).toBeNull();
    expect(within(menu).queryByRole("button", { name: "Apply" })).toBeNull();
    await user.click(within(menu).getByRole("button", { name: "Descending" }));
    await vi.waitFor(() => expect(lastParams()).toBe("ordering=-listing"));
  });

  describe("saved views", () => {
    const VIEWS = [
      { id: 3, name: "Foils to list", query: "foil=1&view=not_listed", position: 0 },
      { id: 4, name: "Box B", query: "location=B", position: 1 },
    ];
    const tabs = () => within(screen.getByRole("navigation", { name: "Show" }));
    const nav = async () => within(await screen.findByRole("navigation", { name: "Show" }));

    it("are tabs after the built-in views, the one on screen current", async () => {
      vi.mocked(api.getCollection).mockResolvedValue(collection({ view: "not_listed", filtered: true }));
      vi.mocked(api.getViews).mockResolvedValue({ results: VIEWS });
      renderPage("/mtg/inventory?view=not_listed&foil=1&page=2");
      const foils = await (await nav()).findByRole("link", { name: "Foils to list" });
      expect(api.getViews).toHaveBeenCalledWith("mtg");
      expect(foils).toHaveAttribute("href", "/mtg/inventory?view=not_listed&foil=1");
      expect(foils).toHaveAttribute("aria-current", "page");
      expect(tabs().getByRole("link", { name: /Not listed/ })).not.toHaveAttribute("aria-current");
      expect(tabs().getByRole("link", { name: "Box B" })).toHaveAttribute("href", "/mtg/inventory?location=B");
      expect(tabs().queryByRole("button", { name: "+ Save view" })).toBeNull();
    });

    it("one is current also when its query has a param the page doesn't know", async () => {
      vi.mocked(api.getCollection).mockResolvedValue(collection({ view: "stale" }));
      vi.mocked(api.getViews).mockResolvedValue({ results: [{ id: 6, name: "Old stock", query: "view=stale&zzz=1", position: 0 }] });
      renderPage("/mtg/inventory?view=stale");
      expect(await (await nav()).findByRole("link", { name: "Old stock" })).toHaveAttribute("aria-current", "page");
    });

    it("on its first page only the saved view is current, not the built-in tab with the same URL", async () => {
      vi.mocked(api.getCollection).mockResolvedValue(collection({ filtered: true }));
      vi.mocked(api.getViews).mockResolvedValue({ results: VIEWS });
      renderPage("/mtg/inventory?location=B");
      const box = await (await nav()).findByRole("link", { name: "Box B" });
      expect(box).toHaveAttribute("aria-current", "page");
      expect(tabs().getByRole("link", { name: /All stock/ })).toHaveAttribute("href", "/mtg/inventory?location=B");
      expect(tabs().getByRole("link", { name: /All stock/ })).not.toHaveAttribute("aria-current");
      expect(screen.getAllByRole("link").filter((l) => l.getAttribute("aria-current") === "page" && l.closest("nav[aria-labelledby=views-label]"))).toEqual([box]);
    });

    it("+ Save view saves the list on screen under a name", async () => {
      vi.mocked(api.getCollection).mockResolvedValue(collection({ filtered: true }));
      vi.mocked(api.createView).mockResolvedValue({ id: 5, name: "NM 2XM", query: "cond=NM&set=2XM", position: 2 });
      renderPage("/mtg/inventory?set=2XM&cond=NM&page=3");
      await userEvent.click(await (await nav()).findByRole("button", { name: "+ Save view" }));
      const dialog = await screen.findByRole("dialog", { name: "Save view" });
      await userEvent.type(within(dialog).getByLabelText("Name"), " NM 2XM ");
      await userEvent.click(within(dialog).getByRole("button", { name: "Save view" }));
      expect(api.createView).toHaveBeenCalledWith("mtg", { name: "NM 2XM", query: "cond=NM&set=2XM" });
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    });

    it("shows the server's errors on the name", async () => {
      vi.mocked(api.getCollection).mockResolvedValue(collection());
      vi.mocked(api.createView).mockRejectedValue(new ApiError("x", 400, "invalid", undefined, { name: ["You already have a view with this name."] }));
      renderPage("/mtg/inventory");
      await userEvent.click(await (await nav()).findByRole("button", { name: "+ Save view" }));
      const dialog = await screen.findByRole("dialog", { name: "Save view" });
      await userEvent.type(within(dialog).getByLabelText("Name"), "Box B");
      await userEvent.click(within(dialog).getByRole("button", { name: "Save view" }));
      expect(await within(dialog).findByText("You already have a view with this name.")).toBeInTheDocument();
    });

    it("saved view keeps ordering: saved with the ordering and the new filters, reopened at the same URL, current", async () => {
      vi.mocked(api.getCollection).mockResolvedValue(collection({ filtered: true }));
      vi.mocked(api.createView).mockResolvedValue({ id: 5, name: "Pricey", query: "ordering=-cost&qty_min=2", position: 0 });
      renderPage("/mtg/inventory?ordering=-cost&qty_min=2", <Probe />);
      await userEvent.click(await (await nav()).findByRole("button", { name: "+ Save view" }));
      const dialog = await screen.findByRole("dialog", { name: "Save view" });
      await userEvent.type(within(dialog).getByLabelText("Name"), "Pricey");
      vi.mocked(api.getViews).mockResolvedValue({ results: [{ id: 5, name: "Pricey", query: "ordering=-cost&qty_min=2", position: 0 }] });
      await userEvent.click(within(dialog).getByRole("button", { name: "Save view" }));
      expect(api.createView).toHaveBeenCalledWith("mtg", { name: "Pricey", query: "ordering=-cost&qty_min=2" });
      const saved = await (await nav()).findByRole("link", { name: "Pricey" });
      expect(saved).toHaveAttribute("aria-current", "page");
      // Away and back through the tab: the same list.
      await userEvent.click(tabs().getByRole("link", { name: /Not listed/ }));
      await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/view=not_listed/));
      await userEvent.click(tabs().getByRole("link", { name: "Pricey" }));
      await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/inventory\?qty_min=2&ordering=-cost$/));
      expect(tabs().getByRole("link", { name: "Pricey" })).toHaveAttribute("aria-current", "page");
      expect(lastParams()).toBe("qty_min=2&ordering=-cost");
    });

    it("the current one is renamed or deleted from its menu", async () => {
      vi.mocked(api.getCollection).mockResolvedValue(collection({ filtered: true }));
      vi.mocked(api.getViews).mockResolvedValue({ results: VIEWS });
      vi.mocked(api.updateView).mockResolvedValue({ ...VIEWS[1], name: "Box B (top)" });
      vi.mocked(api.deleteView).mockResolvedValue({ messages: [{ level: "success", text: "Deleted the view Box B." }] });
      const confirm = vi.fn().mockReturnValue(true);
      vi.stubGlobal("confirm", confirm);
      renderPage("/mtg/inventory?location=B");
      await userEvent.click(await (await nav()).findByRole("button", { name: "Edit view Box B" }));
      let dialog = await screen.findByRole("dialog", { name: "Edit view" });
      expect(within(dialog).getByLabelText("Name")).toHaveValue("Box B");
      await userEvent.type(within(dialog).getByLabelText("Name"), " (top)");
      await userEvent.click(within(dialog).getByRole("button", { name: "Rename" }));
      expect(api.updateView).toHaveBeenCalledWith(4, { name: "Box B (top)" });
      await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());

      await userEvent.click(tabs().getByRole("button", { name: "Edit view Box B" }));
      dialog = await screen.findByRole("dialog", { name: "Edit view" });
      await userEvent.click(within(dialog).getByRole("button", { name: "Delete view" }));
      expect(confirm).toHaveBeenCalledWith('Delete the view "Box B"?');
      expect(api.deleteView).toHaveBeenCalledWith(4);
      expect(await screen.findByText("Deleted the view Box B.")).toBeInTheDocument();
    });
  });

  describe("bulk actions", () => {
    const rows = () => [
      row({ id: 7, name: "Thoughtseize", quantity: 3, cost: "9.00", listing_price: "11.00", listings: [{ market: "ct", status: "published", price: "11.00" }] }),
      row({ id: 8, name: "Grief", quantity: 2, listing_price: null }),
      row({ id: 9, name: "Solitude", quantity: 1 }),
    ];
    const done = { messages: [{ level: "success" as const, text: "Updated 2 items." }], count: 2 };

    async function selectTwo() {
      vi.mocked(api.getCollection).mockResolvedValue(collection({ results: rows(), count: 3 }));
      vi.mocked(api.bulkUpdate).mockResolvedValue(done);
      renderPage("/mtg/inventory");
      expect(await screen.findByRole("table")).toBeInTheDocument();
      expect(screen.queryByRole("toolbar", { name: "Bulk actions" })).not.toBeInTheDocument();
      await userEvent.click(screen.getByRole("checkbox", { name: "Select Thoughtseize" }));
      await userEvent.click(screen.getByRole("checkbox", { name: "Select Grief" }));
      return screen.getByRole("toolbar", { name: "Bulk actions" });
    }

    async function expectCleared() {
      expect(await screen.findByText("Updated 2 items.")).toBeInTheDocument();
      expect(screen.queryByRole("toolbar", { name: "Bulk actions" })).not.toBeInTheDocument();
      expect(screen.getByRole("checkbox", { name: "Select Thoughtseize" })).not.toBeChecked();
    }

    it("selected rows are highlighted and counted in the bar", async () => {
      const bar = await selectTwo();
      expect(bar).toHaveTextContent("2 selected");
      expect(bar).toHaveTextContent("· 5 copies · €27.00 at cost");
      expect(screen.getByText("Thoughtseize").closest("tr")).toHaveAttribute("data-selected", "true");
      expect(screen.getByText("Solitude").closest("tr")).not.toHaveAttribute("data-selected");
      expect(screen.getByRole("checkbox", { name: "Select all on this page" })).toHaveAttribute("data-state", "indeterminate");
    });

    it("the header checkbox selects and deselects the whole page", async () => {
      vi.mocked(api.getCollection).mockResolvedValue(collection({ results: rows(), count: 3 }));
      renderPage("/mtg/inventory");
      await userEvent.click(await screen.findByRole("checkbox", { name: "Select all on this page" }));
      expect(screen.getByRole("toolbar", { name: "Bulk actions" })).toHaveTextContent("3 selected");
      expect(screen.getByRole("checkbox", { name: "Select Solitude" })).toBeChecked();
      await userEvent.click(screen.getByRole("checkbox", { name: "Select all on this page" }));
      expect(screen.queryByRole("toolbar", { name: "Bulk actions" })).not.toBeInTheDocument();
    });

    it("the bar has no trend action, and no Reprice (the Listings' bar has it)", async () => {
      const bar = await selectTwo();
      expect(within(bar).queryByRole("button", { name: /trend/i })).toBeNull();
      expect(within(bar).getAllByRole("button").map((b) => b.textContent)).toEqual(
        ["List on…", "Move location", "Delete"],
      );
    });

    it("List on… asks the markets and lists the selection there at the rules' price", async () => {
      const bar = await selectTwo();
      await userEvent.click(within(bar).getByRole("button", { name: "List on…" }));
      const dialog = await screen.findByRole("dialog", { name: "List on…" });
      expect(dialog).toHaveTextContent("at the price your rules set, or priced at the next sync from the market");
      expect(dialog).not.toHaveTextContent(/trend/i);
      expect(within(dialog).getByRole("checkbox", { name: "CardTrader" })).toBeChecked();
      expect(within(dialog).getByRole("checkbox", { name: "Cardmarket" })).not.toBeChecked();
      await userEvent.click(within(dialog).getByRole("checkbox", { name: "CardTrader" }));
      expect(within(dialog).getByRole("button", { name: "List" })).toBeDisabled();
      await userEvent.click(within(dialog).getByRole("checkbox", { name: "Cardmarket" }));
      await userEvent.click(within(dialog).getByRole("checkbox", { name: "CardTrader" }));
      await userEvent.click(within(dialog).getByRole("button", { name: "List" }));
      expect(api.bulkUpdate).toHaveBeenCalledWith("mtg", { ids: [7, 8], action: "list", markets: ["cm", "ct"] });
      await expectCleared();
    });

    it("Move location asks the location; blank clears it", async () => {
      const bar = await selectTwo();
      await userEvent.click(within(bar).getByRole("button", { name: "Move location" }));
      const dialog = await screen.findByRole("dialog", { name: "Move location" });
      expect(within(dialog).getByLabelText("Location")).toHaveAttribute("maxlength", "40");
      await userEvent.type(within(dialog).getByLabelText("Location"), " B1·04 ");
      await userEvent.click(within(dialog).getByRole("button", { name: "Move" }));
      expect(api.bulkUpdate).toHaveBeenCalledWith("mtg", { ids: [7, 8], action: "set_location", location: "B1·04" });
      await expectCleared();
    });

    it("a cancelled dialog keeps the selection and sends nothing", async () => {
      const bar = await selectTwo();
      await userEvent.click(within(bar).getByRole("button", { name: "Move location" }));
      await userEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Cancel" }));
      expect(api.bulkUpdate).not.toHaveBeenCalled();
      expect(screen.getByRole("toolbar", { name: "Bulk actions" })).toHaveTextContent("2 selected");
    });

    it("Delete asks to confirm", async () => {
      const confirm = vi.fn().mockReturnValueOnce(false).mockReturnValueOnce(true);
      vi.stubGlobal("confirm", confirm);
      const bar = await selectTwo();
      await userEvent.click(within(bar).getByRole("button", { name: "Delete" }));
      expect(confirm).toHaveBeenCalledWith("Delete 2 items from the collection?");
      expect(api.bulkUpdate).not.toHaveBeenCalled();
      await userEvent.click(within(bar).getByRole("button", { name: "Delete" }));
      expect(api.bulkUpdate).toHaveBeenCalledWith("mtg", { ids: [7, 8], action: "delete" });
      await expectCleared();
    });

    it("the selection is dropped when the filters or the view change", async () => {
      await selectTwo();
      await userEvent.click(within(screen.getByRole("navigation", { name: "Show" })).getByRole("link", { name: /Not listed/ }));
      await vi.waitFor(() => expect(lastParams()).toBe("view=not_listed"));
      expect(screen.queryByRole("toolbar", { name: "Bulk actions" })).not.toBeInTheDocument();
      expect(screen.getByRole("checkbox", { name: "Select Thoughtseize" })).not.toBeChecked();
    });
  });
});
