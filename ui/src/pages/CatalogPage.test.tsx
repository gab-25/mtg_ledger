import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { useRouter } from "@tanstack/react-router";
import userEvent from "@testing-library/user-event";
import { chooseOption } from "@/test/select";
import * as api from "../api/catalog";
import * as collection from "../api/collection";
import type { CatalogFilters, CatalogSearch, Printing } from "../api/catalog";
import { catalogPrinting } from "../test/fixtures";
import { useShownUrl } from "@/test/location";
import { mockMe, renderPage } from "../test/renderPage";

/** The URL on screen. */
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

vi.mock("../api/account");
vi.mock("../api/catalog");
vi.mock("../api/collection");

function printing(over: Partial<Printing> = {}): Printing {
  return catalogPrinting({ image_url: "https://img/ugin.jpg", ...over });
}

const filters = (over: Partial<CatalogFilters> = {}): CatalogFilters => ({
  q: "ugin", set: "", number: "", kind: "", category: "", owned: false, rarity: "", ordering: "", ...over,
});

function results(over: Partial<CatalogSearch> = {}): CatalogSearch {
  return {
    searched: true, filters: filters(),
    results: [printing(), printing({ id: "mtg:dmr:45", name: "Counterspell", image_url: "", expansion_code: "dmr", expansion_name: "Dominaria Remastered", number: "45", variant: "Showcase", owned_qty: 2, rarity: "", year: null, sold_30d: null, owned_locations: ["B1·09", "BULK·C4"], price_eur: null, price_eur_foil: null })],
    count: 2, page: 1, num_pages: 1, rarities: ["Common", "Mythic"], suggestion: null,
    prices_updated_at: "2026-12-30T10:00:00+00:00", ...over,
  };
}

const lastParams = () => vi.mocked(api.searchCatalog).mock.lastCall![0].toString();

beforeEach(() => {
  mockMe();
  vi.mocked(api.getCategories).mockResolvedValue(["booster_box", "Booster Box"]);
  vi.mocked(collection.getChoices).mockResolvedValue({
    conditions: [["NM", "Near Mint"], ["EX", "Excellent"]], languages: [["EN", "English"], ["IT", "Italian"]],
    listing_statuses: [],
  });
  vi.mocked(collection.addToCollection).mockResolvedValue({
    messages: [{ level: "success", text: "Added 1× Ugin, the Spirit Dragon." }], id: 3,
  });
});

/** Opens the Add dialog of the table row showing `name`. */
async function openAdd(name: string) {
  const table = await screen.findByRole("table");
  const row = within(table).getByText(name).closest("tr")!;
  await userEvent.click(within(row).getByRole("button", { name: "Add" }));
  return screen.findByRole("dialog", { name: "Add stock" });
}

describe("CatalogPage", () => {
  it("before searching shows the hint and no table", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue({ searched: false, filters: filters({ q: "" }) });
    renderPage("/catalog/");
    expect(await screen.findByRole("heading", { name: "Catalog" })).toBeInTheDocument();
    const hint = screen.getByText(/every printing, cards and sealed products — by name/i);
    expect(hint).not.toHaveTextContent(/Cardmarket|price/i);
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Clear all" })).not.toBeInTheDocument();
    expect(document.title).toBe("Catalog · MTG Ledger");
  });

  it("before searching lists the latest releases", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue({
      ...results({ count: 120, num_pages: 3 }), searched: false,
      filters: filters({ q: "" }),
    });
    renderPage("/catalog/");
    const table = await screen.findByRole("table");
    expect(within(table).getByText("Ugin, the Spirit Dragon")).toBeInTheDocument();
    expect(screen.getByText("Latest releases")).toBeInTheDocument();
    expect(screen.getByText(/Showing 2 of 120 printings/)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Next" })).toHaveAttribute("href", "/catalog?page=2");
    expect(screen.queryByRole("button", { name: "Clear all" })).not.toBeInTheDocument();
  });

  it("shows the printings with their EUR prices", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin");
    const table = await screen.findByRole("table");
    expect(within(table).getAllByRole("columnheader").map((h) => h.textContent)).toEqual(
      ["Printing", "Year", "Rarity", "In stock", "Sold 30d", "Price", "Add"],
    );
    expect(table).not.toHaveTextContent(/trend/i);
    const [, ugin, counter] = within(table).getAllByRole("row");
    expect(within(ugin).getByTitle("Core Set 2021")).toHaveTextContent("Core Set 2021 · M21 · #1");
    expect(within(ugin).getByText("2020")).toBeInTheDocument();
    expect(within(ugin).getByText("Mythic")).toBeInTheDocument();
    expect(within(ugin).getByText("3")).toBeInTheDocument(); // sold 30d
    expect(within(ugin).queryByText("FOIL")).not.toBeInTheDocument();
    expect(ugin.querySelector("img")).toHaveAttribute("src", "https://img/ugin.jpg");
    expect(within(ugin).getByText("€0.35")).toBeInTheDocument();
    expect(within(ugin).getByText("foil €1.20")).toBeInTheDocument();
    expect(within(counter).getByText("2")).toBeInTheDocument();
    expect(within(counter).getByTitle("Dominaria Remastered")).toHaveTextContent("DMR · #45 · Showcase");
    expect(within(counter).getAllByText("—")).toHaveLength(4); // year, rarity, sold, price
    expect(counter).not.toHaveTextContent("foil");
    expect(counter.querySelector("img")).toBeNull();
    expect(screen.getByText("2 printings of ugin")).toBeInTheDocument();
    expect(screen.getByText("Showing 2 of 2 printings")).toBeInTheDocument();
    expect(screen.queryByText(/price guide/)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Clear all" })).toBeInTheDocument();
  });

  it("there is no finish filter: an old finish=foil link shows the printings as they are", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin&finish=foil");
    const table = await screen.findByRole("table");
    expect(screen.queryByLabelText("Finish")).not.toBeInTheDocument();
    expect(within(table).queryByText("FOIL")).not.toBeInTheDocument();
  });

  it("filters by several rarities from the header", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results({ rarities: ["Common", "Rare", "Mythic"] }));
    renderPage("/catalog/?q=ugin");
    const table = await screen.findByRole("table");
    await userEvent.click(within(table).getByRole("button", { name: "Rarity, filter" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Rare" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Mythic" }));
    await userEvent.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(lastParams()).toBe("q=ugin&rarity=Rare%2CMythic"));
    expect(await screen.findByRole("list", { name: "Active filters" })).toHaveTextContent("Rarity: Rare, Mythic");
  });

  it("the Printing header filters by set and number, In stock by owned and range, Sold 30d by range", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin");
    const table = await screen.findByRole("table");
    await userEvent.click(within(table).getByRole("button", { name: "Printing, sort and filter" }));
    await userEvent.type(screen.getByLabelText("Set"), "m21");
    await userEvent.type(screen.getByLabelText("Number"), "7");
    await userEvent.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(lastParams()).toBe("q=ugin&set=m21&number=7"));
    await userEvent.click(within(table).getByRole("button", { name: "In stock, sort and filter" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Owned only" }));
    await userEvent.type(screen.getByLabelText("Min"), "2");
    await userEvent.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(lastParams()).toBe("q=ugin&set=m21&number=7&owned=1&stock_min=2"));
    await userEvent.click(within(table).getByRole("button", { name: "Sold 30d, sort and filter" }));
    await userEvent.type(screen.getByLabelText("Max"), "5");
    await userEvent.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(lastParams()).toBe("q=ugin&set=m21&number=7&owned=1&stock_min=2&sold_max=5"));
  });

  it("the search, type and category stay in the toolbar; Clear all clears every filter", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin&kind=sealed&set=m21&ordering=name");
    await screen.findByRole("table");
    expect(screen.getByLabelText("Search the catalog")).toHaveValue("ugin");
    expect(screen.getByLabelText("Type")).toHaveTextContent("Sealed");
    expect(screen.queryByLabelText("Set code")).not.toBeInTheDocument();
    expect(screen.queryByLabelText("In my collection")).not.toBeInTheDocument();
    const chips = screen.getByRole("list", { name: "Active filters" });
    expect(chips).toHaveTextContent("Set: m21");
    expect(chips).toHaveTextContent("Search: ugin");
    expect(chips).toHaveTextContent("Type: Sealed");
    await userEvent.click(screen.getByRole("button", { name: "Clear all" }));
    await vi.waitFor(() => expect(lastParams()).toBe("ordering=name"));
  });

  it("sorts from the header menus; the old header links are gone", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin&page=2");
    const table = await screen.findByRole("table");
    expect(within(table).queryByRole("link", { name: "Printing" })).not.toBeInTheDocument();
    expect(within(table).queryByRole("link", { name: "Year" })).not.toBeInTheDocument();
    await userEvent.click(within(table).getByRole("button", { name: "In stock, sort and filter" }));
    await userEvent.click(screen.getByRole("button", { name: "Descending" }));
    await vi.waitFor(() => expect(lastParams()).toBe("q=ugin&ordering=-stock"));
    expect(within(table).getByRole("columnheader", { name: /In stock/ })).toHaveAttribute("aria-sort", "descending");
    expect(screen.getByText("2 printings of ugin · sorted by stock")).toBeInTheDocument();
  });

  it("sorts and filters by price from the Price header", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin");
    const table = await screen.findByRole("table");
    await userEvent.click(within(table).getByRole("button", { name: "Price, sort and filter" }));
    await userEvent.click(screen.getByRole("button", { name: "Descending" }));
    await vi.waitFor(() => expect(lastParams()).toBe("q=ugin&ordering=-price"));
    expect(screen.getByText("2 printings of ugin · sorted by price")).toBeInTheDocument();
    await userEvent.click(within(table).getByRole("button", { name: /^Price, sorted descending/ }));
    await userEvent.type(screen.getByLabelText("Min"), "0.5");
    await userEvent.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(lastParams()).toBe("q=ugin&price_min=0.5&ordering=-price"));
  });

  it("the detail shows the prices and their date", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin&p=mtg%3Am21%3A1");
    let aside = await screen.findByRole("complementary", { name: "Printing detail" });
    expect(aside).toHaveTextContent("€0.35 · foil €1.20");
    expect(aside).toHaveTextContent("Scryfall prices of 30 Dec 2026");
    await userEvent.click(within(screen.getByRole("table")).getByText("DMR · #45 · Showcase", { exact: false }));
    await vi.waitFor(() => expect(screen.getByRole("complementary", { name: "Printing detail" })).toHaveTextContent("Counterspell"));
    aside = screen.getByRole("complementary", { name: "Printing detail" });
    expect(aside).toHaveTextContent("No price");
    expect(aside).not.toHaveTextContent("€");
  });

  it("before the first catalog update with prices, the detail has no price date", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results({ prices_updated_at: null }));
    renderPage("/catalog/?q=ugin&p=mtg%3Am21%3A1");
    const aside = await screen.findByRole("complementary", { name: "Printing detail" });
    expect(aside).toHaveTextContent("€0.35");
    expect(aside).not.toHaveTextContent("Scryfall prices of");
  });

  it("Year sorts newest first as descending: ordering=year is the legacy newest-first link", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin&ordering=year");
    const table = await screen.findByRole("table");
    expect(within(table).getByRole("columnheader", { name: /Year/ })).toHaveAttribute("aria-sort", "descending");
    expect(screen.getByText("2 printings of ugin · sorted by year")).toBeInTheDocument();
    await userEvent.click(within(table).getByRole("button", { name: "Year, sorted descending — sort and filter" }));
    await userEvent.click(screen.getByRole("button", { name: "Ascending" }));
    await vi.waitFor(() => expect(lastParams()).toBe("q=ugin&ordering=-year"));
  });

  it("an invalid ordering, selection or page and an unknown param are ignored, as in the API call and the URL", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog?q=ugin&ordering=x&kind=boh&owned=0&page=abc&zzz=1", <Probe />);
    await screen.findByRole("table");
    expect(lastParams()).toBe("q=ugin");
    expect(screen.getByText("2 printings of ugin")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/catalog\?q=ugin$/));
  });

  it("an old trend ordering is not named nor marked", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin&ordering=-trend");
    const table = await screen.findByRole("table");
    expect(screen.getByText("2 printings of ugin")).toBeInTheDocument();
    expect(within(table).getAllByRole("columnheader").filter((h) => h.hasAttribute("aria-sort"))).toHaveLength(0);
  });

  it("a click on a row shows the printing in the detail aside", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin");
    const table = await screen.findByRole("table");
    expect(screen.queryByRole("complementary", { name: "Printing detail" })).not.toBeInTheDocument();
    await userEvent.click(within(table).getByText("DMR · #45 · Showcase", { exact: false }));
    const aside = await screen.findByRole("complementary", { name: "Printing detail" });
    expect(within(aside).getByRole("heading", { name: "Counterspell" })).toBeInTheDocument();
    expect(aside).toHaveTextContent("Dominaria Remastered · DMR #45");
    expect(aside).toHaveTextContent("You hold 2 copies in B1·09, BULK·C4");
    expect(within(aside).getByRole("link", { name: "View in inventory" })).toHaveAttribute("href", "/inventory?q=Counterspell&set=dmr");
    expect(within(table).getAllByRole("row")[2]).toHaveAttribute("aria-selected", "true");
    await userEvent.click(within(aside).getByRole("button", { name: "Add" }));
    expect(await screen.findByRole("dialog", { name: "Add stock" })).toHaveTextContent("Counterspell");
  });

  it("the selected printing comes from the URL", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin&p=mtg%3Am21%3A1");
    const aside = await screen.findByRole("complementary", { name: "Printing detail" });
    // The selected printing is the page's, not the API's: the search is sent without it.
    expect(vi.mocked(api.searchCatalog).mock.calls.map(([params]) => params.toString())).toEqual(["q=ugin"]);
    expect(aside).toHaveTextContent("Core Set 2021 · M21 #1 · Mythic");
    expect(aside).not.toHaveTextContent(/trend/i);
    expect(within(aside).queryByRole("figure")).not.toBeInTheDocument();
    expect(aside).toHaveTextContent("You hold no copies.");
    await userEvent.click(within(aside).getByRole("link", { name: "Close the detail" }));
    await vi.waitFor(() => expect(screen.queryByRole("complementary", { name: "Printing detail" })).not.toBeInTheDocument());
  });

  it("clicking a product's image shows it enlarged", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin");
    await userEvent.click(await screen.findByRole("button", { name: "Show Ugin, the Spirit Dragon" }));
    const dialog = await screen.findByRole("dialog", { name: "Ugin, the Spirit Dragon" });
    expect(within(dialog).getByRole("img", { name: "Ugin, the Spirit Dragon" })).toHaveAttribute("src", "https://img/ugin.jpg");
    expect(screen.queryByRole("button", { name: "Show Counterspell" })).not.toBeInTheDocument();
  });

  it("searches as you type from the third character, keeping the box focused", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin");
    const box = await screen.findByLabelText("Search the catalog");
    await userEvent.clear(box);
    await userEvent.type(box, "co");
    await new Promise((r) => setTimeout(r, 400));
    expect(lastParams()).toBe("q=ugin");
    await userEvent.type(box, "unter ");
    await vi.waitFor(() => expect(lastParams()).toBe("q=counter"));
    expect(box).toHaveFocus();
    expect(box).toHaveValue("counter "); // the trailing space being typed is kept
  });

  it("no results: did you mean and clear filters, with no report form", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(
      results({ results: [], count: 0, filters: filters({ q: "lightnig bolth" }), suggestion: "Lightning Bolt" }),
    );
    renderPage("/catalog/?q=lightnig+bolth");
    expect(await screen.findByRole("heading", { name: /cards match “lightnig bolth”/ })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Lightning Bolt" })).toHaveAttribute("href", "/catalog?q=Lightning+Bolt");
    expect(screen.getByRole("link", { name: "Clear filters" })).toHaveAttribute("href", "/catalog");
    expect(screen.queryByRole("button", { name: "Report a missing card" })).not.toBeInTheDocument();
  });

  it("column filters with no results keep the headers and chips, so one filter can be loosened", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(
      results({ results: [], count: 0, filters: filters({ q: "", set: "tm21" }) }),
    );
    renderPage("/catalog/?set=tm21&stock_min=5");
    expect(await screen.findByRole("heading", { name: "Nothing matches these criteria." })).toBeInTheDocument();
    expect(screen.queryByText(/Did you mean/)).not.toBeInTheDocument();
    const table = screen.getByRole("table");
    expect(within(table).getByRole("button", { name: "In stock, filtered — sort and filter" })).toBeInTheDocument();
    const chips = screen.getByRole("list", { name: "Active filters" });
    expect(chips).toHaveTextContent("Set: tm21");
    await userEvent.click(within(chips).getByRole("button", { name: "Remove In stock: ≥ 5" }));
    await vi.waitFor(() => expect(lastParams()).toBe("set=tm21"));
  });

  it("typing refinements replace the history entry of the first search", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog", <Probe back />);
    const box = await screen.findByLabelText("Search the catalog");
    await userEvent.type(box, "ugi");
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("?q=ugi"));
    await userEvent.type(box, "n");
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("?q=ugin"));
    fireEvent.click(screen.getByTestId("back")); // the first search was pushed, the refinement replaced it
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/catalog$/));
  });

  it("a filter or sort change drops the selected printing", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin&p=mtg%3Am21%3A1", <Probe />);
    const table = await screen.findByRole("table");
    await userEvent.click(within(table).getByRole("button", { name: "Sold 30d, sort and filter" }));
    await userEvent.click(screen.getByRole("button", { name: "Ascending" }));
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/catalog\?q=ugin&ordering=sold$/));
  });

  it("a legacy ?rarity=Rare link shows Rare selected in the Rarity menu", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results({ rarities: ["Common", "Rare", "Mythic"] }));
    renderPage("/catalog/?q=ugin&rarity=Rare");
    const table = await screen.findByRole("table");
    await userEvent.click(within(table).getByRole("button", { name: "Rarity, filtered — filter" }));
    expect(screen.getByRole("checkbox", { name: "Rare" })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: "Mythic" })).not.toBeChecked();
  });

  it("no results without a search text", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(
      results({ results: [], count: 0, filters: filters({ q: "", set: "tm21" }) }),
    );
    renderPage("/catalog/?set=tm21");
    expect(await screen.findByRole("heading", { name: "Nothing matches these criteria." })).toBeInTheDocument();
    expect(screen.queryByText(/Did you mean/)).not.toBeInTheDocument();
  });

  it("the pager keeps the filters", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(
      results({ filters: filters({ q: "", set: "tm21", owned: true }), page: 1, num_pages: 2, count: 60 }),
    );
    renderPage("/catalog/?set=tm21&owned=1");
    const pager = await screen.findByRole("navigation", { name: "Pagination" });
    expect(within(pager).getByRole("link", { name: "Next" })).toHaveAttribute("href", "/catalog?set=tm21&owned=1&page=2");
  });

  it("selects a printing whose id has ':' '/' and '★'", async () => {
    const id = "mtg:sv1/2:25★";
    vi.mocked(api.searchCatalog).mockResolvedValue(results({ results: [printing({ id, name: "Lightning Bolt" })] }));
    renderPage(`/catalog/?q=bolt&p=${encodeURIComponent(id)}`);
    const aside = await screen.findByRole("complementary", { name: "Printing detail" });
    expect(within(aside).getByRole("heading", { name: "Lightning Bolt" })).toBeInTheDocument();
    const table = screen.getByRole("table");
    expect(within(table).getByRole("link", { name: "Lightning Bolt" }))
      .toHaveAttribute("href", "/catalog?q=bolt&p=mtg%3Asv1%2F2%3A25%E2%98%85");
  });
  it("filters by type", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin");
    await screen.findByRole("table");
    await chooseOption(screen.getByLabelText("Type"), "Sealed");
    await vi.waitFor(() => expect(lastParams()).toBe("q=ugin&kind=sealed"));
  });
  it("filters by a category with a space", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin");
    await screen.findByRole("table");
    await chooseOption(screen.getByLabelText("Category"), "Booster Box");
    await vi.waitFor(() => expect(lastParams()).toBe("q=ugin&category=Booster+Box"));
  });
  it("humanizes a category label and keeps its raw value in the URL", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin");
    await screen.findByRole("table");
    await chooseOption(screen.getByLabelText("Category"), "Booster box");
    await vi.waitFor(() => expect(lastParams()).toBe("q=ugin&category=booster_box"));
  });
  it("keeps type and category in the pager", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(
      results({ filters: filters({ q: "ugin", kind: "sealed", category: "Booster Box" }), page: 1, num_pages: 2, count: 60 }));
    renderPage("/catalog/?q=ugin&kind=sealed&category=Booster+Box");
    const pager = await screen.findByRole("navigation", { name: "Pagination" });
    expect(within(pager).getByRole("link", { name: "Next" }))
      .toHaveAttribute("href", "/catalog?q=ugin&kind=sealed&category=Booster+Box&page=2");
    expect(screen.getByLabelText("Type")).toHaveTextContent("Sealed");
    expect(screen.getByLabelText("Category")).toHaveTextContent("Booster Box");
  });
  it("shows the variant next to the number", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results({ results: [printing({ variant: "borderless" })] }));
    renderPage("/catalog/?q=ugin");
    expect(await screen.findByText("Core Set 2021 · M21 · #1 · borderless")).toBeInTheDocument();
  });
  it("a sealed printing has no number", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results({ results: [printing({
      id: "mtg:sealed:m21-booster-box", kind: "sealed", name: "M21 Booster Box", number: "", category: "booster_box", rarity: "" })] }));
    renderPage("/catalog/?q=m21");
    const row = within(await screen.findByRole("table")).getByText("M21 Booster Box").closest("tr")!;
    expect(row).toHaveTextContent("Core Set 2021 · M21");
    expect(row).not.toHaveTextContent("#");
  });
  it("marks a retired printing", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results({ results: [printing({ in_catalog: false }), printing({ id: "mtg:dmr:45", name: "Counterspell" })] }));
    renderPage("/catalog/?q=ugin");
    const table = await screen.findByRole("table");
    const retired = within(table).getByText("Ugin, the Spirit Dragon").closest("tr")!;
    expect(within(retired).getByText("Out of catalog")).toHaveAttribute("data-variant", "neutral");
    expect(within(within(table).getByText("Counterspell").closest("tr")!).queryByText("Out of catalog")).toBeNull();
  });
});

describe("Adding from the catalog", () => {
  // The dialog itself is covered by AddFromCatalog.test.tsx: here only what the catalog page does with it.
  it("a row's Add opens the dialog for that printing", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin");
    const dialog = await openAdd("Counterspell");
    expect(dialog).toHaveTextContent("Counterspell");
    expect(dialog).not.toHaveTextContent("Ugin, the Spirit Dragon");
  });

  it("after an add the search box gets the focus, its text kept", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin");
    const dialog = await openAdd("Ugin, the Spirit Dragon");
    await userEvent.click(within(dialog).getByRole("button", { name: /^Add \d+ cop/ }));
    expect(collection.addToCollection).toHaveBeenCalledWith(expect.objectContaining({ printing: "mtg:m21:1" }));
    expect(await screen.findByText("Added 1× Ugin, the Spirit Dragon.")).toBeInTheDocument();
    await vi.waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    const search = screen.getByLabelText("Search the catalog");
    await vi.waitFor(() => expect(search).toHaveFocus());
    expect(search).toHaveValue("ugin");
  });

  it("closing the dialog without adding does not move the focus to the search", async () => {
    vi.mocked(api.searchCatalog).mockResolvedValue(results());
    renderPage("/catalog/?q=ugin");
    await openAdd("Ugin, the Spirit Dragon");
    await userEvent.keyboard("{Escape}");
    await vi.waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(collection.addToCollection).not.toHaveBeenCalled();
    expect(screen.getByLabelText("Search the catalog")).not.toHaveFocus();
  });
});
