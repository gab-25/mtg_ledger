import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { chooseOption } from "@/test/select";
import type { CollectionRow } from "../api/collection";
import { ApiError } from "../api/client";
import * as api from "../api/repricing";
import type { AdhocPreview } from "../api/repricing";
import { collectionRow } from "../test/fixtures";
import { Providers } from "../test/renderPage";
import RepriceDialog from "./RepriceDialog";

vi.mock("../api/repricing");

const row = (over: Partial<CollectionRow> = {}): CollectionRow => collectionRow({
  image_url: "", image_large_url: "", added_at: "2026-01-01T00:00:00Z", ...over,
});

const ROWS = [
  row({ id: 7, name: "Thoughtseize", listing_price: "11.00", listings: [{ market: "ct", status: "published", price: "11.00" }] }),
  row({ id: 8, name: "Urza’s Saga", quantity: 2, listing_price: "15.90", listings: [{ market: "cm", status: "published", price: "15.90" }] }),
];

const PREVIEW: AdhocPreview = {
  results: [
    { item_id: 7, name: "Thoughtseize", now: { cm: null, ct: "11.00" }, new: { cm: "11.75", ct: "11.75" }, note: "" },
    { item_id: 8, name: "Urza’s Saga", now: { cm: "15.90", ct: null }, new: { cm: "15.90", ct: "15.90" }, note: "held at floor (cost +15%)" },
  ],
};

function open(rows = ROWS, onDone = vi.fn(), close = vi.fn()) {
  render(<Providers path="/mtg/inventory"><RepriceDialog game="mtg" rows={rows} open close={close} onDone={onDone} /></Providers>);
  return screen.findByRole("dialog", { name: rows.length === 1 ? "Reprice 1 listing" : `Reprice ${rows.length} listings` });
}

const lastPreview = () => vi.mocked(api.adhocReprice).mock.lastCall![0];

beforeEach(() => {
  vi.mocked(api.adhocReprice).mockImplementation((async (data: api.AdhocFields) =>
    data.dry_run ? PREVIEW : { messages: [{ level: "success", text: "Repriced 2 items." }], count: 2 }) as typeof api.adhocReprice);
});

describe("RepriceDialog", () => {
  it("previews the new prices with a server dry run: % of market −2% on both markets", async () => {
    const dialog = await open();
    expect(dialog).toHaveTextContent("2 selected · 5 copies · €64.80 at your price");
    expect(within(dialog).getByRole("radio", { name: /% of basis/ })).toBeChecked();
    expect(within(dialog).getByLabelText("Based on")).toHaveTextContent("Market price");
    expect(within(dialog).getByLabelText("Apply to")).toHaveTextContent("Both markets");
    const prices = within(dialog).getByRole("table", { name: "New prices" });
    expect(await within(prices).findByText("Thoughtseize")).toBeInTheDocument();
    expect(api.adhocReprice).toHaveBeenCalledWith({
      ids: [7, 8], mode: "market_pct", value: "-2", basis: "market", markets: ["cm", "ct"], dry_run: true,
    });
    const line = (name: string) => within(prices).getByText(name).closest("tr")!;
    expect(line("Thoughtseize")).toHaveTextContent("€11.00€11.75€11.75");
    expect(line("Urza’s Saga")).toHaveTextContent("€15.90€15.90€15.90held at floor (cost +15%)");
    expect(within(prices).getAllByRole("columnheader").map((h) => h.textContent)).toEqual(["Card", "Now", "CMCardmarket", "CTCardTrader", "Note"]);
    expect(dialog).toHaveTextContent("Prices go live at the next sync of each market.");
    await waitFor(() => expect(within(dialog).getByRole("button", { name: "Apply new prices" })).toBeEnabled());
  });

  it("a fixed change in €, on one market and from another basis, refreshes the preview", async () => {
    const dialog = await open();
    await within(dialog).findByText("Thoughtseize");
    await userEvent.click(within(dialog).getByRole("radio", { name: /Fixed change/ }));
    await chooseOption(within(dialog).getByRole("combobox", { name: "Unit" }), "€");
    await chooseOption(within(dialog).getByLabelText("Based on"), "Current price");
    await chooseOption(within(dialog).getByLabelText("Apply to"), "CardTrader");
    await userEvent.clear(within(dialog).getByLabelText("Change"));
    await userEvent.type(within(dialog).getByLabelText("Change"), "-1");
    await waitFor(() => expect(lastPreview()).toEqual({
      ids: [7, 8], mode: "change", value: "-1", unit: "eur", basis: "current", markets: ["ct"], dry_run: true,
    }));
    const prices = within(dialog).getByRole("table", { name: "New prices" });
    await waitFor(() => expect(within(prices).queryByRole("columnheader", { name: /Cardmarket/ })).toBeNull());
  });

  it("Set price has no basis and asks the price first", async () => {
    const dialog = await open();
    await within(dialog).findByText("Thoughtseize");
    await userEvent.click(within(dialog).getByRole("radio", { name: /Set price/ }));
    expect(within(dialog).queryByLabelText("Based on")).toBeNull();
    expect(within(dialog).getByLabelText("Price (€)")).toHaveValue(null);
    expect(await within(dialog).findByText("Enter a value to see the new prices.")).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Apply new prices" })).toBeDisabled();
    await userEvent.type(within(dialog).getByLabelText("Price (€)"), "9.99");
    await waitFor(() => expect(lastPreview()).toMatchObject({ mode: "set", value: "9.99", dry_run: true }));
  });

  it("applies the previewed prices, then closes", async () => {
    const onDone = vi.fn();
    const close = vi.fn();
    const dialog = await open(ROWS, onDone, close);
    const apply = within(dialog).getByRole("button", { name: "Apply new prices" });
    await waitFor(() => expect(apply).toBeEnabled());
    await userEvent.click(apply);
    expect(api.adhocReprice).toHaveBeenCalledWith({
      ids: [7, 8], mode: "market_pct", value: "-2", basis: "market", markets: ["cm", "ct"], dry_run: false,
    });
    await waitFor(() => expect(onDone).toHaveBeenCalled());
    expect(close).toHaveBeenCalled();
  });

  it("nothing to change: Apply is disabled", async () => {
    vi.mocked(api.adhocReprice).mockResolvedValue({
      results: [{ item_id: 7, name: "Thoughtseize", now: { cm: null, ct: "11.00" }, new: { cm: null, ct: "11.00" }, note: "" }],
    } satisfies AdhocPreview as never);
    const dialog = await open([ROWS[0]]);
    expect(within(dialog).getByLabelText("Apply to")).toHaveTextContent("CardTrader"); // where it is listed
    expect(await within(dialog).findByText("Thoughtseize", { selector: "td" })).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Apply new prices" })).toBeDisabled();
  });

  it("shows the errors of the preview", async () => {
    vi.mocked(api.adhocReprice).mockRejectedValueOnce(
      new ApiError("x", 400, "invalid", undefined, { value: ["A valid number is required."] }),
    );
    const dialog = await open();
    expect(await within(dialog).findByText("A valid number is required.")).toBeInTheDocument();
  });
});
