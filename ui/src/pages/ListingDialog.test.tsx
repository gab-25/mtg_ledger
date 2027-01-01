import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ApiError } from "../api/client";
import * as collection from "../api/collection";
import * as api from "../api/sale";
import type { Listing, Listings, SaleRow } from "../api/sale";
import { collectionItem } from "../test/fixtures";
import { mockMe, renderPage } from "../test/renderPage";

vi.mock("../api/account");
vi.mock("../api/collection");
vi.mock("../api/sale");

const STATUSES: [string, string][] = [
  ["published", "Published"], ["to_publish", "To publish"], ["paused", "Paused"], ["error", "Error"], ["sold", "Sold"],
];

function sale(over: Partial<SaleRow> = {}): SaleRow {
  return {
    item_id: 7, name: "Counterspell", set_code: "DMR", condition: "NM", language: "EN", foil: false, quantity: 2,
    price: "3.00", status: "published", error_message: "", listed_at: null, badge: { label: "Published", tone: "ok" },
    market_price: null, market_offers: null, market_price_at: null, vs_market: null, ...over,
  };
}

const STATS = { active: 1, value: "6.00", sold_month: 0, to_publish: 0, paused: 0, error: 0, below_market: 0 };

function listings(over: Partial<Listings> = {}): Listings {
  return { stats: STATS, status: "", below_market: false, results: [sale()], ...over };
}

const LINK = { product_id: null, source: null, url: null };

const listing = (over: Partial<Listing> = {}): Listing => ({
  quantity: 2, price: "3.00", status: "published", error_message: "", listed_at: null, market_listing_id: "991",
  market_price: null, market_offers: null, market_price_at: null, market_link: LINK, ...over,
});

const item = (over: Partial<collection.Item> = {}) =>
  collectionItem({ id: 7, name: "Counterspell", set_code: "DMR", condition: "NM", language: "EN", quantity: 2, has_listing: true, ...over });

/** The item's listing, or none: the API answers 404. */
function serve(l: Listing | null, over: Partial<collection.Item> = {}) {
  vi.mocked(collection.getItem).mockResolvedValue(item(over));
  if (l) vi.mocked(api.getListing).mockResolvedValue(l);
  else vi.mocked(api.getListing).mockRejectedValue(new ApiError("Not found.", 404, "not_found"));
}

beforeEach(() => {
  mockMe();
  vi.mocked(collection.getChoices).mockResolvedValue({ conditions: [], languages: [], listing_statuses: STATUSES });
  vi.mocked(api.getListings).mockResolvedValue(listings());
});

async function dialogAt(path: string) {
  renderPage(path);
  const dialog = await screen.findByRole("dialog", { name: "Counterspell" });
  await within(dialog).findByRole("region", { name: "Listing" });
  return dialog;
}

const section = (dialog: HTMLElement) => within(dialog).getByRole("region", { name: "Listing" });

describe("ListingDialog", () => {
  it("opens from Edit: one listing section, no market; saves the listing", async () => {
    serve(listing());
    vi.mocked(api.saveListing).mockResolvedValue({ messages: [{ level: "success", text: "Listing for Counterspell saved." }] });
    renderPage("/sale/");
    const link = await screen.findByRole("link", { name: "Edit Counterspell" });
    expect(link).toHaveAttribute("href", "/sale?sell=7");
    await userEvent.click(link);
    const dialog = await screen.findByRole("dialog", { name: "Counterspell" });
    expect(within(dialog).getByText("DMR · NM · EN · 2 owned")).toBeInTheDocument();
    const form = within(await within(dialog).findByRole("region", { name: "Listing" }));
    expect(within(dialog).getAllByRole("region")).toHaveLength(1);
    expect(within(dialog).queryByText(/Cardmarket/)).not.toBeInTheDocument();
    expect(form.getByRole("spinbutton", { name: "Quantity" })).toHaveValue(2);
    expect(form.getByRole("spinbutton", { name: "Price" })).toHaveValue(3);
    expect(form.getByRole("combobox", { name: "Status" })).toHaveTextContent("Published");
    expect(form.getByText(/Changes to a published listing are queued/)).toBeInTheDocument();
    expect(form.getByText("Published", { selector: "[data-tone]" })).toHaveAttribute("data-tone", "ok");
    const save = within(dialog).getByRole("button", { name: "Save" });
    expect(save).toBeDisabled(); // nothing changed yet
    await userEvent.clear(form.getByRole("spinbutton", { name: "Price" }));
    await userEvent.type(form.getByRole("spinbutton", { name: "Price" }), "3.5");
    await userEvent.click(save);
    expect(api.saveListing).toHaveBeenCalledTimes(1);
    expect(api.saveListing).toHaveBeenCalledWith(7, { quantity: "2", price: "3.5", status: "published" });
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByText("Listing for Counterspell saved.")).toBeInTheDocument();
  });

  it("not for sale: offers to list, with the copies owned and no price; Don\u2019t list goes back", async () => {
    serve(null);
    vi.mocked(api.saveListing).mockResolvedValue({ messages: [] });
    const dialog = await dialogAt("/sale?sell=7");
    const form = within(section(dialog));
    expect(form.getByText("Not for sale.")).toBeInTheDocument();
    expect(within(dialog).queryByText(/trend/i)).not.toBeInTheDocument();
    expect(form.queryByRole("button", { name: "Remove listing" })).not.toBeInTheDocument();
    await userEvent.click(form.getByRole("button", { name: "List for sale" }));
    expect(form.getByRole("spinbutton", { name: "Quantity" })).toHaveValue(2);
    expect(form.getByText("The listing is queued as “To publish”: it goes to CardTrader at the next sync.")).toBeInTheDocument();
    expect(form.queryByRole("button", { name: "Remove listing" })).not.toBeInTheDocument();
    await userEvent.click(form.getByRole("button", { name: "Don\u2019t list" }));
    expect(form.queryByRole("spinbutton")).not.toBeInTheDocument();
    await userEvent.click(form.getByRole("button", { name: "List for sale" }));
    const price = form.getByRole("spinbutton", { name: "Price" });
    expect(price).toHaveValue(null);
    expect(price).not.toBeRequired();
    expect(form.getByText("Leave empty: priced at the next sync from the market.")).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(api.saveListing).toHaveBeenCalledTimes(1);
    expect(api.saveListing).toHaveBeenCalledWith(7, { quantity: "2", price: "", status: "to_publish" });
  });

  it("shows the market price read for the listing; never read is a dash", async () => {
    const at = new Date(Date.now() - 2 * 3600 * 1000).toISOString();
    serve(listing({ market_price: "2.50", market_offers: 4, market_price_at: at }));
    const dialog = await dialogAt("/sale?sell=7");
    const price = within(within(section(dialog)).getByRole("group", { name: "Market price" }));
    expect(price.getByText("€2.50")).toBeInTheDocument();
    expect(price.getByText("· 4 offers")).toBeInTheDocument();
  });

  it("a listing never read shows a dash", async () => {
    serve(listing());
    const dialog = await dialogAt("/sale?sell=7");
    const price = within(within(section(dialog)).getByRole("group", { name: "Market price" }));
    expect(price.getByText("—")).toBeInTheDocument();
    expect(price.queryByText("no offer")).not.toBeInTheDocument();
  });

  it("a listing read with no offer says so", async () => {
    serve(listing({ market_price: null, market_offers: 0, market_price_at: new Date().toISOString() }));
    const dialog = await dialogAt("/sale?sell=7");
    expect(within(within(section(dialog)).getByRole("group", { name: "Market price" })).getByText("no offer")).toBeInTheDocument();
  });

  it("a published listing saved without a price shows the server's error under Price", async () => {
    serve(listing());
    vi.mocked(api.saveListing).mockRejectedValueOnce(
      new ApiError("Invalid", 400, "invalid", undefined, { price: ["A listing on its market needs a price."] }),
    );
    const dialog = await dialogAt("/sale?sell=7");
    const form = section(dialog);
    const price = within(form).getByRole("spinbutton", { name: "Price" });
    expect(within(form).queryByText("Leave empty: priced at the next sync from the market.")).not.toBeInTheDocument();
    await userEvent.clear(price);
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(api.saveListing).toHaveBeenCalledWith(7, { quantity: "2", price: "", status: "published" });
    const field = price.closest("[data-slot=field]") as HTMLElement;
    expect(await within(field).findByText("A listing on its market needs a price.")).toBeInTheDocument();
  });

  it("a foil says so in the description", async () => {
    serve(listing(), { foil: true });
    const dialog = await dialogAt("/sale?sell=7");
    expect(within(dialog).getByText("DMR · NM · EN · FOIL · 2 owned")).toBeInTheDocument();
  });

  it("field and other errors stay inside the section", async () => {
    serve(listing());
    vi.mocked(api.saveListing)
      .mockRejectedValueOnce(new ApiError("Invalid", 400, "invalid", undefined, { quantity: ["You only own 2 copies."] }))
      .mockRejectedValueOnce(new ApiError("Listing not saved: down", 502, "service_error"));
    const dialog = await dialogAt("/sale?sell=7");
    const form = section(dialog);
    await userEvent.type(within(form).getByRole("spinbutton", { name: "Quantity" }), "0");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    const quantity = within(form).getByRole("spinbutton", { name: "Quantity" }).closest("[data-slot=field]")!;
    expect(await within(quantity as HTMLElement).findByText("You only own 2 copies.")).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await within(form).findByText("Listing not saved: down")).toBeInTheDocument();
    expect(await screen.findByRole("dialog", { name: "Counterspell" })).toBeInTheDocument();
  });

  it("Remove marks the listing; Save removes it, Undo keeps it", async () => {
    serve(listing());
    vi.mocked(api.deleteListing).mockResolvedValue({ messages: [{ level: "success", text: "Listing removed." }] });
    const confirm = vi.spyOn(window, "confirm");
    const dialog = await dialogAt("/sale?sell=7");
    const form = within(section(dialog));
    await userEvent.click(form.getByRole("button", { name: "Remove listing" }));
    expect(api.deleteListing).not.toHaveBeenCalled();
    expect(form.getByText("Removed from CardTrader when you save.")).toBeInTheDocument();
    expect(form.queryByRole("spinbutton")).not.toBeInTheDocument();
    await userEvent.click(form.getByRole("button", { name: "Undo" }));
    expect(form.getByRole("spinbutton", { name: "Price" })).toHaveValue(3);
    expect(within(dialog).getByRole("button", { name: "Save" })).toBeDisabled();
    await userEvent.click(form.getByRole("button", { name: "Remove listing" }));
    await userEvent.click(within(dialog).getByRole("button", { name: "Save and remove listing" }));
    expect(confirm).not.toHaveBeenCalled(); // Save is the confirmation
    expect(api.deleteListing).toHaveBeenCalledWith(7);
    expect(api.saveListing).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByText("Listing removed.")).toBeInTheDocument();
  });

  it("a rejected listing says why", async () => {
    serve(listing({ status: "error", error_message: "Price below the €0.02 minimum." }));
    const dialog = await dialogAt("/sale?sell=7");
    const form = section(dialog);
    expect(within(form).getByRole("alert")).toHaveTextContent("Rejected by CardTrader: Price below the €0.02 minimum.");
    expect(within(form).getByText("Error", { selector: "[data-tone]" })).toHaveAttribute("data-tone", "bad");
  });

  it("a listing not found on the market shows why and the closest products", async () => {
    serve(listing({ price: null, status: "to_publish", market_listing_id: "", market_issue: { text: "no certain CardTrader blueprint (none found)", at: "2026-12-09T10:26:26Z", candidates: [
      { name: "Kirk, Commanding Officer - Borderless", expansion: "Star Trek Collectors", number: "355", id: 419873 },
      { name: "Kirk, Commanding Officer", expansion: "Star Trek", number: "243", id: null },
    ] } }));
    const dialog = await dialogAt("/sale?sell=7");
    const alert = within(section(dialog)).getByRole("alert");
    expect(alert).toHaveTextContent("Not found on CardTrader: no certain CardTrader blueprint (none found)");
    expect(alert).toHaveTextContent("Closest on CardTrader:");
    const items = within(alert).getAllByRole("listitem");
    expect(items.map((li) => li.textContent)).toEqual([
      "Kirk, Commanding Officer - Borderless · Star Trek Collectors · #355 · id 419873",
      "Kirk, Commanding Officer · Star Trek · #243",
    ]);
  });

  describe("market product", () => {
    it("shows the linked product with a link to it on CardTrader", async () => {
      const url = "https://www.cardtrader.com/en/cards/405356";
      serve(listing({ market_link: { product_id: 405356, source: "catalog", url } }));
      const dialog = await dialogAt("/sale?sell=7");
      const product = within(section(dialog)).getByRole("group", { name: "Market product" });
      expect(product).toHaveTextContent("#405356");
      expect(within(product).getByRole("link", { name: "Open on CardTrader" })).toHaveAttribute("href", url);
      expect(within(product).queryByRole("button")).toBeNull();
    });

    it("says when no product is linked yet", async () => {
      serve(listing());
      const dialog = await dialogAt("/sale?sell=7");
      expect(within(section(dialog)).getByRole("group", { name: "Market product" }))
        .toHaveTextContent("Not linked yet: found at the next sync");
    });
  });

  it("a listing that fails to load says so", async () => {
    vi.mocked(collection.getItem).mockResolvedValue(item());
    vi.mocked(api.getListing).mockRejectedValue(new ApiError("Server error.", 500, "error"));
    renderPage("/sale/?sell=7");
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText("Server error.")).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("Cancel on a directly loaded URL keeps the other params", async () => {
    serve(listing());
    vi.mocked(api.getListings).mockResolvedValue(listings({ status: "published" }));
    const dialog = await dialogAt("/sale?status=published&sell=7");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Live" })).toHaveAttribute("aria-current", "true");
    // The list asked for stays the Live one ("": every listing, the Set filter's options).
    expect(new Set(vi.mocked(api.getListings).mock.calls.map(([params]) => params.toString()))).toEqual(new Set(["status=published", ""]));
  });

  it("?sell=abc opens nothing", async () => {
    renderPage("/sale/?sell=abc");
    expect(await screen.findByRole("heading", { name: "Listings" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(api.getListing).not.toHaveBeenCalled();
  });

  it("an existing listing not yet published says it isn't on CardTrader", async () => {
    serve(listing({ status: "to_publish" }));
    const dialog = await dialogAt("/sale?sell=7");
    expect(within(dialog).getByText("Not on CardTrader yet: it goes there at the next sync.")).toBeInTheDocument();
    expect(within(dialog).queryByText(/Changes to a published listing/)).not.toBeInTheDocument();
  });

  it("a sold listing has no note", async () => {
    serve(listing({ status: "sold" }));
    const dialog = await dialogAt("/sale?sell=7");
    expect(within(section(dialog)).queryByText(/Not on CardTrader yet|Changes to a published|queued/)).not.toBeInTheDocument();
    expect(within(dialog).getByText("Sold", { selector: "[data-tone]" })).toHaveAttribute("data-tone", "off");
  });
});
