import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../api/orders";
import type { OrderDetail } from "../api/orders";
import { orderStatus } from "./OrderDetailPage";
import { mockMe, renderPage } from "../test/renderPage";
import { useExtension } from "../extension";

vi.mock("../api/account");
vi.mock("../api/orders");
vi.mock("../extension");

const ship = vi.fn();
function mockExtension(over: Partial<ReturnType<typeof useExtension>> = {}) {
  vi.mocked(useExtension).mockReturnValue({
    available: false, checking: false, paired: false, version: null, ship, ...over,
  });
}

function detail(over: Partial<OrderDetail> = {}): OrderDetail {
  return {
    id: 5, code: "c5", market: "ct", market_order_id: "ct-555", packing_number: 3, can_ship: true, buyer_username: "ada", buyer_name: "", via_cardtrader_zero: false,
    ship_city: "Torino", ship_country_code: "IT", shipping_method: "Letter", tracked: false, size: 2, sent_at: null,
    paid_at: "2026-11-09T09:05:00Z", total: "12.34", items_total: null, shipping_cost: null, market_fee: null, net: null, badge: { label: "To ship", tone: "pending" },
    stage: "to_pack", due: "ok", due_by: "2026-11-11", picked_count: 0, items_count: 2, packed_at: null, issue_note: "", next_id: null,
    state: "paid", state_label: "To ship", address_lines: ["Ada", "Via Po 1", "10100 Torino TO", "Italy"],
    ship_note: "", buyer_email: "ada@example.com", buyer_phone: "", max_shipping_days: 5, tracking_code: "",
    items: [
      { id: 1, name: "Sheoldred", expansion: "Dominaria United", foil: true, condition: "NM", language: "EN", quantity: 1, price: "12.34", item_pk: 9, location: "B2·03", picked: false },
      { id: 2, name: "Unknown", expansion: "", foil: false, condition: "", language: "", quantity: 1, price: null, item_pk: null, location: "", picked: false },
    ],
    ...over,
  };
}


beforeEach(() => {
  mockMe();
  mockExtension();
  vi.mocked(api.setPicked).mockResolvedValue({ picked_count: 1, items_count: 2, stage: "picking" });
  vi.mocked(api.packOrder).mockResolvedValue({ messages: [{ level: "success", text: "Order #c5 packed." }], next_id: null });
  vi.mocked(api.unpackOrder).mockResolvedValue({ messages: [{ level: "success", text: "Order #c5 unpacked." }] });
  vi.mocked(api.reportIssue).mockResolvedValue({ messages: [{ level: "success", text: "Problem noted." }] });
  vi.mocked(api.getOrders).mockResolvedValue({
    tab: "to_pack", market: "", stats: { to_ship: 0, items_to_ship: 0, shipped_month: 0, revenue_month: "0", shipped_today: 0 }, tabs: [],
    orders_synced_at: null, results: [],
  });
});

describe("OrderDetailPage", () => {
  it("shows the order panel, pick list, address and facts", async () => {
    vi.mocked(api.getOrder).mockResolvedValue(detail({ tracked: true }));
    renderPage("/mtg/orders/5");
    expect(await screen.findByRole("heading", { name: "Order #c5" })).toBeInTheDocument();
    const panel = screen.getByRole("region", { name: "Order #c5" });
    expect(within(panel).getByText("Pack 3")).toBeInTheDocument();
    expect(within(panel).getByText("To pack")).toHaveAttribute("data-tone", "off");
    expect(within(panel).getByText("ada · Torino, IT")).toBeInTheDocument();
    expect(within(panel).getByText(/^CardTrader · Letter · tracked · paid .+ ago$/)).toBeInTheDocument();
    expect(within(panel).getByText("CT")).toHaveAttribute("data-market", "ct");
    expect(screen.getByRole("link", { name: "Back to orders" })).toHaveAttribute("href", "/mtg/orders");
    expect(within(screen.getByRole("region", { name: "Ship to" })).getByText("Ada")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "ada@example.com" })).toHaveAttribute("href", "mailto:ada@example.com");
    expect(screen.getByText("up to 5 days")).toBeInTheDocument();
    expect(screen.getByLabelText("Tracking code (required)")).toHaveValue("");
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
    const line = screen.getByRole("checkbox", { name: "Picked Sheoldred" }).closest("li")!;
    expect(line).toHaveTextContent("1× SheoldredFoil");
    expect(line).toHaveTextContent("Dominaria United · NM · EN · in Ledger");
    expect(line).toHaveTextContent("€12.34");
    expect(within(line).getByRole("link", { name: "in Ledger" })).toHaveAttribute("href", "/mtg/inventory?edit=9");
    const unknown = screen.getByRole("checkbox", { name: "Picked Unknown" }).closest("li")!;
    expect(unknown).toHaveTextContent(/^—1× Unknown—$/);
    expect(within(panel).getByText("Total to you").parentElement).toHaveTextContent("Total to you€12.34");
    expect(document.title).toBe("Order #c5 · CardLedger");
  });

  it("each pick-list line starts with its storage location", async () => {
    vi.mocked(api.getOrder).mockResolvedValue(detail());
    renderPage("/mtg/orders/5");
    const line = (await screen.findByRole("checkbox", { name: "Picked Sheoldred" })).closest("li")!;
    expect(screen.getByRole("heading", { name: "Pick list · by location" })).toBeInTheDocument();
    expect(line).toHaveTextContent(/^B2·03\s*1× Sheoldred/);
    expect(within(line).getByText("B2·03")).toBeInTheDocument();
    const unknown = screen.getByRole("checkbox", { name: "Picked Unknown" }).closest("li")!;
    expect(within(unknown).queryByText("B2·03")).not.toBeInTheDocument();
    expect(unknown).toHaveTextContent(/^—1× Unknown/);
    expect(screen.queryByRole("region", { name: "Next location" })).not.toBeInTheDocument();
  });

  it("the packing checkboxes tick, untick and count the packed copies", async () => {
    vi.mocked(api.getOrder).mockResolvedValue(detail());
    renderPage("/mtg/orders/5");
    const box = await screen.findByRole("checkbox", { name: "Picked Sheoldred" });
    expect(box).toHaveAttribute("aria-checked", "false");
    expect(screen.getByText("0 / 2 copies")).toBeInTheDocument();
    await userEvent.click(box);
    expect(box).toHaveAttribute("aria-checked", "true");
    expect(screen.getByText("1 / 2 copies")).toBeInTheDocument();
    await userEvent.click(screen.getByText("Sheoldred"));
    expect(box).toHaveAttribute("aria-checked", "false");
    expect(screen.getByText("0 / 2 copies")).toBeInTheDocument();
  });

  it("a CardTrader order is marked shipped through the extension too, then goes back to the list", async () => {
    mockExtension({ available: true, paired: true });
    ship.mockResolvedValue({ market: "ct", market_order_id: "ct-555", ok: true });
    vi.mocked(api.getOrder).mockResolvedValue(detail({ tracked: true }));
    renderPage("/mtg/orders/5");
    await userEvent.type(await screen.findByLabelText("Tracking code (required)"), "RR1IT");
    expect(screen.queryByRole("button", { name: "Save code" })).not.toBeInTheDocument();
    expect(screen.getByText(/asks the CardLedger extension to mark the order shipped on CardTrader/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Mark as shipped" }));
    expect(ship).toHaveBeenCalledWith({ market: "ct", market_order_id: "ct-555", tracking_code: "RR1IT" }, { navigates: true });
    expect(await screen.findByRole("heading", { name: "Orders" })).toBeInTheDocument();
  });

  it("a CardTrader Zero order needs the code; without the extension the button is disabled", async () => {
    vi.mocked(api.getOrder).mockResolvedValue(detail({ via_cardtrader_zero: true }));
    renderPage("/mtg/orders/5");
    expect(await screen.findByLabelText("Tracking code (required)")).toBeInTheDocument();
    const button = screen.getByRole("button", { name: "Mark as shipped" });
    expect(button).toBeDisabled();
    expect(button).toHaveAccessibleDescription(/CardTrader orders are marked shipped by the CardLedger browser extension/);
    expect(button).toHaveAccessibleDescription(/CardTrader Zero orders must have a tracking code before shipping/);
  });

  describe("a Cardmarket order", () => {
    it("is marked shipped through the extension, then goes back to the list", async () => {
      mockExtension({ available: true, paired: true });
      ship.mockResolvedValue({ market: "cm", market_order_id: "1234567", ok: true });
      vi.mocked(api.getOrder).mockResolvedValue(detail({ market: "cm", market_order_id: "1234567", tracked: true }));
      renderPage("/mtg/orders/5");
      await userEvent.type(await screen.findByLabelText("Tracking code (required)"), "RR1IT");
      expect(screen.queryByRole("button", { name: "Save code" })).not.toBeInTheDocument();
      expect(screen.getByText(/asks the CardLedger extension to mark the order shipped on Cardmarket/)).toBeInTheDocument();
      await userEvent.click(screen.getByRole("button", { name: "Mark as shipped" }));
      expect(ship).toHaveBeenCalledWith({ market: "cm", market_order_id: "1234567", tracking_code: "RR1IT" }, { navigates: true });
      expect(await screen.findByRole("heading", { name: "Orders" })).toBeInTheDocument();
    });

    it("stays on the order when the extension fails", async () => {
      mockExtension({ available: true, paired: true });
      ship.mockResolvedValue({ market: "cm", market_order_id: "1234567", ok: false, error: "Open a Cardmarket tab" });
      vi.mocked(api.getOrder).mockResolvedValue(detail({ market: "cm", market_order_id: "1234567" }));
      renderPage("/mtg/orders/5");
      await userEvent.click(await screen.findByRole("button", { name: "Mark as shipped" }));
      expect(ship).toHaveBeenCalled();
      expect(screen.getByRole("button", { name: "Mark as shipped" })).toBeEnabled();
      expect(screen.getByLabelText("Tracking code (optional)")).toBeInTheDocument();
    });

    it("a tracked order needs the code before asking the extension", async () => {
      mockExtension({ available: true, paired: true });
      vi.mocked(api.getOrder).mockResolvedValue(detail({ market: "cm", market_order_id: "1234567", tracked: true }));
      renderPage("/mtg/orders/5");
      await userEvent.click(await screen.findByRole("button", { name: "Mark as shipped" }));
      expect(await screen.findByText("Tracked orders need a tracking code before shipping.")).toHaveAttribute("data-variant", "error");
      expect(ship).not.toHaveBeenCalled();
    });

    it("without a paired extension the button is disabled and says why", async () => {
      vi.mocked(api.getOrder).mockResolvedValue(detail({ market: "cm", market_order_id: "1234567" }));
      renderPage("/mtg/orders/5");
      const button = await screen.findByRole("button", { name: "Mark as shipped" });
      expect(button).toBeDisabled();
      expect(button).toHaveAccessibleDescription(/install it and pair it/);
    });
  });

  it("orders that cannot be shipped explain why", async () => {
    vi.mocked(api.getOrder).mockResolvedValueOnce(detail({ can_ship: false, state: "hub_pending", state_label: "CT Zero pending" }));
    const { unmount } = renderPage("/mtg/orders/5");
    expect(await screen.findByText(/Sold through CardTrader Zero: set this card aside/)).toBeInTheDocument();
    unmount();
    vi.mocked(api.getOrder).mockResolvedValueOnce(detail({ can_ship: false, state: "sent", state_label: "Shipped", sent_at: "2026-11-09T09:05:00Z", tracking_code: "RR1IT" }));
    const second = renderPage("/mtg/orders/5");
    expect(await screen.findByText(/Shipped on 9 Nov 2026 10:05 with tracking/)).toBeInTheDocument();
    second.unmount();
    vi.mocked(api.getOrder).mockResolvedValueOnce(detail({ can_ship: false, state: "canceled", state_label: "Canceled" }));
    renderPage("/mtg/orders/5");
    expect(await screen.findByText("This order is canceled: no shipping action available.")).toBeInTheDocument();
  });

  it("the packing slip opens the print view of the order in a new tab", async () => {
    vi.mocked(api.getOrder).mockResolvedValue(detail());
    renderPage("/mtg/orders/5");
    const slip = await screen.findByRole("link", { name: "Packing slip" });
    expect(slip).toHaveAttribute("href", "/orders/print?ids=5");
    expect(slip).toHaveAttribute("target", "_blank");
  });

  it("a Cardmarket order: badge, buyer's name, articles, shipping, fee and net to you", async () => {
    vi.mocked(api.getOrder).mockResolvedValue(detail({
      market: "cm", buyer_name: "Jonas Weber", buyer_username: "jweber", items_total: "194.40", shipping_cost: "4.95",
      market_fee: "9.72", net: "189.63",
    }));
    renderPage("/mtg/orders/5");
    const panel = await screen.findByRole("region", { name: "Order #c5" });
    expect(within(panel).getByText("CM")).toHaveAttribute("data-market", "cm");
    expect(within(panel).getByText(/^Cardmarket · Letter · paid .+ ago$/)).toBeInTheDocument();
    expect(within(panel).getByText("Jonas Weber", { exact: false })).toHaveTextContent("Jonas Weber (jweber) · Torino, IT");
    const totals = within(panel).getByLabelText("Order totals");
    expect(totals).toHaveTextContent("Articles€194.40Shipping€4.95Cardmarket fee−€9.72Net to you€189.63");
    expect(within(panel).queryByText("Total to you")).not.toBeInTheDocument();
    expect(screen.getByText(/marked shipped by the CardLedger browser extension/)).toBeInTheDocument();
  });
  it("ticks start from the saved picks and each tick is saved", async () => {
    const order = detail();
    order.items[0].picked = true;
    vi.mocked(api.getOrder).mockResolvedValue(order);
    renderPage("/mtg/orders/5");
    const first = await screen.findByRole("checkbox", { name: "Picked Sheoldred" });
    expect(first).toHaveAttribute("aria-checked", "true");
    expect(screen.getByText("1 / 2 copies")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("checkbox", { name: "Picked Unknown" }));
    expect(api.setPicked).toHaveBeenCalledWith(5, 2, true);
    expect(screen.getByText("2 / 2 copies")).toBeInTheDocument();
    await userEvent.click(first);
    expect(api.setPicked).toHaveBeenCalledWith(5, 1, false);
  });

  it("a tick that cannot be saved is undone with an error", async () => {
    vi.mocked(api.setPicked).mockRejectedValue(new Error("Network down"));
    vi.mocked(api.getOrder).mockResolvedValue(detail());
    renderPage("/mtg/orders/5");
    const box = await screen.findByRole("checkbox", { name: "Picked Sheoldred" });
    await userEvent.click(box);
    expect(await screen.findByText("Network down")).toHaveAttribute("data-variant", "error");
    expect(box).toHaveAttribute("aria-checked", "false");
    expect(screen.getByText("0 / 2 copies")).toBeInTheDocument();
  });

  it("the status pill follows the stage and the deadline", () => {
    const o = { stage: "to_pack" as const, due: "ok" as const, picked_count: 2, items_count: 5 };
    expect(orderStatus(o)).toEqual({ tone: "off", label: "To pack" });
    expect(orderStatus({ ...o, due: "overdue" })).toEqual({ tone: "bad", label: "Overdue" });
    expect(orderStatus({ ...o, due: "today" })).toEqual({ tone: "warn", label: "Due today" });
    expect(orderStatus({ ...o, stage: "picking" })).toEqual({ tone: "info", label: "Picking 2/5" });
    expect(orderStatus({ ...o, stage: "packed" })).toEqual({ tone: "ok", label: "Packed" });
    expect(orderStatus({ ...o, stage: "issue", due: "overdue" })).toEqual({ tone: "bad", label: "Issue" });
  });

  it("marks the order packed when everything is picked", async () => {
    const order = detail({ stage: "picking", due: "today", picked_count: 2 });
    order.items.forEach((it) => { it.picked = true; });
    vi.mocked(api.getOrder).mockResolvedValue(order);
    renderPage("/mtg/orders/5");
    expect(await screen.findByText("Due today")).toHaveAttribute("data-tone", "warn");
    await userEvent.click(screen.getByRole("button", { name: "Mark packed" }));
    expect(api.packOrder).toHaveBeenCalledWith(5, false);
    expect(await screen.findByText("Order #c5 packed.")).toBeInTheDocument();
  });

  it("asks before packing an order not fully picked, then forces it", async () => {
    const confirm = vi.fn().mockReturnValueOnce(false).mockReturnValueOnce(true);
    vi.stubGlobal("confirm", confirm);
    vi.mocked(api.getOrder).mockResolvedValue(detail());
    renderPage("/mtg/orders/5");
    await userEvent.click(await screen.findByRole("button", { name: "Mark packed" }));
    expect(confirm).toHaveBeenCalledWith("Only 0 of 2 copies are picked. Mark the order packed anyway?");
    expect(api.packOrder).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Mark packed" }));
    expect(api.packOrder).toHaveBeenCalledWith(5, true);
  });

  it("a packed order can be unpacked", async () => {
    vi.mocked(api.getOrder).mockResolvedValue(detail({ stage: "packed", packed_at: "2026-11-10T09:00:00Z" }));
    renderPage("/mtg/orders/5");
    expect(await screen.findByText("Packed")).toHaveAttribute("data-tone", "ok");
    expect(screen.queryByRole("button", { name: "Mark packed" })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Unpack" }));
    expect(api.unpackOrder).toHaveBeenCalledWith(5);
  });

  it("reports a problem with a note, shown on the page until cleared", async () => {
    vi.mocked(api.getOrder).mockResolvedValue(detail());
    const { unmount } = renderPage("/mtg/orders/5");
    await userEvent.click(await screen.findByRole("button", { name: "Report a problem" }));
    const dialog = screen.getByRole("dialog", { name: "Report a problem" });
    await userEvent.type(within(dialog).getByLabelText("What is wrong?"), "Sheoldred is damaged");
    await userEvent.click(within(dialog).getByRole("button", { name: "Report problem" }));
    expect(api.reportIssue).toHaveBeenCalledWith(5, "Sheoldred is damaged");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    unmount();

    vi.mocked(api.getOrder).mockResolvedValue(detail({ stage: "issue", issue_note: "Sheoldred is damaged" }));
    renderPage("/mtg/orders/5");
    const alert = await screen.findByText(/Sheoldred is damaged/);
    expect(alert.closest("[data-variant]")).toHaveAttribute("data-variant", "error");
    expect(screen.getByText("Issue")).toHaveAttribute("data-tone", "bad");
    await userEvent.click(screen.getByRole("button", { name: "Clear issue" }));
    expect(api.reportIssue).toHaveBeenCalledWith(5, "");
  });
});
