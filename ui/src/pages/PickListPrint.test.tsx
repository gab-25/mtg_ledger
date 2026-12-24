import { screen, within } from "@testing-library/react";
import * as api from "../api/orders";
import { mockMe, renderPage } from "../test/renderPage";

vi.mock("../api/account");
vi.mock("../api/orders");
beforeEach(() => mockMe());

describe("PickListPrint", () => {
  it("merges the selected orders' lines by location, with a box to tick and the orders of each line", async () => {
    vi.mocked(api.getPickList).mockResolvedValue({
      orders: [{ id: 5, code: "1184 2207", market: "cm" }, { id: 6, code: "88410", market: "ct" }],
      lines: [
        { location: "A2·19", name: "Sheoldred", expansion: "DMU", condition: "NM", language: "EN", foil: false, quantity: 3, orders: ["1184 2207", "88410"], picked: false },
        { location: "", name: "Lightning Bolt", expansion: "M10", condition: "EX", language: "EN", foil: true, quantity: 1, orders: ["88410"], picked: true },
      ],
    });
    renderPage("/orders/pick-list?ids=5,6");
    const table = await screen.findByRole("table");
    expect(api.getPickList).toHaveBeenCalledWith([5, 6]);
    expect(screen.queryByRole("navigation", { name: "Main navigation" })).not.toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 1, name: "Combined pick list" })).toBeInTheDocument();
    expect(screen.getAllByText(/2 orders · 2 lines · 4 copies/).length).toBeGreaterThan(0);
    const orders = screen.getByRole("list", { name: "Orders" });
    expect(within(orders).getAllByRole("listitem").map((li) => li.textContent)).toEqual(["CM#1184 2207", "CT#88410"]);
    expect(within(table).getAllByRole("columnheader").map((th) => th.textContent)).toEqual(["Picked", "Location", "Qty", "Item", "Orders"]);
    const [, first, second] = within(table).getAllByRole("row");
    expect(within(first).getAllByRole("cell").map((c) => c.textContent)).toEqual(["", "A2·19", "3", "SheoldredDMU · NM · EN", "#1184 2207, #88410"]);
    expect(within(first).getByRole("img", { name: "Not picked" })).toBeInTheDocument();
    expect(within(second).getAllByRole("cell").map((c) => c.textContent)).toEqual(["✓", "—", "1", "Lightning BoltFoilM10 · EX · EN", "#88410"]);
    expect(within(second).getByRole("img", { name: "Picked" })).toBeInTheDocument();
    expect(document.title).toBe("Pick list · CardLedger");
  });

  it("without ids there is nothing to pick", async () => {
    renderPage("/orders/pick-list");
    expect(await screen.findByText("No orders to pick.")).toBeInTheDocument();
  });

  it("ids without a valid one are no orders", async () => {
    renderPage("/orders/pick-list?ids=x");
    expect(await screen.findByText("No orders to pick.")).toBeInTheDocument();
    expect(api.getPickList).not.toHaveBeenCalled();
  });

  it("a bad id among good ones is dropped", async () => {
    vi.mocked(api.getPickList).mockResolvedValue({ orders: [{ id: 5, code: "1", market: "cm" }], lines: [] });
    renderPage("/orders/pick-list?ids=5,x");
    await screen.findByText("Pick list");
    expect(api.getPickList).toHaveBeenCalledWith([5]);
  });
});
