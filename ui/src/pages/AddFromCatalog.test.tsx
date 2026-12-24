import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { chooseOption } from "@/test/select";
import type { Printing } from "../api/catalog";
import { ApiError } from "../api/client";
import * as api from "../api/collection";
import * as locations from "../api/locations";
import * as repricing from "../api/repricing";
import { catalogPrinting } from "../test/fixtures";
import { Providers } from "../test/renderPage";
import AddFromCatalog from "./AddFromCatalog";

vi.mock("../api/collection");
vi.mock("../api/repricing");
vi.mock("../api/locations");

const UGIN = catalogPrinting({ sold_30d: null });
const BOOSTER = catalogPrinting({
  id: "mtg:sealed:blb-play-booster", kind: "sealed", name: "Bloomburrow Play Booster", image_url: "",
  expansion_code: "blb", expansion_name: "Bloomburrow", number: "", category: "booster_box", rarity: "", finishes: [],
});

const ADDED = { messages: [{ level: "success" as const, text: "Added 2× Ugin, the Spirit Dragon." }], id: 42 };

beforeEach(() => {
  vi.mocked(api.getChoices).mockResolvedValue({
    conditions: [["NM", "Near Mint"], ["EX", "Excellent"]],
    languages: [["EN", "English"], ["IT", "Italian"]],
    listing_statuses: [],
  });
  vi.mocked(api.addToCollection).mockResolvedValue(ADDED);
  vi.mocked(locations.getLocations).mockResolvedValue({ results: [] });
  vi.mocked(locations.suggestLocation).mockResolvedValue({ code: null });
  vi.mocked(repricing.getQuote).mockResolvedValue({
    markets: [
      { market: "cm", price: "19.60", rule: "Market −2%", floor_rule: null, note: "" },
      { market: "ct", price: "1.20", rule: "Bulk", floor_rule: "Min 1", note: "Raised to the floor of Min 1." },
    ],
  });
});

/** The text of a market's "List for sale" choice. */
const listChoice = (dialog: HTMLElement, market: string) =>
  within(dialog).getByRole("checkbox", { name: `List on ${market}` }).closest("label")!;

async function open(printing: Printing = UGIN, onAdded = vi.fn()) {
  render(<Providers path="/mtg/catalog"><AddFromCatalog printing={printing} onAdded={onAdded} /></Providers>);
  await userEvent.click(screen.getByRole("button", { name: "Add" }));
  return screen.findByRole("dialog", { name: "Add stock" });
}

describe("AddFromCatalog", () => {
  it("shows the card with its set and rarity, no price, and adds the copies", async () => {
    const onAdded = vi.fn();
    const dialog = await open(UGIN, onAdded);
    expect(dialog).toHaveTextContent("Ugin, the Spirit Dragon");
    expect(within(dialog).getByText("Core Set 2021 · M21 #1 · Mythic")).toBeInTheDocument();
    expect(dialog).not.toHaveTextContent(/trend/i);
    expect(within(dialog).getByLabelText("Condition")).toHaveTextContent("Near Mint");
    expect(within(dialog).getByLabelText("Language")).toHaveTextContent("English");
    expect(within(dialog).getByLabelText("Finish")).toHaveTextContent("Normal");
    expect(within(dialog).getByLabelText("Copies")).toHaveValue(1);
    await chooseOption(within(dialog).getByLabelText("Condition"), "Excellent");
    await chooseOption(within(dialog).getByLabelText("Language"), "Italian");
    await chooseOption(within(dialog).getByLabelText("Finish"), "Foil");
    expect(dialog).not.toHaveTextContent(/trend/i);
    await userEvent.clear(within(dialog).getByLabelText("Copies"));
    await userEvent.type(within(dialog).getByLabelText("Copies"), "2");
    await userEvent.click(within(dialog).getByRole("button", { name: "Add 2 copies" }));
    expect(api.addToCollection).toHaveBeenCalledWith({ printing: "mtg:m21:1", condition: "EX", language: "IT", foil: true, quantity: "2" });
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(onAdded).toHaveBeenCalled();
  });

  it("sends the cost and location with the copies", async () => {
    const dialog = await open();
    await userEvent.type(within(dialog).getByLabelText("Cost per copy"), "12.5");
    await userEvent.type(within(dialog).getByLabelText("Location"), " A2·19 ");
    await userEvent.click(within(dialog).getByRole("button", { name: "Add 1 copy" }));
    expect(api.addToCollection).toHaveBeenCalledWith({
      printing: "mtg:m21:1", condition: "NM", language: "EN", foil: false, quantity: "1", cost: "12.5", location: "A2·19",
    });
    expect(api.updateItem).not.toHaveBeenCalled();
  });

  it("prefills the suggested location with its free slots and sends the purchase lot", async () => {
    vi.mocked(locations.getLocations).mockResolvedValue({
      results: [
        { id: 1, code: "A2·19", capacity: 100, used: 88, free: 12, note: "" },
        { id: 2, code: "B3", capacity: 50, used: 50, free: 0, note: "" },
      ],
    });
    vi.mocked(locations.suggestLocation).mockResolvedValue({ code: "A2·19" });
    const dialog = await open();
    const input = within(dialog).getByLabelText("Location");
    await waitFor(() => expect(input).toHaveValue("A2·19"));
    expect(locations.suggestLocation).toHaveBeenCalledWith(1);
    expect(await within(dialog).findByText("· 12 free slots")).toBeInTheDocument();
    await userEvent.clear(input);
    await userEvent.type(input, "B3");
    expect(within(dialog).getByText("· full")).toHaveAttribute("data-tone", "warn");
    await userEvent.type(within(dialog).getByLabelText("Purchase lot"), "PL-0415");
    await userEvent.click(within(dialog).getByRole("button", { name: "Add 1 copy" }));
    expect(api.addToCollection).toHaveBeenCalledWith({
      printing: "mtg:m21:1", condition: "NM", language: "EN", foil: false, quantity: "1", location: "B3", lot: "PL-0415",
    });
  });

  it("asks a suggestion for the number of copies", async () => {
    vi.mocked(locations.suggestLocation).mockImplementation(async (n) => ({ code: n > 5 ? "C1" : "A1" }));
    const dialog = await open();
    await waitFor(() => expect(within(dialog).getByLabelText("Location")).toHaveValue("A1"));
    await userEvent.clear(within(dialog).getByLabelText("Copies"));
    await userEvent.type(within(dialog).getByLabelText("Copies"), "8");
    await waitFor(() => expect(within(dialog).getByLabelText("Location")).toHaveValue("C1"));
    expect(locations.suggestLocation).toHaveBeenLastCalledWith(8);
  });

  it("List for sale shows the price the rules quote on each market and lists the copies there", async () => {
    const dialog = await open();
    await waitFor(() => expect(listChoice(dialog, "Cardmarket")).toHaveTextContent(/Price €19\.60 · Market −2%$/));
    expect(listChoice(dialog, "CardTrader"))
      .toHaveTextContent("Price €1.20 · Bulk · floor: Min 1 · Raised to the floor of Min 1.");
    expect(repricing.getQuote).toHaveBeenCalledWith({ printing: "mtg:m21:1", condition: "NM", language: "EN", foil: false });
    expect(within(dialog).getByRole("checkbox", { name: "List on Cardmarket" })).not.toBeChecked();
    expect(dialog).toHaveTextContent("Copies matching a stack you have join it.");

    // The quote follows the form (debounced), cost included.
    await chooseOption(within(dialog).getByLabelText("Finish"), "Foil");
    await userEvent.type(within(dialog).getByLabelText("Cost per copy"), "18");
    await waitFor(() => expect(repricing.getQuote).toHaveBeenLastCalledWith({
      printing: "mtg:m21:1", condition: "NM", language: "EN", foil: true, cost: "18",
    }));

    await userEvent.click(within(dialog).getByRole("checkbox", { name: "List on Cardmarket" }));
    expect(dialog).toHaveTextContent("Saved to stock and listed on 1 market at the next sync.");
    await userEvent.click(within(dialog).getByRole("checkbox", { name: "List on CardTrader" }));
    expect(dialog).toHaveTextContent("Saved to stock and listed on 2 markets at the next sync.");
    await userEvent.click(within(dialog).getByRole("button", { name: "Add 1 copy" }));
    expect(api.addToCollection).toHaveBeenCalledWith({
      printing: "mtg:m21:1", condition: "NM", language: "EN", foil: true, quantity: "1", cost: "18", list_on: ["cm", "ct"],
    });
  });

  it("a quote without a price says the listing is priced at the next sync", async () => {
    vi.mocked(repricing.getQuote).mockResolvedValue({ markets: [
      { market: "cm", price: null, rule: null, floor_rule: null,
        note: "No rule sets a price: it will be priced at the next sync from the market." },
      { market: "ct", price: "1.20", rule: "Bulk", floor_rule: null, note: "" },
    ] });
    const dialog = await open();
    await waitFor(() => expect(listChoice(dialog, "Cardmarket")).toHaveTextContent("priced at the next sync"));
    expect(listChoice(dialog, "Cardmarket")).not.toHaveTextContent(/Price —|€/);
    expect(listChoice(dialog, "CardTrader")).toHaveTextContent(/Price €1\.20 · Bulk$/);
    expect(listChoice(dialog, "CardTrader")).not.toHaveTextContent("next sync");
  });

  it("estimates no stock value: only the cost of the copies", async () => {
    const dialog = await open();
    await userEvent.clear(within(dialog).getByLabelText("Copies"));
    await userEvent.type(within(dialog).getByLabelText("Copies"), "2");
    expect(within(dialog).queryByRole("status", { name: "Summary" })).not.toBeInTheDocument();
    await userEvent.type(within(dialog).getByLabelText("Cost per copy"), "16");
    const summary = within(dialog).getByRole("status", { name: "Summary" });
    expect(summary).toHaveTextContent(/^Cost €32\.00$/);
    expect(dialog).not.toHaveTextContent(/Stock value|Margin/);
  });

  it("Add another keeps the dialog open with the form restarted", async () => {
    const dialog = await open();
    await chooseOption(within(dialog).getByLabelText("Language"), "Italian");
    await userEvent.click(within(dialog).getByRole("button", { name: "Add another" }));
    await waitFor(() => expect(api.addToCollection).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(within(dialog).getByLabelText("Language")).toHaveTextContent("English"));
    expect(screen.getByRole("dialog", { name: "Add stock" })).toBeInTheDocument();
  });

  it("a sealed printing has no condition nor finish", async () => {
    const dialog = await open(BOOSTER);
    expect(within(dialog).queryByLabelText("Condition")).toBeNull();
    expect(within(dialog).queryByLabelText("Finish")).toBeNull();
    expect(within(dialog).getByLabelText("Language")).toBeInTheDocument();
    expect(within(dialog).getByText("Bloomburrow · BLB")).toBeInTheDocument();
    expect(dialog).not.toHaveTextContent("#");
    await userEvent.click(within(dialog).getByRole("button", { name: "Add 1 copy" }));
    expect(api.addToCollection).toHaveBeenCalledWith({ printing: "mtg:sealed:blb-play-booster", language: "EN", quantity: "1" });
    expect(repricing.getQuote).toHaveBeenCalledWith({ printing: "mtg:sealed:blb-play-booster", language: "EN" });
  });

  it("shows the variant next to the number", async () => {
    const dialog = await open({ ...UGIN, variant: "borderless" });
    expect(dialog).toHaveTextContent("Core Set 2021 · M21 #1 · borderless · Mythic");
  });

  it("shows an unknown printing error", async () => {
    vi.mocked(api.addToCollection).mockRejectedValueOnce(
      new ApiError("x", 400, "invalid", undefined, { printing: ["Unknown catalog printing."] }));
    const dialog = await open();
    await userEvent.click(within(dialog).getByRole("button", { name: "Add 1 copy" }));
    expect(await within(dialog).findByText("Unknown catalog printing.")).toBeInTheDocument();
  });

  it("shows field and other errors inside the dialog", async () => {
    vi.mocked(api.addToCollection).mockRejectedValueOnce(
      new ApiError("x", 400, "invalid", undefined, { quantity: ["Ensure this value is greater than or equal to 1."] }),
    ).mockRejectedValueOnce(new ApiError("CardTrader is unreachable.", 502, "error"));
    const dialog = await open();
    await userEvent.click(within(dialog).getByRole("button", { name: "Add 1 copy" }));
    expect(await within(dialog).findByText("Ensure this value is greater than or equal to 1.")).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: "Add 1 copy" }));
    expect(await within(dialog).findByText("CardTrader is unreachable.")).toBeInTheDocument();
  });
});
