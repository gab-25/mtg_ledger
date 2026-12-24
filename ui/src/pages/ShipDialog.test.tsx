import { cleanup, render as rtl, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { Providers } from "../test/renderPage";
import type { OrderRow } from "../api/orders";
import { ApiError } from "../api/client";
import * as shipApi from "../api/ship";
import type { ShipStatus } from "../api/ship";
import ShipDialog from "./ShipDialog";

vi.mock("../api/account");
vi.mock("../api/orders");
vi.mock("../api/ship");

function status(over: Partial<ShipStatus> = {}): ShipStatus {
  return { state: "done", done: 0, total: 0, results: [], needs_user: false, started_at: null, finished_at: null, error: null, ...over };
}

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

  it("ships the selected orders and shows each result", async () => {
    const onShipped = vi.fn();
    vi.mocked(shipApi.startShip).mockResolvedValueOnce(status({
      done: 2, total: 2,
      results: [{ id: 1, market: "cm", ok: true, error: null }, { id: 2, market: "ct", ok: false, error: "Not signed in" }],
    }));
    const dialog = renderDialog(onShipped);
    await userEvent.type(within(dialog).getByRole("textbox", { name: "Tracking number for #1960" }), " RR 4471 ");
    await userEvent.click(within(dialog).getByRole("button", { name: "Confirm shipment" }));
    const [first, second] = within(dialog).getAllByRole("listitem");
    expect(await within(second).findByText("Failed: Not signed in")).toHaveAttribute("data-tone", "bad");
    expect(shipApi.startShip).toHaveBeenCalledWith([{ id: 1, tracking_code: "RR 4471" }, { id: 2, tracking_code: "" }]);
    expect(within(first).getByText("Shipped")).toHaveAttribute("data-tone", "ok");
    expect(onShipped).toHaveBeenCalledTimes(1);
    expect(within(dialog).getByRole("status")).toHaveTextContent("1 order could not be marked as shipped");
    expect(within(first).getByRole("textbox")).toBeDisabled();

    // Try again sends only the failed one.
    vi.mocked(shipApi.startShip).mockResolvedValueOnce(status({ done: 1, total: 1, results: [{ id: 2, market: "ct", ok: true, error: null }] }));
    await userEvent.click(within(dialog).getByRole("button", { name: "Try again" }));
    expect(await within(dialog).findByText("2 orders marked as shipped.")).toBeInTheDocument();
    expect(shipApi.startShip).toHaveBeenLastCalledWith([{ id: 2, tracking_code: "" }]);
    expect(within(dialog).queryByRole("button", { name: /Confirm|Try again/ })).not.toBeInTheDocument();
    await userEvent.click(within(dialog).getByText("Close"));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("follows the job every second while it runs", async () => {
    vi.mocked(shipApi.startShip).mockResolvedValueOnce(status({ state: "running", done: 0, total: 2 }));
    vi.mocked(shipApi.getShip).mockResolvedValueOnce(status({ state: "running", done: 1, total: 2, results: [{ id: 1, market: "cm", ok: true, error: null }] }))
      .mockResolvedValueOnce(status({
        done: 2, total: 2, results: [{ id: 1, market: "cm", ok: true, error: null }, { id: 2, market: "ct", ok: true, error: null }],
      }));
    const dialog = renderDialog();
    await userEvent.type(within(dialog).getByRole("textbox", { name: "Tracking number for #1960" }), "RR1");
    await userEvent.click(within(dialog).getByRole("button", { name: "Confirm shipment" }));
    expect(within(dialog).getByRole("button", { name: "Shipping…" })).toBeDisabled();
    expect(await within(dialog).findByText("2 orders marked as shipped.", {}, { timeout: 4000 })).toBeInTheDocument();
    expect(shipApi.getShip).toHaveBeenCalledTimes(2);
  });

  it("leaving the page mid-shipment is not a failure: onShipped is not called", async () => {
    const onShipped = vi.fn();
    vi.mocked(shipApi.startShip).mockResolvedValueOnce(status({ state: "running", done: 0, total: 2 }));
    vi.mocked(shipApi.getShip).mockResolvedValue(status({ state: "running", done: 0, total: 2 }));
    render(onShipped);
    const dialog = screen.getByRole("dialog");
    await userEvent.type(within(dialog).getByRole("textbox", { name: "Tracking number for #1960" }), "RR1");
    await userEvent.click(within(dialog).getByRole("button", { name: "Confirm shipment" }));
    cleanup();
    await new Promise((r) => setTimeout(r, 1300));
    expect(onShipped).not.toHaveBeenCalled();
  });

  it("shows the error of a failed job", async () => {
    vi.mocked(shipApi.startShip).mockResolvedValueOnce(status({ state: "failed", error: "The shipment crashed." }));
    const dialog = renderDialog();
    await userEvent.type(within(dialog).getByRole("textbox", { name: "Tracking number for #1960" }), "RR1");
    await userEvent.click(within(dialog).getByRole("button", { name: "Confirm shipment" }));
    expect(await within(dialog).findByText("The shipment crashed.")).toBeInTheDocument();
  });

  it("busy explains a sync is running", async () => {
    vi.mocked(shipApi.startShip).mockRejectedValueOnce(new ApiError("A sync or shipment is running for this market.", 409, "busy"));
    const dialog = renderDialog();
    await userEvent.type(within(dialog).getByRole("textbox", { name: "Tracking number for #1960" }), "RR1");
    await userEvent.click(within(dialog).getByRole("button", { name: "Confirm shipment" }));
    expect(await within(dialog).findByText("A sync of Cardmarket and CardTrader is running: try again when it ends.")).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Confirm shipment" })).toBeEnabled();
  });

  it("busy because a shipment is running shows that", async () => {
    vi.mocked(shipApi.startShip).mockRejectedValueOnce(new ApiError("A shipment is already running.", 409, "busy"));
    const dialog = renderDialog();
    await userEvent.type(within(dialog).getByRole("textbox", { name: "Tracking number for #1960" }), "RR1");
    await userEvent.click(within(dialog).getByRole("button", { name: "Confirm shipment" }));
    expect(await within(dialog).findByText("A shipment is already running.")).toBeInTheDocument();
  });

  it("asks to log in when the market window needs the user", async () => {
    vi.mocked(shipApi.startShip).mockResolvedValueOnce(status({
      done: 2, total: 2, needs_user: true,
      results: [{ id: 1, market: "cm", ok: false, error: "Not logged in" }, { id: 2, market: "ct", ok: true, error: null }],
    }));
    const dialog = renderDialog();
    await userEvent.type(within(dialog).getByRole("textbox", { name: "Tracking number for #1960" }), "RR1");
    await userEvent.click(within(dialog).getByRole("button", { name: "Confirm shipment" }));
    expect(await within(dialog).findByText("Log in or confirm you're human in the Cardmarket window, then try again.")).toBeInTheDocument();
    expect(within(dialog).getByText("Failed: Not logged in")).toBeInTheDocument();
  });

  it("says nothing about an extension or pairing", () => {
    const dialog = renderDialog();
    expect(dialog).not.toHaveTextContent(/extension|pair/i);
  });
});
