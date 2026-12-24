import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../api/orders";
import type { OrderDetail } from "../api/orders";
import { mockMe, renderPage } from "../test/renderPage";
import { byLocation, idsParam } from "./PackingSlipsPrint";

vi.mock("../api/account");
vi.mock("../api/orders");
beforeEach(() => mockMe());

const BUSINESS = { shop_name: "Northgate Cards" };

function order(over: Partial<OrderDetail> = {}): OrderDetail {
  return {
    id: 5, code: "1184 2207", market: "cm", market_order_id: "5", packing_number: null, can_ship: true, buyer_username: "jweber", buyer_name: "Jonas Weber",
    via_cardtrader_zero: false, ship_city: "Berlin", ship_country_code: "DE", shipping_method: "Tracked letter", tracked: true, size: 3, sent_at: null,
    paid_at: "2026-11-20T10:00:00Z", total: "199.35", items_total: "194.40", shipping_cost: "4.95", market_fee: "9.72", net: "189.63",
    badge: { label: "Paid", tone: "pending" }, stage: "packed", due: "ok", due_by: null, picked_count: 3, items_count: 3, packed_at: null,
    issue_note: "", state: "paid", state_label: "Paid", address_lines: ["Jonas Weber", "Hauptstr. 5", "10115 Berlin", "Germany"],
    ship_note: "", buyer_email: "", buyer_phone: "", max_shipping_days: null, tracking_code: "", next_id: null,
    items: [
      { id: 1, name: "Lightning Bolt", expansion: "M10", foil: false, condition: "EX", language: "EN", quantity: 1, price: "1.10", item_pk: null, location: "", picked: true },
      { id: 2, name: "Ancient Tomb", expansion: "UMA", foil: true, condition: "NM", language: "EN", quantity: 2, price: "8.90", item_pk: null, location: "B2·03", picked: true },
      { id: 3, name: "Sheoldred", expansion: "DMU", foil: false, condition: "NM", language: "DE", quantity: 1, price: "61.00", item_pk: null, location: "A2·19", picked: true },
    ],
    ...over,
  };
}

describe("PackingSlipsPrint", () => {
  it("prints one slip per order: shop name, buyer, items by location, totals (no invoice)", async () => {
    vi.mocked(api.getSlips).mockResolvedValue({
      business: BUSINESS,
      orders: [order(), order({ id: 6, code: "88410", market: "ct", net: null, items_total: null, shipping_cost: null, market_fee: null, total: "12.00", address_lines: [] })],
    });
    renderPage("/orders/print?ids=5,6,x");
    const [first, second] = await screen.findAllByRole("article");
    expect(api.getSlips).toHaveBeenCalledWith([5, 6]);
    expect(screen.queryByRole("navigation", { name: "Main navigation" })).not.toBeInTheDocument(); // no layout
    expect(screen.getByRole("heading", { level: 1, name: "Packing slips" })).toBeInTheDocument();
    expect(first).toHaveAccessibleName("Packing slip #1184 2207");
    for (const text of ["Northgate Cards", "Cardmarket order #1184 2207", "Paid 20 Nov 2026", "Hauptstr. 5", "Tracked letter · tracked"])
      expect(first).toHaveTextContent(text);
    expect(first).not.toHaveTextContent("Invoice");
    const rows = within(within(first).getByRole("table")).getAllByRole("row").slice(1);
    expect(rows.map((r) => within(r).getAllByRole("cell").map((c) => c.textContent))).toEqual([
      ["A2·19", "1", "SheoldredDMU · NM · DE", "€61.00"],
      ["B2·03", "2", "Ancient TombFoilUMA · NM · EN", "€8.90"],
      ["—", "1", "Lightning BoltM10 · EX · EN", "€1.10"],
    ]);
    expect(within(first).getAllByRole("definition").map((d) => d.parentElement!.textContent)).toEqual(
      ["Items4 copies", "Articles€194.40", "Shipping€4.95", "Total paid€199.35", "Cardmarket fee−€9.72", "Net€189.63"]);
    expect(second).toHaveTextContent("Jonas Weber"); // no address: the buyer
    expect(within(second).getAllByRole("definition").map((d) => d.parentElement!.textContent)).toEqual(["Items4 copies", "Total€12.00"]);

    const print = vi.spyOn(window, "print").mockImplementation(() => {});
    await userEvent.click(screen.getByRole("button", { name: "Print" }));
    expect(print).toHaveBeenCalled();
  });

  it("without ids there is nothing to print", async () => {
    renderPage("/orders/print");
    expect(await screen.findByText("No orders to print.")).toBeInTheDocument();
    expect(api.getSlips).not.toHaveBeenCalled();
  });

  it("ids without a valid one are no orders", async () => {
    renderPage("/orders/print?ids=x");
    expect(await screen.findByText("No orders to print.")).toBeInTheDocument();
    expect(api.getSlips).not.toHaveBeenCalled();
  });

  it("a bad id among good ones is dropped", async () => {
    vi.mocked(api.getSlips).mockResolvedValue({ business: BUSINESS, orders: [order()] } as never);
    renderPage("/orders/print?ids=5,x");
    await screen.findAllByRole("article");
    expect(api.getSlips).toHaveBeenCalledWith([5]);
  });

  it("helpers", () => {
    expect(idsParam("3,a,,4,-1")).toEqual([3, 4]);
    expect(idsParam(null)).toEqual([]);
    expect(byLocation([{ location: "", name: "a" }, { location: "B", name: "z" }, { location: "A", name: "y" }, { location: "A", name: "b" }]).map((i) => i.location + i.name))
      .toEqual(["Ab", "Ay", "Bz", "a"]);
  });
});
