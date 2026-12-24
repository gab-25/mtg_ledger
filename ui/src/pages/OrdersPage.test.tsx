import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as account from "../api/account";
import * as api from "../api/orders";
import type { OrderRow, Orders } from "../api/orders";
import { useExtension } from "../extension";
import { useShownUrl } from "@/test/location";
import { mockMe, renderPage } from "../test/renderPage";

/** The URL on screen. */
function Probe() {
  const { pathname, search } = useShownUrl();
  return <output data-testid="location">{pathname + search}</output>;
}


vi.mock("../api/account");
vi.mock("../api/orders");
vi.mock("../extension");

const ship = vi.fn();
function mockExtension(over: Partial<ReturnType<typeof useExtension>> = {}) {
  vi.mocked(useExtension).mockReturnValue({
    available: true, checking: false, paired: true, version: "1.0.0", ship, ...over,
  });
}
beforeEach(() => mockExtension());

export function orderRow(over: Partial<OrderRow> = {}): OrderRow {
  return {
    id: 5, code: "c5", market: "ct", market_order_id: "5", packing_number: 3, can_ship: true, buyer_username: "ada", buyer_name: "", via_cardtrader_zero: false,
    ship_city: "Torino", ship_country_code: "IT", shipping_method: "Letter", tracked: false, size: 2, sent_at: null,
    paid_at: new Date().toISOString(), total: "12.34", items_total: null, shipping_cost: null, market_fee: null, net: null, badge: { label: "To ship", tone: "pending" },
    stage: "to_pack", due: "ok", due_by: null, picked_count: 0, items_count: 2, packed_at: null, issue_note: "",
    ...over,
  };
}

const TABS = [
  { key: "to_pack", label: "To pack", count: 1 }, { key: "packed", label: "Packed", count: 0 },
  { key: "shipped", label: "Shipped", count: 4 }, { key: "issues", label: "Issues", count: 1 },
];

function orders(over: Partial<Orders> = {}): Orders {
  return {
    tab: "to_pack", market: "", stats: { to_ship: 1, items_to_ship: 2, shipped_month: 3, revenue_month: "40.00", shipped_today: 0 }, tabs: TABS,
    orders_synced_at: new Date(Date.now() - 2 * 3600 * 1000).toISOString(), results: [orderRow()], ...over,
  };
}

beforeEach(() => mockMe());

function detail(over: Partial<api.OrderDetail> = {}): api.OrderDetail {
  return {
    ...orderRow(), state: "paid", state_label: "To ship", address_lines: [], ship_note: "", buyer_email: "",
    buyer_phone: "", max_shipping_days: null, tracking_code: "", next_id: null,
    items: [
      { id: 1, name: "Sheoldred", expansion: "DMU", foil: false, condition: "NM", language: "EN", quantity: 2, price: "10.00", item_pk: null, location: "A2·19", picked: false },
      { id: 2, name: "Ancient Tomb", expansion: "UMA", foil: false, condition: "NM", language: "EN", quantity: 1, price: "2.34", item_pk: null, location: "B2·03", picked: false },
    ],
    ...over,
  };
}

describe("OrdersPage", () => {
  it("shows the tabs and the orders table with the status from stage and due", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders({
      results: [
        orderRow({ due: "overdue", paid_at: new Date(Date.now() - 3 * 3600 * 1000).toISOString() }),
        orderRow({ id: 6, code: "c6", packing_number: null, can_ship: false, tracked: true, total: null, stage: "shipped", due: null,
          paid_at: null, sent_at: new Date().toISOString(), badge: { label: "Shipped", tone: "ok" } }),
        orderRow({ id: 7, code: "c7", via_cardtrader_zero: true, paid_at: null, due: "today" }),
        orderRow({ id: 8, code: "c8", stage: "picking", picked_count: 1, items_count: 3 }),
        orderRow({ id: 9, code: "c9", stage: "packed" }),
        orderRow({ id: 10, code: "c10", stage: "issue", due: "overdue" }),
        orderRow({ id: 11, code: "c11" }),
      ],
    }));
    renderPage("/mtg/orders");
    expect(await screen.findByRole("heading", { name: "Orders" })).toBeInTheDocument();
    expect(screen.getByText("Paid orders from Cardmarket and CardTrader, ready to pick by storage location.")).toBeInTheDocument();
    expect(screen.getByText("Synced 2 hours ago")).toBeInTheDocument();
    expect(api.getOrders).toHaveBeenCalledWith(new URLSearchParams("tab=to_pack"));
    const tabs = screen.getByRole("navigation", { name: "Order status" });
    expect(within(tabs).getAllByRole("link").map((a) => a.textContent)).toEqual(["To pack 1", "Packed 0", "Shipped 4", "Issues 1"]);
    expect(within(tabs).getByRole("link", { name: "To pack 1" })).toHaveAttribute("aria-current", "true");
    expect(within(tabs).getByRole("link", { name: "Issues 1" })).toHaveAttribute("href", "/mtg/orders?tab=issues");
    expect(within(within(tabs).getByRole("link", { name: "Issues 1" })).getByText("1")).toHaveAttribute("data-variant", "error");
    expect(within(within(tabs).getByRole("link", { name: "Shipped 4" })).getByText("4")).not.toHaveAttribute("data-variant");
    const table = within(screen.getByRole("region", { name: "Orders" })).getByRole("table");
    expect(within(table).getAllByRole("columnheader").map((th) => th.textContent)).toEqual(
      ["", "Order", "Market", "Buyer", "Items", "Value", "Shipping", "Paid", "Status"]);
    const [, first, second, third, ...rest] = within(table).getAllByRole("row");
    expect(within(first).getByRole("link", { name: "#c5" })).toHaveAttribute("href", "/mtg/orders/5");
    expect(within(first).getAllByRole("cell").map((td) => td.textContent)).toEqual(
      ["", "#c5Pack 3", "CT", "adaIT", "2", "€12.34", "Letter", "3 hours ago", "Overdue"]);
    expect(within(first).getByText("Overdue")).toHaveAttribute("data-tone", "bad");
    expect(within(first).getAllByRole("cell")[7].firstElementChild).toHaveAttribute("data-tone", "bad");
    expect(within(second).getAllByRole("cell").map((td) => td.textContent)).toEqual(
      ["", "#c6", "CT", "adaIT", "2", "—", "Letter · tracked", "Sent today", "Shipped"]);
    expect(within(second).getAllByRole("cell")[7].firstElementChild).not.toHaveAttribute("data-tone");
    expect(within(third).getAllByRole("cell")[6]).toHaveTextContent("CT Zero · to hub");
    expect(within(third).getByText("Due today")).toHaveAttribute("data-tone", "warn");
    const statuses = rest.map((tr) => within(tr).getAllByRole("cell")[8].firstElementChild!);
    expect(statuses.map((s) => [s.textContent, s.getAttribute("data-tone")])).toEqual(
      [["Picking 1/3", "info"], ["Packed", "ok"], ["Issue", "bad"], ["To pack", "off"]]);
    expect(screen.getByRole("complementary", { name: "Order detail" })).toHaveTextContent("Select an order to see its pick list.");
    expect(screen.queryByRole("region", { name: "Selected orders" })).not.toBeInTheDocument();
    expect(document.title).toBe("Orders · CardLedger");
  });

  it("selecting orders shows the bulk bar: print slips and pick list in a new tab, ship the shippable ones", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders({
      results: [orderRow(), orderRow({ id: 6, code: "c6" }), orderRow({ id: 7, code: "c7", can_ship: false })],
    }));
    renderPage("/mtg/orders");
    await userEvent.click(await screen.findByRole("checkbox", { name: "Select order #c5" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Select order #c7" }));
    expect(screen.getByRole("complementary", { name: "Order detail" })).toHaveTextContent("Select an order"); // not opened
    const bar = screen.getByRole("region", { name: "Selected orders" });
    expect(bar).toHaveTextContent("2 orders selected");
    const slips = within(bar).getByRole("link", { name: "Print packing slips (2)" });
    expect(slips).toHaveAttribute("href", "/orders/print?ids=5,7");
    expect(slips).toHaveAttribute("target", "_blank");
    expect(within(bar).getByRole("link", { name: "Combined pick list" })).toHaveAttribute("href", "/orders/pick-list?ids=5,7");
    expect(within(bar).getByRole("button", { name: "Mark 1 as shipped" })).toBeEnabled();

    await userEvent.click(screen.getByRole("checkbox", { name: "Select all orders" }));
    expect(bar).toHaveTextContent("3 orders selected");
    expect(within(bar).getByRole("button", { name: "Mark 2 as shipped" })).toBeEnabled();
    await userEvent.click(within(bar).getByRole("button", { name: "Mark 2 as shipped" }));
    const dialog = await screen.findByRole("dialog", { name: "Mark 2 orders as shipped" });
    expect(within(dialog).getAllByRole("listitem").map((li) => li.getAttribute("aria-label"))).toEqual(["Order #c5", "Order #c6"]);

    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Select all orders" }));
    expect(screen.queryByRole("region", { name: "Selected orders" })).not.toBeInTheDocument();
  });

  it("shipping the selection clears it", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders());
    ship.mockResolvedValue({ market: "ct", market_order_id: "5", ok: true });
    renderPage("/mtg/orders");
    await userEvent.click(await screen.findByRole("checkbox", { name: "Select order #c5" }));
    await userEvent.click(screen.getByRole("button", { name: "Mark 1 as shipped" }));
    const dialog = await screen.findByRole("dialog", { name: "Mark 1 order as shipped" });
    await userEvent.click(within(dialog).getByRole("button", { name: "Confirm shipment" }));
    expect(await within(dialog).findByText("1 order marked as shipped.")).toBeInTheDocument();
    expect(ship).toHaveBeenCalledWith({ market: "ct", market_order_id: "5", tracking_code: "" });
    expect(screen.queryByRole("region", { name: "Selected orders" })).not.toBeInTheDocument();
  });

  it("clicking a row shows the order's pick list in the aside; ticks are saved; Mark packed goes to the next", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders());
    vi.mocked(api.getOrder).mockResolvedValue(detail());
    vi.mocked(api.setPicked).mockResolvedValue({ picked_count: 2, items_count: 3, stage: "picking" });
    vi.mocked(api.packOrder).mockResolvedValue({ messages: [{ level: "success", text: "Order #c5 packed." }], next_id: 9 });
    renderPage("/mtg/orders");
    await userEvent.click(await screen.findByText("Letter"));
    const aside = screen.getByRole("complementary", { name: "Order detail" });
    expect(await within(aside).findByRole("heading", { name: "Order #c5" })).toBeInTheDocument();
    expect(api.getOrder).toHaveBeenCalledWith(5);
    expect(within(screen.getByRole("table")).getAllByRole("row")[1]).toHaveAttribute("aria-selected", "true");
    expect(aside).toHaveTextContent("ada · Torino, IT");
    expect(within(aside).getByText("To pack")).toHaveAttribute("data-tone", "off");
    expect(within(aside).getByText("0 / 3 copies")).toBeInTheDocument();
    await userEvent.click(within(aside).getByRole("checkbox", { name: "Picked Sheoldred" }));
    expect(within(aside).getByText("2 / 3 copies")).toBeInTheDocument();
    expect(api.setPicked).toHaveBeenCalledWith(5, 1, true);
    expect(within(aside).getByText("Total to you").parentElement).toHaveTextContent("€12.34");
    expect(within(aside).getByRole("link", { name: "Packing slip" })).toHaveAttribute("href", "/orders/print?ids=5");

    const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
    await userEvent.click(within(aside).getByRole("button", { name: "Mark packed" }));
    expect(confirm).toHaveBeenCalledWith("Only 2 of 3 copies are ticked. Mark the order packed anyway?");
    expect(api.packOrder).toHaveBeenCalledWith(5, true);
    expect(await screen.findByText("Order #c5 packed.")).toBeInTheDocument();
    await vi.waitFor(() => expect(api.getOrder).toHaveBeenLastCalledWith(9));
    confirm.mockRestore();
  });

  it("Mark packed without confirmation when everything is picked; a packed order only links to its page", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders());
    vi.mocked(api.getOrder).mockResolvedValue(detail({ items: detail().items.map((it) => ({ ...it, picked: true })) }));
    vi.mocked(api.packOrder).mockResolvedValue({ messages: [], next_id: null });
    const confirm = vi.spyOn(window, "confirm");
    const { unmount } = renderPage("/mtg/orders?order=5");
    const aside = await screen.findByRole("complementary", { name: "Order detail" });
    expect(await within(aside).findByText("3 / 3 copies")).toBeInTheDocument();
    await userEvent.click(within(aside).getByRole("button", { name: "Mark packed" }));
    expect(api.packOrder).toHaveBeenCalledWith(5, false);
    expect(confirm).not.toHaveBeenCalled();
    unmount();

    vi.mocked(api.getOrder).mockResolvedValue(detail({ stage: "packed" }));
    renderPage("/mtg/orders?order=5");
    const packed = await screen.findByRole("complementary", { name: "Order detail" });
    expect(await within(packed).findByRole("link", { name: "Open order" })).toHaveAttribute("href", "/mtg/orders/5");
    expect(within(packed).queryByRole("button", { name: "Mark packed" })).not.toBeInTheDocument();
  });

  it("a cold link to a tab asks for it; empty text", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders({ tab: "issues", results: [], orders_synced_at: null }));
    renderPage("/mtg/orders?tab=issues");
    expect(await screen.findByText("No orders here.")).toBeInTheDocument();
    expect(api.getOrders).toHaveBeenCalledWith(new URLSearchParams("tab=issues"));
    expect(screen.getByText("Orders never synced")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "All packed" })).not.toBeInTheDocument();
  });

  it("nothing to pack: All packed, with today's shipped", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders({ results: [], stats: { ...orders().stats, shipped_today: 41 } }));
    renderPage("/mtg/orders");
    const empty = await screen.findByRole("region", { name: "All packed" });
    expect(empty).toHaveTextContent("No paid orders waiting on either market.");
    expect(within(empty).getByRole("link", { name: "See today’s 41 shipped" })).toHaveAttribute("href", "/mtg/orders?tab=shipped");
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
    expect(screen.queryByRole("complementary", { name: "Order detail" })).not.toBeInTheDocument();
  });

  it("the Market column filters by market and keeps the tab", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders({
      results: [orderRow({ id: 8, code: "cm8", market: "cm", buyer_username: "jweber", buyer_name: "Jonas Weber", ship_country_code: "DE" })],
    }));
    const user = userEvent.setup();
    renderPage("/mtg/orders?tab=to_pack");
    await screen.findByRole("table");
    expect(screen.queryByRole("radiogroup", { name: "Market" })).not.toBeInTheDocument();
    const [, row] = within(screen.getByRole("table")).getAllByRole("row");
    expect(within(row).getByText("CM")).toHaveAttribute("data-market", "cm");
    expect(within(row).getAllByRole("cell")[3]).toHaveTextContent("Jonas WeberDE");
    await user.click(screen.getByRole("button", { name: /^Market, / }));
    await user.click(await screen.findByRole("checkbox", { name: "Cardmarket" }));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(api.getOrders).toHaveBeenLastCalledWith(new URLSearchParams("market=cm&tab=to_pack")));
    const tabs = screen.getByRole("navigation", { name: "Order status" });
    expect(within(tabs).getByRole("link", { name: "Issues 1" })).toHaveAttribute("href", "/mtg/orders?tab=issues&market=cm");
  });

  it("sorts by Value from its header", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders());
    const user = userEvent.setup();
    renderPage("/mtg/orders");
    await user.click(await screen.findByRole("button", { name: /^Value, / }));
    await user.click(await screen.findByRole("button", { name: "Descending" }));
    await vi.waitFor(() => expect(api.getOrders).toHaveBeenLastCalledWith(new URLSearchParams("ordering=-value&tab=to_pack")));
  });

  it("filters by buyer from its header", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders());
    const user = userEvent.setup();
    renderPage("/mtg/orders");
    await user.click(await screen.findByRole("button", { name: /^Buyer, / }));
    await user.type(await screen.findByRole("textbox", { name: "Buyer" }), "ada");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(api.getOrders).toHaveBeenLastCalledWith(new URLSearchParams("buyer=ada&tab=to_pack")));
    expect(screen.getByText("Buyer: ada")).toBeInTheDocument();
  });

  it("no orders for a filter keep the headers and the chips, not the All packed screen", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders({ results: [] }));
    renderPage("/mtg/orders?buyer=zed");
    expect(await screen.findByText("No orders here.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Buyer, / })).toBeInTheDocument();
    expect(screen.getByText("Buyer: zed")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "All packed" })).not.toBeInTheDocument();
  });

  it("the tab counts come from the response, and a sorted list still packs to next_id", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders({ tabs: TABS.map((t) => (t.key === "shipped" ? { ...t, count: 9 } : t)) }));
    vi.mocked(api.getOrder).mockResolvedValue(detail({ next_id: 9 }));
    vi.mocked(api.packOrder).mockResolvedValue({ messages: [], next_id: 9 });
    const user = userEvent.setup();
    renderPage("/mtg/orders?ordering=-value&order=5");
    const tabs = await screen.findByRole("navigation", { name: "Order status" });
    expect(within(tabs).getByRole("link", { name: "Shipped 9" })).toHaveAttribute("href", "/mtg/orders?tab=shipped&ordering=-value");
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
    await user.click(await screen.findByRole("button", { name: "Mark packed" }));
    await vi.waitFor(() => expect(api.getOrder).toHaveBeenLastCalledWith(9));
    confirm.mockRestore();
  });

  it("the aside shows articles, shipping, fee and net when the market gives them", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders());
    vi.mocked(api.getOrder).mockResolvedValue(detail({
      market: "cm", buyer_name: "Jonas Weber", items_total: "194.40", shipping_cost: "4.95", market_fee: "9.72", net: "189.63",
    }));
    renderPage("/mtg/orders?order=5");
    const aside = await screen.findByRole("complementary", { name: "Order detail" });
    expect(await within(aside).findByText("Net to you")).toBeInTheDocument();
    expect(aside).toHaveTextContent("Jonas Weber · Torino, IT");
    expect(within(aside).getByText("CM")).toHaveAttribute("data-market", "cm");
    expect(within(aside).getByText("Articles").parentElement).toHaveTextContent("€194.40");
    expect(within(aside).getByText("Cardmarket fee").parentElement).toHaveTextContent("−€9.72");
    expect(within(aside).getByText("Net to you").parentElement).toHaveTextContent("€189.63");
  });

  it("no Sync orders: the extension's popup syncs the markets", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders());
    renderPage("/mtg/orders");
    expect(await screen.findByRole("heading", { level: 1, name: "Orders" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Sync/ })).toBeNull();
  });
});

describe("URL", () => {
  beforeEach(() => mockMe());

  it("an unknown tab, market or order and an unknown param are ignored, as in the API call and the URL", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders());
    renderPage("/mtg/orders?tab=boh&market=zz&order=abc&zzz=1", <Probe />);
    await screen.findByRole("heading", { name: "Orders" });
    expect(api.getOrders).toHaveBeenLastCalledWith(new URLSearchParams("tab=to_pack"));
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/orders$/));
  });

  it("the default tab is not written to the URL, the others are", async () => {
    vi.mocked(api.getOrders).mockResolvedValue(orders());
    renderPage("/mtg/orders?tab=to_pack&market=cm", <Probe />);
    await screen.findByRole("heading", { name: "Orders" });
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/orders\?market=cm$/));
    const tabs = screen.getByRole("navigation", { name: "Order status" });
    expect(within(tabs).getByRole("link", { name: "To pack 1" })).toHaveAttribute("href", "/mtg/orders?market=cm");
  });

  it("an order that is not a number is Not found, inside the layout", async () => {
    renderPage("/mtg/orders/abc");
    expect(await screen.findByRole("heading", { name: "Not found" })).toBeInTheDocument();
    expect(screen.getByRole("navigation", { name: "Main navigation" })).toBeInTheDocument();
    expect(api.getOrder).not.toHaveBeenCalled();
  });
});

describe("pending badge", () => {
  it("counts the game of the URL, also on a page that is the same for every game", async () => {
    mockMe();
    vi.mocked(api.getOrders).mockResolvedValue({ tabs: [], results: [], tab: "to_pack", stats: {} } as never);
    renderPage("/mtg/orders");
    await screen.findByRole("navigation", { name: "Main navigation" });
    expect(account.getMe).toHaveBeenCalledWith("mtg");
  });
});
