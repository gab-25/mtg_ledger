import { screen, waitFor, within } from "@testing-library/react";
import { chooseOption } from "@/test/select";
import userEvent from "@testing-library/user-event";
import { useShownUrl } from "@/test/location";
import { ApiError } from "../api/client";
import * as api from "../api/collection";
import * as locations from "../api/locations";
import { collectionItem } from "../test/fixtures";
import { mockMe, renderPage } from "../test/renderPage";

vi.mock("../api/account");
vi.mock("../api/collection");
vi.mock("../api/locations");
vi.mock("../api/sale");

const ITEM = collectionItem();

beforeEach(() => {
  mockMe();
  vi.mocked(locations.getLocations).mockResolvedValue({ results: [] });
  vi.mocked(api.getViews).mockResolvedValue({ results: [] });
  vi.mocked(api.getChoices).mockResolvedValue({
    conditions: [["NM", "Near Mint"], ["EX", "Excellent"]],
    languages: [["EN", "English"], ["IT", "Italian"]],
    listing_statuses: [["to_publish", "To publish"]],
  });
  vi.mocked(api.getCollection).mockResolvedValue({
    results: [], count: 0, page: 1, num_pages: 1, stats: { total: 0, unique: 0, for_sale: 0, cost_value: null, below_market: 0, not_listed: 0, stale: 0, value_on_sale: null },
    views: { all: 0, below_market: 0, not_listed: 0, stale: 0, bulk: 0 }, view: "all",
    sets: [], categories: [], filtered: false,
  });
});

/** Shows where the app is. */
function Probe() {
  const { pathname, search } = useShownUrl();
  return <output data-testid="location">{pathname + search}</output>;
}

async function dialogAt(path: string, name = "Thoughtseize") {
  renderPage(path);
  const dialog = await screen.findByRole("dialog", { name });
  await within(dialog).findByRole("button", { name: "Save" });
  return dialog;
}

describe("ItemDialog", () => {
  it("shows the market price read on each market of its listings", async () => {
    const read = new Date(Date.now() - 3 * 3_600_000).toISOString();
    vi.mocked(api.getItem).mockResolvedValue(collectionItem({
      has_listing: true, market_price: "10.00",
      market: [{ market: "cm", price: "10.00", offers: 14, at: read }, { market: "ct", price: null, offers: 0, at: read }],
    }));
    const dialog = await dialogAt("/mtg/inventory?edit=7");
    const market = within(dialog).getByRole("group", { name: "Market price" });
    expect(within(market).getByLabelText("Cardmarket").closest("div")).toHaveTextContent("€10.00· 14 offers· 3 hours ago");
    expect(within(market).getByLabelText("CardTrader").closest("div")).toHaveTextContent("no offer");
  });

  it("a listing never read shows a dash", async () => {
    vi.mocked(api.getItem).mockResolvedValue(collectionItem({ has_listing: true }));
    const dialog = await dialogAt("/mtg/inventory?edit=7");
    expect(within(dialog).getByRole("group", { name: "Market price" })).toHaveTextContent(/^Market price—$/);
  });

  it("copies not on sale have no market price", async () => {
    vi.mocked(api.getItem).mockResolvedValue(collectionItem());
    const dialog = await dialogAt("/mtg/inventory?edit=7");
    expect(within(dialog).queryByRole("group", { name: "Market price" })).toBeNull();
  });

  it("moves to the game of the card when opened under another game", async () => {
    vi.mocked(api.getItem).mockResolvedValue({ ...ITEM, game: "pokemon" });
    renderPage("/mtg/inventory?edit=7", <Probe />);
    await screen.findByRole("dialog", { name: "Thoughtseize" });
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("/pokemon/inventory?edit=7"));
    expect(await screen.findByRole("dialog", { name: "Thoughtseize" })).toBeInTheDocument();
  });

  it("marks a retired printing and humanizes a sealed category", async () => {
    vi.mocked(api.getItem).mockResolvedValue(
      collectionItem({ in_catalog: false, kind: "sealed", category: "booster_box", number: "", set_code: "BLB" }));
    const dialog = await dialogAt("/mtg/inventory?edit=7");
    expect(within(dialog).getByText("Out of catalog")).toBeInTheDocument();
    expect(within(dialog).getByText("BLB · Booster box")).toBeInTheDocument();
  });

  it("shows no retired badge for a printing in the catalog", async () => {
    vi.mocked(api.getItem).mockResolvedValue(ITEM);
    const dialog = await dialogAt("/mtg/inventory?edit=7");
    expect(within(dialog).queryByText("Out of catalog")).toBeNull();
  });

  it("edits only the copies of a card", async () => {
    vi.mocked(api.getItem).mockResolvedValue(ITEM);
    vi.mocked(api.updateItem).mockResolvedValue({ messages: [{ level: "success", text: "Saved Thoughtseize." }] });
    const dialog = await dialogAt("/mtg/inventory?edit=7");
    expect(within(dialog).getByText("2XM #107")).toBeInTheDocument();
    for (const gone of ["Name", "Set", "Collector number", "Type", "Color"]) expect(within(dialog).queryByLabelText(gone)).toBeNull();
    expect(within(dialog).getByLabelText("Quantity")).toHaveValue(3);
    expect(within(dialog).queryByLabelText("Unit price")).toBeNull();
    await chooseOption(within(dialog).getByLabelText("Condition"), "Excellent");
    await userEvent.clear(within(dialog).getByLabelText("Quantity"));
    await userEvent.type(within(dialog).getByLabelText("Quantity"), "4");
    await userEvent.click(within(dialog).getByLabelText("Foil"));
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(api.updateItem).toHaveBeenCalledWith(7, { condition: "EX", language: "EN", foil: true, quantity: "4", cost: "", location: "", lot: "" });
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByText("Saved Thoughtseize.")).toBeInTheDocument();
  });

  it("edits the cost per copy and the location, prefilled from the item", async () => {
    vi.mocked(api.getItem).mockResolvedValue({ ...ITEM, cost: "8.50", location: "A3·12" });
    vi.mocked(api.updateItem).mockResolvedValue({ messages: [] });
    const dialog = await dialogAt("/mtg/inventory?edit=7");
    expect(within(dialog).getByLabelText("Cost")).toHaveValue(8.5);
    expect(within(dialog).getByLabelText("Location")).toHaveValue("A3·12");
    expect(within(dialog).getByLabelText("Location")).toHaveAttribute("maxlength", "40");
    await userEvent.clear(within(dialog).getByLabelText("Cost"));
    await userEvent.clear(within(dialog).getByLabelText("Location"));
    await userEvent.type(within(dialog).getByLabelText("Location"), "B2·03");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(api.updateItem).toHaveBeenCalledWith(7, { condition: "NM", language: "EN", foil: false, quantity: "3", cost: "", location: "B2·03", lot: "" });
  });

  it("edits the purchase lot and offers the known locations with their free slots", async () => {
    vi.mocked(locations.getLocations).mockResolvedValue({
      results: [
        { id: 1, code: "A2·19", capacity: 100, used: 88, free: 12, note: "" },
        { id: null, code: "B1", capacity: null, used: 4, free: null, note: "" },
      ],
    });
    vi.mocked(api.getItem).mockResolvedValue({ ...ITEM, lot: "PL-0412" });
    vi.mocked(api.updateItem).mockResolvedValue({ messages: [] });
    const dialog = await dialogAt("/mtg/inventory?edit=7");
    expect(within(dialog).getByLabelText("Purchase lot")).toHaveValue("PL-0412");
    const input = within(dialog).getByLabelText("Location");
    await userEvent.type(input, "A2·19");
    expect(await within(dialog).findByText("12 free slots")).toBeInTheDocument();
    const options = document.getElementById(input.getAttribute("list")!)!.querySelectorAll("option");
    expect([...options].map((o) => o.value)).toEqual(["A2·19", "B1"]);
    expect(options[0]).toHaveAttribute("label", "12 free slots");
    expect(options[1]).not.toHaveAttribute("label");
    await userEvent.clear(within(dialog).getByLabelText("Purchase lot"));
    await userEvent.type(within(dialog).getByLabelText("Purchase lot"), "PL-0415");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(api.updateItem).toHaveBeenCalledWith(7, expect.objectContaining({ location: "A2·19", lot: "PL-0415" }));
  });

  it("a new cost is sent as typed", async () => {
    vi.mocked(api.getItem).mockResolvedValue(ITEM);
    vi.mocked(api.updateItem).mockResolvedValue({ messages: [] });
    const dialog = await dialogAt("/mtg/inventory?edit=7");
    expect(within(dialog).getByLabelText("Cost")).toHaveValue(null);
    await userEvent.type(within(dialog).getByLabelText("Cost"), "4.5");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(api.updateItem).toHaveBeenCalledWith(7, expect.objectContaining({ cost: "4.5", location: "" }));
  });

  it("edits a product without condition or foil", async () => {
    vi.mocked(api.getItem).mockResolvedValue({
      ...ITEM, name: "Play Booster", set_code: "BLB", kind: "sealed", number: "", category: "booster_box",
    });
    vi.mocked(api.updateItem).mockResolvedValue({ messages: [] });
    const dialog = await dialogAt("/mtg/inventory?edit=7", "Play Booster");
    expect(within(dialog).getByText("BLB · Booster box")).toBeInTheDocument();
    expect(within(dialog).queryByText(/#/)).toBeNull();
    expect(within(dialog).queryByLabelText("Condition")).toBeNull();
    expect(within(dialog).queryByLabelText("Foil")).toBeNull();
    await chooseOption(within(dialog).getByLabelText("Language"), "Italian");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(api.updateItem).toHaveBeenCalledWith(7, { condition: "NM", language: "IT", foil: false, quantity: "3", cost: "", location: "", lot: "" });
  });

  it("shows the number and variant", async () => {
    vi.mocked(api.getItem).mockResolvedValue(collectionItem({ variant: "borderless" }));
    const dialog = await dialogAt("/mtg/inventory?edit=7");
    expect(within(dialog).getByText("2XM #107 · borderless")).toBeInTheDocument();
  });

  it("has no add page", async () => {
    renderPage("/mtg/cards/add/");
    expect(await screen.findByRole("heading", { name: "Not found" })).toBeInTheDocument();
  });

  it("shows validation errors under their fields and other errors inside", async () => {
    vi.mocked(api.getItem).mockResolvedValue(ITEM);
    vi.mocked(api.updateItem)
      .mockRejectedValueOnce(new ApiError("x", 400, "invalid", undefined, { quantity: ["Ensure this value is greater than or equal to 0."] }))
      .mockRejectedValueOnce(new ApiError("Server error.", 500, "error"));
    const dialog = await dialogAt("/mtg/inventory?edit=7");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    const error = await within(dialog).findByText("Ensure this value is greater than or equal to 0.");
    expect(error.closest('[data-slot="field"]')).toContainElement(within(dialog).getByLabelText("Quantity"));
    await userEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    expect(await within(dialog).findByText("Server error.")).toBeInTheDocument();
  });

  it("removes a card after confirming", async () => {
    vi.mocked(api.getItem).mockResolvedValue(ITEM);
    vi.mocked(api.deleteItem).mockResolvedValue({ messages: [{ level: "success", text: "Removed Thoughtseize from the collection." }] });
    const confirm = vi.fn().mockReturnValueOnce(false).mockReturnValueOnce(true);
    vi.stubGlobal("confirm", confirm);
    const dialog = await dialogAt("/mtg/inventory?edit=7");
    await userEvent.click(within(dialog).getByRole("button", { name: "Remove from collection" }));
    expect(confirm).toHaveBeenCalledWith("Remove Thoughtseize from the collection?");
    expect(api.deleteItem).not.toHaveBeenCalled();
    await userEvent.click(within(dialog).getByRole("button", { name: "Remove from collection" }));
    expect(api.deleteItem).toHaveBeenCalledWith(7);
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByText("Removed Thoughtseize from the collection.")).toBeInTheDocument();
  });

  it("another user's card says not found inside the dialog", async () => {
    vi.mocked(api.getItem).mockRejectedValue(new ApiError("Not found.", 404, "not_found"));
    renderPage("/mtg/inventory?edit=99");
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText("Not found.")).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("leads to the listing: Edit listing with one, Sell without, keeping the list's query", async () => {
    vi.mocked(api.getItem).mockResolvedValue({ ...ITEM, has_listing: true });
    const dialog = await dialogAt("/mtg/inventory?q=thought&edit=7");
    expect(within(dialog).getByRole("link", { name: "Edit listing" })).toHaveAttribute("href", "/mtg/inventory?q=thought&sell=7");
  });

  it("Sell replaces the dialog with the listing one", async () => {
    vi.mocked(api.getItem).mockResolvedValue(ITEM);
    renderPage("/mtg/inventory?edit=7", <Probe />);
    const dialog = await screen.findByRole("dialog", { name: "Thoughtseize" });
    await userEvent.click(await within(dialog).findByRole("link", { name: "Sell" }));
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("/mtg/inventory?sell=7"));
  });
});
