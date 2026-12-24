import { render as rtl, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import type { ShipResult } from "../extension";
import { useExtension } from "../extension";
import { Providers } from "../test/renderPage";
import type { OrderRow } from "../api/orders";
import ShipDialog from "./ShipDialog";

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

function orderRow(over: Partial<OrderRow>): OrderRow {
  return {
    id: 5, code: "c5", market: "ct", market_order_id: "5", packing_number: 3, can_ship: true, buyer_username: "ada", buyer_name: "", via_cardtrader_zero: false,
    ship_city: "Torino", ship_country_code: "IT", shipping_method: "Letter", tracked: false, size: 2, sent_at: null,
    paid_at: null, total: "12.34", items_total: null, shipping_cost: null, market_fee: null, net: null, badge: { label: "To ship", tone: "pending" },
    stage: "to_pack", due: "ok", due_by: null, picked_count: 0, items_count: 2, packed_at: null, issue_note: "",
    ...over,
  };
}

const ORDERS = [
  orderRow({ id: 1, code: "1960", market: "cm", market_order_id: "m1", buyer_name: "Lucie Martin", ship_country_code: "FR", shipping_method: "Tracked letter", tracked: true }),
  orderRow({ id: 2, code: "88410", market: "ct", market_order_id: "m2", buyer_username: "sofia", ship_country_code: "SE", shipping_method: "Standard letter" }),
];

function Harness({ onShipped = vi.fn() }: { onShipped?: () => void }) {
  const [open, setOpen] = useState(true);
  return <ShipDialog orders={ORDERS} open={open} onOpenChange={setOpen} onShipped={onShipped} />;
}

function renderDialog(onShipped?: () => void) {
  render(onShipped);
  return screen.getByRole("dialog", { name: "Mark 2 orders as shipped" });
}
function render(onShipped?: () => void) {
  return rtl(<Providers path="/mtg/orders"><Harness onShipped={onShipped} /></Providers>);
}

describe("ShipDialog", () => {
  it("lists the orders with a tracking input each; tracked ones need a code", async () => {
    const dialog = renderDialog();
    expect(dialog).toHaveTextContent("Add tracking where there is one.");
    const [first, second] = within(dialog).getAllByRole("listitem");
    expect(first).toHaveTextContent("#1960");
    expect(first).toHaveTextContent("Lucie Martin · FR");
    expect(first).toHaveTextContent("Tracked letter · tracked");
    expect(within(first).getByLabelText("Cardmarket")).toHaveAttribute("data-market", "cm");
    expect(within(first).getByRole("textbox", { name: "Tracking number for #1960" })).toHaveAttribute("placeholder", "Scan or type tracking");
    expect(within(first).getByRole("textbox")).toBeRequired();
    expect(second).toHaveTextContent("sofia · SE");
    expect(within(second).getByRole("textbox")).toHaveAttribute("placeholder", "No tracking for this service");
    expect(within(second).getByRole("textbox")).not.toBeRequired();
    expect(within(dialog).getByRole("status")).toHaveTextContent("1 tracking number missing (Tracked letter).");
    expect(within(dialog).getByRole("button", { name: "Confirm shipment" })).toBeDisabled();
    await userEvent.type(within(first).getByRole("textbox"), "RR 4471");
    expect(within(dialog).getByRole("button", { name: "Confirm shipment" })).toBeEnabled();
  });

  it("ships them one by one through the extension, showing each result; failed ones can be tried again", async () => {
    const onShipped = vi.fn();
    let resolveFirst!: (r: ShipResult) => void;
    ship.mockImplementationOnce(() => new Promise((r) => { resolveFirst = r; }))
      .mockResolvedValueOnce({ market: "ct", market_order_id: "m2", ok: false, error: "Not signed in" });
    const dialog = renderDialog(onShipped);
    await userEvent.type(within(dialog).getByRole("textbox", { name: "Tracking number for #1960" }), " RR 4471 ");
    await userEvent.click(within(dialog).getByRole("button", { name: "Confirm shipment" }));
    const [first, second] = within(dialog).getAllByRole("listitem");
    expect(within(first).getByText("Marking as shipped…")).toHaveAttribute("data-tone", "info");
    expect(ship).toHaveBeenCalledTimes(1); // sequential: the second waits
    expect(ship).toHaveBeenCalledWith({ market: "cm", market_order_id: "m1", tracking_code: "RR 4471" });
    expect(within(dialog).getByRole("button", { name: "Shipping…" })).toBeDisabled();
    resolveFirst({ market: "cm", market_order_id: "m1", ok: true });
    expect(await within(second).findByText("Failed: Not signed in")).toHaveAttribute("data-tone", "bad");
    expect(within(first).getByText("Shipped")).toHaveAttribute("data-tone", "ok");
    expect(ship).toHaveBeenLastCalledWith({ market: "ct", market_order_id: "m2", tracking_code: "" });
    expect(onShipped).toHaveBeenCalledTimes(1);
    expect(within(dialog).getByRole("status")).toHaveTextContent("1 order could not be marked as shipped");
    expect(within(first).getByRole("textbox")).toBeDisabled();

    ship.mockResolvedValueOnce({ market: "ct", market_order_id: "m2", ok: true });
    await userEvent.click(within(dialog).getByRole("button", { name: "Try again" }));
    expect(await within(dialog).findByText("2 orders marked as shipped.")).toBeInTheDocument();
    expect(ship).toHaveBeenCalledTimes(3);
    expect(within(dialog).queryByRole("button", { name: /Confirm|Try again/ })).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByText("Close"));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("is disabled with the reason when the extension is missing or unpaired", () => {
    mockExtension({ available: false, paired: false });
    const { unmount } = render();
    let dialog = screen.getByRole("dialog");
    expect(within(dialog).getByRole("status")).toHaveTextContent("install it and pair it");
    expect(within(dialog).getByRole("button", { name: "Confirm shipment" })).toBeDisabled();
    unmount();

    mockExtension({ available: true, paired: false });
    render();
    dialog = screen.getByRole("dialog");
    expect(within(dialog).getByRole("status")).toHaveTextContent("pair it with your account");
    expect(within(dialog).getByRole("button", { name: "Confirm shipment" })).toHaveAccessibleDescription(/pair it with your account/);
  });
});
