import { screen, waitFor, within } from "@testing-library/react";
import { useShownUrl } from "@/test/location";
import userEvent from "@testing-library/user-event";
import { ApiError } from "../api/client";
import * as collection from "../api/collection";
import * as api from "../api/sale";
import type { ListingDetail, Listings, MarketListing, SaleRow } from "../api/sale";
import { mockMe, renderPage } from "../test/renderPage";

vi.mock("../api/account");
vi.mock("../api/collection");
vi.mock("../api/sale");

const STATUSES: [string, string][] = [
  ["published", "Published"], ["to_publish", "To publish"], ["paused", "Paused"], ["error", "Error"], ["sold", "Sold"],
];

function sale(over: Partial<SaleRow> = {}): SaleRow {
  return {
    item_id: 7, market: "ct", name: "Counterspell", set_code: "DMR", condition: "NM", language: "EN", foil: false, quantity: 2,
    price: "3.00", status: "published", error_message: "", listed_at: null, badge: { label: "Published", tone: "ok" },
    market_price: null, market_offers: null, market_price_at: null, vs_market: null, ...over,
  };
}

const STATS = { active: 1, value: "6.00", sold_month: 0, to_publish: 0, paused: 0, error: 0, below_market: 0 };

function listings(over: Partial<Listings> = {}): Listings {
  return { stats: STATS, by_market: { cm: STATS, ct: STATS }, market: "", status: "", below_market: false, results: [sale()], ...over };
}

const ct = (over: Partial<MarketListing> = {}): MarketListing => ({
  market: "ct", quantity: 2, price: "3.00", status: "published", error_message: "", listed_at: null, market_listing_id: "991",
  market_price: null, market_offers: null, market_price_at: null, ...over,
});

function detail(markets: MarketListing[] = [ct()], over: Partial<ListingDetail> = {}): ListingDetail {
  return {
    game: "mtg",
    item: { id: 7, name: "Counterspell", set_code: "DMR", condition: "NM", language: "EN", foil: false, quantity: 2 },
    listings: markets,
    ...over,
  };
}

/** Shows where the app is. */
function Probe() {
  const { pathname, search } = useShownUrl();
  return <output data-testid="location">{pathname + search}</output>;
}

beforeEach(() => {
  mockMe();
  vi.mocked(collection.getChoices).mockResolvedValue({ conditions: [], languages: [], listing_statuses: STATUSES });
  vi.mocked(api.getListings).mockResolvedValue(listings());
});

async function dialogAt(path: string) {
  renderPage(path);
  const dialog = await screen.findByRole("dialog", { name: "Counterspell" });
  await within(dialog).findByRole("region", { name: "CardTrader listing" });
  return dialog;
}

const section = (dialog: HTMLElement, market: "Cardmarket" | "CardTrader") => within(dialog).getByRole("region", { name: `${market} listing` });

describe("ListingDialog", () => {
  it("moves to the game of the card when opened under another game", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail([ct()], { game: "pokemon" }));
    renderPage("/mtg/sale?sell=7", <Probe />);
    await screen.findByRole("dialog", { name: "Counterspell" });
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("/pokemon/sale?sell=7"));
    expect(await screen.findByRole("dialog", { name: "Counterspell" })).toBeInTheDocument();
  });

  it("opens from Edit: a section per market; saves the CardTrader listing", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail());
    vi.mocked(api.saveListing).mockResolvedValue({ messages: [{ level: "success", text: "Listing for Counterspell saved." }] });
    renderPage("/mtg/sale/");
    const link = await screen.findByRole("link", { name: "Edit Counterspell on CardTrader" });
    expect(link).toHaveAttribute("href", "/mtg/sale?sell=7");
    await userEvent.click(link);
    const dialog = await screen.findByRole("dialog", { name: "Counterspell" });
    expect(within(dialog).getByText("DMR · NM · EN · 2 owned")).toBeInTheDocument();
    const cardtrader = within(await within(dialog).findByRole("region", { name: "CardTrader listing" }));
    expect(cardtrader.getByRole("spinbutton", { name: "Quantity" })).toHaveValue(2);
    expect(cardtrader.getByRole("spinbutton", { name: "Price" })).toHaveValue(3);
    expect(cardtrader.getByRole("combobox", { name: "Status" })).toHaveTextContent("Published");
    expect(cardtrader.getByText(/Changes to a published listing are queued/)).toBeInTheDocument();
    expect(cardtrader.getByText("Published", { selector: "[data-tone]" })).toHaveAttribute("data-tone", "ok");
    const cardmarket = within(section(dialog, "Cardmarket"));
    expect(cardmarket.getByText("Not listed on Cardmarket.")).toBeInTheDocument();
    expect(cardmarket.queryByRole("spinbutton")).not.toBeInTheDocument();
    expect(cardtrader.queryByRole("button", { name: /Save/ })).not.toBeInTheDocument(); // one Save, for every market
    const save = within(dialog).getByRole("button", { name: "Save" });
    expect(save).toBeDisabled(); // nothing changed yet
    await userEvent.clear(cardtrader.getByRole("spinbutton", { name: "Price" }));
    await userEvent.type(cardtrader.getByRole("spinbutton", { name: "Price" }), "3.5");
    await userEvent.click(save);
    expect(api.saveListing).toHaveBeenCalledTimes(1);
    expect(api.saveListing).toHaveBeenCalledWith(7, { market: "ct", quantity: "2", price: "3.5", status: "published" });
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByText("Listing for Counterspell saved.")).toBeInTheDocument();
  });

  it("lists on another market: the copies owned, at the other market's price", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail());
    vi.mocked(api.saveListing).mockResolvedValue({ messages: [] });
    const dialog = await dialogAt("/mtg/sale?sell=7");
    const cardmarket = within(section(dialog, "Cardmarket"));
    await userEvent.click(cardmarket.getByRole("button", { name: "List on Cardmarket" }));
    expect(cardmarket.getByRole("spinbutton", { name: "Quantity" })).toHaveValue(2);
    expect(cardmarket.getByRole("spinbutton", { name: "Price" })).toHaveValue(3);
    expect(cardmarket.getByText("The listing is queued as “To publish”: it goes to Cardmarket at the next sync.")).toBeInTheDocument();
    expect(cardmarket.queryByRole("button", { name: "Remove listing" })).not.toBeInTheDocument();
    await userEvent.click(cardmarket.getByRole("button", { name: "Don’t list" }));
    expect(cardmarket.queryByRole("spinbutton")).not.toBeInTheDocument();
    await userEvent.click(cardmarket.getByRole("button", { name: "List on Cardmarket" }));
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(api.saveListing).toHaveBeenCalledTimes(1);
    expect(api.saveListing).toHaveBeenCalledWith(7, { market: "cm", quantity: "2", price: "3.00", status: "to_publish" });
  });

  it("not for sale anywhere: both markets offer to list, no Cardmarket trend", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail([]));
    const dialog = await dialogAt("/mtg/sale?sell=7");
    expect(within(section(dialog, "CardTrader")).getByRole("button", { name: "List on CardTrader" })).toBeInTheDocument();
    expect(within(section(dialog, "Cardmarket")).getByRole("button", { name: "List on Cardmarket" })).toBeInTheDocument();
    expect(within(dialog).queryByText(/trend/i)).not.toBeInTheDocument();
    expect(within(dialog).queryByRole("button", { name: "Remove listing" })).not.toBeInTheDocument();
  });

  it("a new listing starts without a price: it is priced at the next sync", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail([]));
    vi.mocked(api.saveListing).mockResolvedValue({ messages: [] });
    const dialog = await dialogAt("/mtg/sale?sell=7");
    const cardtrader = within(section(dialog, "CardTrader"));
    await userEvent.click(cardtrader.getByRole("button", { name: "List on CardTrader" }));
    const price = cardtrader.getByRole("spinbutton", { name: "Price" });
    expect(price).toHaveValue(null);
    expect(price).not.toBeRequired();
    expect(cardtrader.getByText("Leave empty: priced at the next sync from the market.")).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(api.saveListing).toHaveBeenCalledWith(7, { market: "ct", quantity: "2", price: "", status: "to_publish" });
  });

  it("shows the market price read for each listing; never read is a dash", async () => {
    const at = new Date(Date.now() - 2 * 3600 * 1000).toISOString();
    vi.mocked(api.getListing).mockResolvedValue(detail([
      ct({ market_price: "2.50", market_offers: 4, market_price_at: at }),
      ct({ market: "cm", price: "2.90" }),
    ]));
    const dialog = await dialogAt("/mtg/sale?sell=7");
    const ctPrice = within(within(section(dialog, "CardTrader")).getByRole("group", { name: "Market price" }));
    expect(ctPrice.getByText("€2.50")).toBeInTheDocument();
    expect(ctPrice.getByText("· 4 offers")).toBeInTheDocument();
    const cmPrice = within(within(section(dialog, "Cardmarket")).getByRole("group", { name: "Market price" }));
    expect(cmPrice.getByText("—")).toBeInTheDocument();
    expect(cmPrice.queryByText("no offer")).not.toBeInTheDocument();
  });

  it("a listing read with no offer says so", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail([ct({ market_price: null, market_offers: 0, market_price_at: new Date().toISOString() })]));
    const dialog = await dialogAt("/mtg/sale?sell=7");
    const ctPrice = within(within(section(dialog, "CardTrader")).getByRole("group", { name: "Market price" }));
    expect(ctPrice.getByText("no offer")).toBeInTheDocument();
  });

  it("a published listing saved without a price shows the server's error under Price", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail());
    vi.mocked(api.saveListing).mockRejectedValueOnce(
      new ApiError("Invalid", 400, "invalid", undefined, { price: ["A listing on its market needs a price."] }),
    );
    const dialog = await dialogAt("/mtg/sale?sell=7");
    const cardtrader = section(dialog, "CardTrader");
    const price = within(cardtrader).getByRole("spinbutton", { name: "Price" });
    expect(within(cardtrader).queryByText("Leave empty: priced at the next sync from the market.")).not.toBeInTheDocument();
    await userEvent.clear(price);
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(api.saveListing).toHaveBeenCalledWith(7, { market: "ct", quantity: "2", price: "", status: "published" });
    const field = price.closest("[data-slot=field]") as HTMLElement;
    expect(await within(field).findByText("A listing on its market needs a price.")).toBeInTheDocument();
  });

  it("a foil says so in the description", async () => {
    vi.mocked(api.getListing).mockResolvedValue(
      detail([ct()], { item: { id: 7, name: "Counterspell", set_code: "DMR", condition: "NM", language: "EN", foil: true, quantity: 2 } }),
    );
    const dialog = await dialogAt("/mtg/sale?sell=7");
    expect(within(dialog).getByText("DMR · NM · EN · FOIL · 2 owned")).toBeInTheDocument();
  });

  it("field and other errors stay inside the market's section", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail());
    vi.mocked(api.saveListing)
      .mockRejectedValueOnce(new ApiError("Invalid", 400, "invalid", undefined, { quantity: ["You only own 2 copies."] }))
      .mockRejectedValueOnce(new ApiError("Listing not saved: down", 502, "service_error"));
    const dialog = await dialogAt("/mtg/sale?sell=7");
    const cardtrader = section(dialog, "CardTrader");
    await userEvent.type(within(cardtrader).getByRole("spinbutton", { name: "Quantity" }), "0");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    const quantity = within(cardtrader).getByRole("spinbutton", { name: "Quantity" }).closest("[data-slot=field]")!;
    expect(await within(quantity as HTMLElement).findByText("You only own 2 copies.")).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await within(cardtrader).findByText("Listing not saved: down")).toBeInTheDocument();
    expect(await screen.findByRole("dialog", { name: "Counterspell" })).toBeInTheDocument();
  });

  it("Remove marks the listing; Save removes it, Undo keeps it", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail([ct(), ct({ market: "cm", price: "2.90" })]));
    vi.mocked(api.deleteListing).mockResolvedValue({ messages: [{ level: "success", text: "Listing removed." }] });
    const confirm = vi.spyOn(window, "confirm");
    const dialog = await dialogAt("/mtg/sale?sell=7");
    const cardmarket = within(section(dialog, "Cardmarket"));
    expect(cardmarket.getByRole("spinbutton", { name: "Price" })).toHaveValue(2.9);
    await userEvent.click(cardmarket.getByRole("button", { name: "Remove listing" }));
    expect(api.deleteListing).not.toHaveBeenCalled();
    expect(cardmarket.getByText("Removed from Cardmarket when you save.")).toBeInTheDocument();
    expect(cardmarket.queryByRole("spinbutton")).not.toBeInTheDocument();
    await userEvent.click(cardmarket.getByRole("button", { name: "Undo" }));
    expect(cardmarket.getByRole("spinbutton", { name: "Price" })).toHaveValue(2.9);
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeDisabled();
    await userEvent.click(cardmarket.getByRole("button", { name: "Remove listing" }));
    await userEvent.click(within(dialog).getByRole("button", { name: "Save and remove 1 listing" }));
    expect(confirm).not.toHaveBeenCalled(); // Save is the confirmation
    expect(api.deleteListing).toHaveBeenCalledWith(7, "cm");
    expect(api.saveListing).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByText("Listing removed.")).toBeInTheDocument();
  });

  it("one Save applies every market's change", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail([ct(), ct({ market: "cm", price: "2.90" })]));
    vi.mocked(api.saveListing).mockResolvedValue({ messages: [{ level: "success", text: "Listing saved." }] });
    vi.mocked(api.deleteListing).mockResolvedValue({ messages: [{ level: "success", text: "Listing removed." }] });
    const dialog = await dialogAt("/mtg/sale?sell=7");
    const cardtrader = within(section(dialog, "CardTrader"));
    await userEvent.clear(cardtrader.getByRole("spinbutton", { name: "Price" }));
    await userEvent.type(cardtrader.getByRole("spinbutton", { name: "Price" }), "2.5");
    await userEvent.click(within(section(dialog, "Cardmarket")).getByRole("button", { name: "Remove listing" }));
    await userEvent.click(within(dialog).getByRole("button", { name: "Save and remove 1 listing" }));
    expect(api.deleteListing).toHaveBeenCalledWith(7, "cm");
    expect(api.saveListing).toHaveBeenCalledWith(7, { market: "ct", quantity: "2", price: "2.5", status: "published" });
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByText("Listing saved.")).toBeInTheDocument();
    expect(screen.getByText("Listing removed.")).toBeInTheDocument();
  });

  it("a market that fails keeps the dialog open with its error; the other is saved", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail([ct(), ct({ market: "cm", price: "2.90" })]));
    vi.mocked(api.saveListing).mockImplementation(async (_pk, data) => {
      if (data.market === "ct") throw new ApiError("Listing not saved: down", 502, "service_error");
      return { messages: [{ level: "success", text: "Cardmarket saved." }] };
    });
    const dialog = await dialogAt("/mtg/sale?sell=7");
    for (const market of ["Cardmarket", "CardTrader"] as const) {
      const price = within(section(dialog, market)).getByRole("spinbutton", { name: "Price" });
      await userEvent.clear(price);
      await userEvent.type(price, "4.5");
    }
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await within(section(dialog, "CardTrader")).findByText("Listing not saved: down")).toBeInTheDocument();
    expect(within(section(dialog, "Cardmarket")).queryByText("Listing not saved: down")).not.toBeInTheDocument();
    expect(screen.getByRole("dialog", { name: "Counterspell" })).toBeInTheDocument();
    expect(screen.getByText("Cardmarket saved.")).toBeInTheDocument();
    // Saving again retries only the market still to save.
    vi.mocked(api.saveListing).mockClear();
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    await waitFor(() => expect(api.saveListing).toHaveBeenCalledTimes(1));
    expect(api.saveListing).toHaveBeenCalledWith(7, expect.objectContaining({ market: "ct", price: "4.5" }));
  });

  it("a rejected listing says why", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail([ct({ market: "cm", status: "error", error_message: "Price below the €0.02 minimum." })]));
    const dialog = await dialogAt("/mtg/sale?sell=7");
    const cardmarket = section(dialog, "Cardmarket");
    expect(within(cardmarket).getByRole("alert")).toHaveTextContent("Rejected by Cardmarket: Price below the €0.02 minimum.");
    expect(within(cardmarket).getByText("Error", { selector: "[data-tone]" })).toHaveAttribute("data-tone", "bad");
  });

  it("a listing not found on its market shows why and the closest products", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail([ct({ price: null, status: "to_publish", market_listing_id: "", market_issue: { text: "no certain CardTrader blueprint (none found)", at: "2026-12-09T10:26:26Z", candidates: [
        { name: "Kirk, Commanding Officer - Borderless", expansion: "Star Trek Collectors", number: "355", id: 419873 },
        { name: "Kirk, Commanding Officer", expansion: "Star Trek", number: "243", id: null },
      ] } })]));
    const dialog = await dialogAt("/mtg/sale?sell=7");
    const alert = within(section(dialog, "CardTrader")).getByRole("alert");
    expect(alert).toHaveTextContent("Not found on CardTrader: no certain CardTrader blueprint (none found)");
    expect(alert).toHaveTextContent("Closest on CardTrader:");
    const items = within(alert).getAllByRole("listitem");
    expect(items.map((li) => li.textContent)).toEqual([
      "Kirk, Commanding Officer - Borderless · Star Trek Collectors · #355 · id 419873",
      "Kirk, Commanding Officer · Star Trek · #243",
    ]);
  });

  describe("market product", () => {
    const linked = { product_id: 405356, pending_url: null, url: "https://www.cardtrader.com/en/cards/405356" };

    it("shows the linked product with a link to it on the market", async () => {
      vi.mocked(api.getListing).mockResolvedValue(detail([ct({ market_link: linked })]));
      const dialog = await dialogAt("/mtg/sale?sell=7");
      const product = within(section(dialog, "CardTrader")).getByRole("group", { name: "Market product" });
      expect(product).toHaveTextContent("#405356");
      expect(within(product).getByRole("link", { name: "Open on CardTrader" })).toHaveAttribute("href", linked.url);
    });

    it("says when a pasted URL waits to be read, or when no product is linked yet", async () => {
      const url = "https://www.cardmarket.com/en/Magic/Products/Singles/DCI-Promos/Gilded-Lotus";
      vi.mocked(api.getListing).mockResolvedValue(detail([
        { ...ct(), market: "cm", market_link: { product_id: null, pending_url: url, url: null } },
        ct({ market_link: { product_id: null, pending_url: null, url: null } }),
      ]));
      const dialog = await dialogAt("/mtg/sale?sell=7");
      expect(within(section(dialog, "Cardmarket")).getByRole("group", { name: "Market product" }))
        .toHaveTextContent(`Waiting to be read at the next sync: ${url}`);
      expect(within(section(dialog, "CardTrader")).getByRole("group", { name: "Market product" }))
        .toHaveTextContent("Not linked yet: found at the next sync");
    });

    it("an older server without market_link shows no product row", async () => {
      vi.mocked(api.getListing).mockResolvedValue(detail([ct()]));
      const dialog = await dialogAt("/mtg/sale?sell=7");
      expect(within(section(dialog, "CardTrader")).queryByRole("group", { name: "Market product" })).toBeNull();
    });

    it("Change, then Link sends the pasted URL for that market", async () => {
      vi.mocked(api.getListing).mockResolvedValue(detail([ct({ market_link: linked })]));
      vi.mocked(api.setMarketLink).mockResolvedValue({ market_link: { ...linked, product_id: 419927 } });
      const dialog = await dialogAt("/mtg/sale?sell=7");
      const ctSection = section(dialog, "CardTrader");
      await userEvent.click(within(ctSection).getByRole("button", { name: "Change" }));
      await userEvent.type(within(ctSection).getByLabelText("Product URL"), "https://www.cardtrader.com/it-IT/cards/419927-x");
      await userEvent.click(within(ctSection).getByRole("button", { name: "Link" }));
      expect(api.setMarketLink).toHaveBeenCalledWith(7, "ct", "https://www.cardtrader.com/it-IT/cards/419927-x");
      await waitFor(() => expect(within(ctSection).queryByLabelText("Product URL")).toBeNull());
    });

    it("Clear link sends an empty URL", async () => {
      vi.mocked(api.getListing).mockResolvedValue(detail([ct({ market_link: linked })]));
      vi.mocked(api.setMarketLink).mockResolvedValue({ market_link: { product_id: null, pending_url: null, url: null } });
      const dialog = await dialogAt("/mtg/sale?sell=7");
      const ctSection = section(dialog, "CardTrader");
      await userEvent.click(within(ctSection).getByRole("button", { name: "Change" }));
      await userEvent.click(within(ctSection).getByRole("button", { name: "Clear link" }));
      expect(api.setMarketLink).toHaveBeenCalledWith(7, "ct", "");
    });

    it("a refused URL shows the server's error under the field, and keeps it", async () => {
      vi.mocked(api.getListing).mockResolvedValue(detail([ct({ market_link: linked })]));
      vi.mocked(api.setMarketLink).mockRejectedValue(
        new ApiError("Invalid input.", 400, "invalid", undefined, { url: ["Not a CardTrader card URL."] }));
      const dialog = await dialogAt("/mtg/sale?sell=7");
      const ctSection = section(dialog, "CardTrader");
      await userEvent.click(within(ctSection).getByRole("button", { name: "Change" }));
      await userEvent.type(within(ctSection).getByLabelText("Product URL"), "https://example.com/x");
      await userEvent.click(within(ctSection).getByRole("button", { name: "Link" }));
      expect(await within(ctSection).findByText("Not a CardTrader card URL.")).toBeInTheDocument();
      expect(within(ctSection).getByLabelText("Product URL")).toHaveValue("https://example.com/x");
    });

    it("blocked while on the market: the server's message, the field kept", async () => {
      vi.mocked(api.getListing).mockResolvedValue(detail([ct({ market_link: linked })]));
      const blocked = "Pause or remove the listings on CardTrader and sync first: the market still shows them on the old product.";
      vi.mocked(api.setMarketLink).mockRejectedValue(new ApiError(blocked, 409, "blocked"));
      const dialog = await dialogAt("/mtg/sale?sell=7");
      const ctSection = section(dialog, "CardTrader");
      await userEvent.click(within(ctSection).getByRole("button", { name: "Change" }));
      await userEvent.type(within(ctSection).getByLabelText("Product URL"), "https://www.cardtrader.com/en/cards/419927");
      await userEvent.click(within(ctSection).getByRole("button", { name: "Link" }));
      expect(await within(ctSection).findByText(blocked)).toBeInTheDocument();
      expect(within(ctSection).getByLabelText("Product URL")).toHaveValue("https://www.cardtrader.com/en/cards/419927");
    });

    it("a listing not found on its market opens the field and says where to fix it", async () => {
      vi.mocked(api.getListing).mockResolvedValue(detail([ct({ price: null, status: "to_publish", market_listing_id: "",
        market_link: { product_id: null, pending_url: null, url: null },
        market_issue: { text: "no certain CardTrader blueprint (none found)", at: null, candidates: [] } })]));
      const dialog = await dialogAt("/mtg/sale?sell=7");
      const ctSection = section(dialog, "CardTrader");
      expect(within(ctSection).getByRole("alert")).toHaveTextContent("Paste the right product’s URL in Market product below.");
      expect(within(ctSection).getByLabelText("Product URL")).toBeInTheDocument();
    });
  });

  it("a listing that fails to load says so", async () => {
    vi.mocked(api.getListing).mockRejectedValue(new ApiError("Not found.", 404, "not_found"));
    renderPage("/mtg/sale/?sell=7");
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText("Not found.")).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("Cancel on a directly loaded URL keeps the other params", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail());
    vi.mocked(api.getListings).mockResolvedValue(listings({ status: "published" }));
    const dialog = await dialogAt("/mtg/sale?status=published&sell=7");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Live" })).toHaveAttribute("aria-current", "true");
    // The list asked for stays the Live one ("": every listing, the Set filter's options).
    expect(new Set(vi.mocked(api.getListings).mock.calls.map(([, params]) => params.toString()))).toEqual(new Set(["status=published", ""]));
  });

  it("?sell=abc opens nothing", async () => {
    renderPage("/mtg/sale/?sell=abc");
    expect(await screen.findByRole("heading", { name: "Listings" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(api.getListing).not.toHaveBeenCalled();
  });

  it("an existing listing not yet published says it isn't on the market", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail([ct({ status: "to_publish" })]));
    const dialog = await dialogAt("/mtg/sale?sell=7");
    expect(within(dialog).getByText("Not on CardTrader yet: it goes there at the next sync.")).toBeInTheDocument();
    expect(within(dialog).queryByText(/Changes to a published listing/)).not.toBeInTheDocument();
  });

  it("a sold listing has no note", async () => {
    vi.mocked(api.getListing).mockResolvedValue(detail([ct({ status: "sold" })]));
    const dialog = await dialogAt("/mtg/sale?sell=7");
    expect(within(section(dialog, "CardTrader")).queryByText(/next sync/)).not.toBeInTheDocument();
    expect(within(dialog).getByText("Sold", { selector: "[data-tone]" })).toHaveAttribute("data-tone", "off");
  });
});
