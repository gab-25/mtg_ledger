import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../api/shipments";
import type { Shipment, Shipments } from "../api/shipments";
import { useShownUrl } from "@/test/location";
import { mockMe, renderPage } from "../test/renderPage";

/** The URL on screen. */
function Probe() {
  const { pathname, search } = useShownUrl();
  return <output data-testid="location">{pathname + search}</output>;
}


vi.mock("../api/account");
vi.mock("../api/shipments");
vi.mock("../api/orders");

const shipment = (over: Partial<Shipment> = {}): Shipment => ({
  id: 1, order_id: 41, order_code: "1184 1702", market: "cm", buyer_username: "camille", buyer_name: "Camille Laurent",
  buyer_email: "camille@example.com", ship_city: "Lyon", ship_country_code: "FR", carrier: "Poste Italiane",
  shipping_method: "Insured parcel", tracking_code: "CA22109934IT", tracked: true, shipped_at: "2026-11-09T09:00:00Z",
  expected_by: "2026-11-13", delivered_at: null, returned_at: null, postage_cost: null, note: "", total: "236.00", status: "late", days_since_shipped: 9, ...over,
});

const page = (over: Partial<Shipments> = {}): Shipments => ({
  tab: "in_transit", market: "",
  tabs: [
    { key: "in_transit", label: "In transit", count: 214 }, { key: "delivered", label: "Delivered", count: 1204 },
    { key: "problems", label: "Problems", count: 4 }, { key: "returned", label: "Returned", count: 2 },
  ],
  kpis: {
    in_transit: 214, in_transit_by_market: { cm: 176, ct: 38 }, delivered_30d: 1204, on_time_pct: "98.6", problems: 4,
    value_at_risk: "612.00", postage_30d: "3418.00", postage_per_order: "2.84",
  },
  results: [
    shipment(),
    shipment({ id: 2, order_id: 42, order_code: "88 409 118", market: "ct", buyer_name: "", buyer_username: "mateo",
      ship_country_code: "ES", carrier: "", shipping_method: "CardTrader Zero", tracking_code: "", tracked: false,
      status: "no_tracking", days_since_shipped: 0, total: "64.00", buyer_email: "" }),
  ],
  count: 60, page: 1, num_pages: 2, ...over,
});


describe("ShipmentsPage", () => {
  beforeEach(() => {
    localStorage.clear();
    mockMe();
    vi.mocked(api.getShipments).mockResolvedValue(page());
    vi.mocked(api.updateShipment).mockResolvedValue({ messages: [{ level: "success", text: "Shipment updated." }] });
  });

  it("shows the figures, the tabs and the table", async () => {
    renderPage("/mtg/shipments");
    expect(await screen.findByRole("heading", { level: 1, name: "Shipments" })).toBeInTheDocument();
    expect(document.title).toBe("Shipments · CardLedger");
    expect(api.getShipments).toHaveBeenCalledWith(new URLSearchParams("tab=in_transit"));
    const kpis = screen.getByRole("region", { name: "Shipment figures" });
    expect(kpis).toHaveTextContent("In transit214176 Cardmarket · 38 CardTrader");
    expect(kpis).toHaveTextContent("Delivered · 30d1,20498.6% on time");
    expect(kpis).toHaveTextContent("Problems4€612 at risk");
    expect(kpis).toHaveTextContent("Postage · 30d€3,418€2.84 per order");
    expect(within(kpis).getByText("€612 at risk")).toHaveAttribute("data-tone", "bad");

    const tabs = screen.getByRole("navigation", { name: "Shipment status" });
    expect(within(tabs).getByRole("link", { name: /In transit/ })).toHaveAttribute("aria-current", "true");
    expect(within(tabs).getByText("4")).toHaveAttribute("data-variant", "error");
    expect(within(tabs).getByRole("link", { name: /Delivered/ })).toHaveAttribute("href", "/mtg/shipments?tab=delivered");

    const table = screen.getByRole("region", { name: "Shipments" });
    const rows = within(table).getAllByRole("row");
    expect(rows[1]).toHaveTextContent("#1184 1702");
    expect(rows[1]).toHaveTextContent("Camille LaurentFR");
    expect(rows[1]).toHaveTextContent("Poste ItalianeCA22109934IT");
    expect(rows[1]).toHaveTextContent("9 days ago");
    expect(rows[1]).toHaveTextContent("€236.00");
    expect(rows[1]).toHaveTextContent("Nov 13");
    expect(within(rows[1]).getByText("Late")).toHaveAttribute("data-tone", "bad");
    expect(within(rows[1]).getByRole("link", { name: "#1184 1702" })).toHaveAttribute("href", "/mtg/orders/41");
    expect(within(rows[2]).getByLabelText("CardTrader")).toBeInTheDocument();
    expect(rows[2]).toHaveTextContent("mateoES");
    expect(rows[2]).toHaveTextContent("CardTrader ZeroNo tracking");
    expect(rows[2]).toHaveTextContent("today");
    expect(within(rows[2]).getByText("No tracking", { selector: "[data-tone]" })).toHaveAttribute("data-tone", "warn");

    expect(screen.getByText("Showing 2 of 60")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Next" })).toHaveAttribute("href", "/mtg/shipments?page=2");
  });

  it("sorts by Shipped from its header", async () => {
    const user = userEvent.setup();
    renderPage("/mtg/shipments");
    await user.click(await screen.findByRole("button", { name: /^Shipped, / }));
    await user.click(await screen.findByRole("button", { name: "Descending" }));
    await waitFor(() => expect(api.getShipments).toHaveBeenLastCalledWith(new URLSearchParams("ordering=-shipped&tab=in_transit")));
  });

  it("filters by carrier and by market from the headers; one market narrows the figures", async () => {
    const user = userEvent.setup();
    renderPage("/mtg/shipments?page=2");
    await user.click(await screen.findByRole("button", { name: /^Carrier & tracking, / }));
    await user.type(await screen.findByRole("textbox", { name: "Carrier & tracking" }), "gls");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getShipments).toHaveBeenLastCalledWith(new URLSearchParams("carrier=gls&tab=in_transit")));
    expect(screen.getByText("Carrier & tracking: gls")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /^Market, / }));
    await user.click(await screen.findByRole("checkbox", { name: "CardTrader" }));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getShipments).toHaveBeenLastCalledWith(new URLSearchParams("market=ct&carrier=gls&tab=in_transit")));
    expect(screen.getByRole("region", { name: "Shipment figures" })).toHaveTextContent("In transit21438 CardTrader");
  });

  it("no shipments for a filter keep the headers and the chips; the tab counts are the response's", async () => {
    vi.mocked(api.getShipments).mockResolvedValue(page({ results: [], count: 0, num_pages: 1 }));
    renderPage("/mtg/shipments?status=late");
    expect(await screen.findByText("No shipments here.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Status, / })).toBeInTheDocument();
    expect(screen.getByText("Status: Late")).toBeInTheDocument();
    expect(within(screen.getByRole("navigation", { name: "Shipment status" })).getByRole("link", { name: "Delivered 1,204" })).toBeInTheDocument();
  });

  it("missing figures are a dash", async () => {
    vi.mocked(api.getShipments).mockResolvedValue(page({
      kpis: { in_transit: 0, in_transit_by_market: { cm: 0, ct: 0 }, delivered_30d: 0, on_time_pct: null, problems: 0,
        value_at_risk: null, postage_30d: null, postage_per_order: null },
      results: [],
    }));
    renderPage("/mtg/shipments?tab=returned&market=ct&page=2");
    const kpis = await screen.findByRole("region", { name: "Shipment figures" });
    expect(api.getShipments).toHaveBeenCalledWith(new URLSearchParams("tab=returned&market=ct&page=2"));
    expect(kpis).toHaveTextContent("In transit00 CardTrader");
    expect(kpis).toHaveTextContent("Delivered · 30d0—");
    expect(kpis).toHaveTextContent("Problems0—");
    expect(kpis).toHaveTextContent("Postage · 30d——");
    expect(screen.getByText("No shipments here.")).toBeInTheDocument();
  });

  it("an unknown tab, market, page or shipment and an unknown param are ignored, as in the API call and the URL", async () => {
    renderPage("/mtg/shipments?tab=boh&market=zz&page=0&shipment=abc&zzz=1", <Probe />);
    await screen.findByRole("heading", { level: 1, name: "Shipments" });
    expect(api.getShipments).toHaveBeenLastCalledWith(new URLSearchParams("tab=in_transit"));
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/shipments$/));
  });

  it("a row opens its detail: timeline, edits and actions", async () => {
    renderPage("/mtg/shipments");
    const aside = await screen.findByRole("complementary", { name: "Shipment detail" });
    expect(aside).toHaveTextContent("Select a shipment to see its detail.");
    await userEvent.click(screen.getByText("Camille Laurent"));
    expect(within(screen.getAllByRole("row")[1]).getByText("Camille Laurent").closest("tr")).toHaveAttribute("aria-selected", "true");
    expect(aside).toHaveTextContent("#1184 1702");
    expect(aside).toHaveTextContent("Camille Laurent · Lyon, FR");
    expect(aside).toHaveTextContent("Insured parcel · Poste Italiane · CA22109934IT");
    const steps = within(within(aside).getByRole("list", { name: "Timeline" })).getAllByRole("listitem");
    expect(steps.map((s) => s.textContent)).toEqual(["Shipped9 Nov 2026", "Expected by (past)13 Nov 2026", "Deliveredpending"]);
    expect(steps[1]).toHaveAttribute("data-state", "bad");
    expect(within(aside).getByRole("link", { name: "Email buyer" }))
      .toHaveAttribute("href", "mailto:camille@example.com?subject=Order%20%231184%201702");

    const tracking = within(aside).getByLabelText("Tracking code");
    await userEvent.clear(tracking);
    await userEvent.type(tracking, "RR1");
    await userEvent.type(within(aside).getByLabelText("Postage cost (€)"), "2.80");
    await userEvent.click(within(aside).getByRole("button", { name: "Save" }));
    expect(api.updateShipment).toHaveBeenCalledWith(1, { carrier: "Poste Italiane", tracking_code: "RR1", note: "", postage_cost: "2.80" });
    expect(await screen.findByText("Shipment updated.")).toBeInTheDocument();

    // Marking delivered asks first: a slip of the finger would hide a parcel still on its way.
    const confirm = vi.fn().mockReturnValueOnce(false).mockReturnValueOnce(true);
    vi.stubGlobal("confirm", confirm);
    const calls = vi.mocked(api.updateShipment).mock.calls.length;
    await userEvent.click(within(aside).getByRole("button", { name: "Mark delivered" }));
    expect(confirm).toHaveBeenCalledWith("Mark order #1184 1702 as delivered?");
    expect(api.updateShipment).toHaveBeenCalledTimes(calls);
    await userEvent.click(within(aside).getByRole("button", { name: "Mark delivered" }));
    expect(api.updateShipment).toHaveBeenLastCalledWith(1, { delivered: true });
    await userEvent.click(within(aside).getByRole("button", { name: "Mark returned" }));
    expect(api.updateShipment).toHaveBeenLastCalledWith(1, { returned: true });
  });

  it("without postage typed, the cost is not sent; no email without the buyer's address", async () => {
    renderPage("/mtg/shipments?shipment=2");
    const aside = await screen.findByRole("complementary", { name: "Shipment detail" });
    await waitFor(() => expect(aside).toHaveTextContent("#88 409 118"));
    expect(aside).toHaveTextContent("CardTrader Zero · No tracking");
    expect(within(aside).queryByRole("link", { name: "Email buyer" })).toBeNull();
    await userEvent.type(within(aside).getByLabelText("Carrier"), "GLS");
    await userEvent.click(within(aside).getByRole("button", { name: "Save" }));
    expect(api.updateShipment).toHaveBeenCalledWith(2, { carrier: "GLS", tracking_code: "", note: "" });
  });

  it("a delivered parcel has no Mark delivered", async () => {
    vi.mocked(api.getShipments).mockResolvedValue(page({
      tab: "delivered",
      results: [shipment({ status: "delivered", delivered_at: "2026-11-12T10:00:00Z" })],
    }));
    renderPage("/mtg/shipments?tab=delivered&shipment=1");
    const aside = await screen.findByRole("complementary", { name: "Shipment detail" });
    await waitFor(() => expect(aside).toHaveTextContent("Delivered12 Nov 2026"));
    expect(within(aside).queryByRole("button", { name: "Mark delivered" })).toBeNull();
    expect(within(aside).getByRole("button", { name: "Mark returned" })).toBeInTheDocument();
    // Marked delivered by mistake: undone from here, back in transit.
    await userEvent.click(within(aside).getByRole("button", { name: "Mark not delivered" }));
    expect(api.updateShipment).toHaveBeenLastCalledWith(1, { delivered: false });
  });

  it("a returned parcel: its date, the recorded postage and note prefilled and saved", async () => {
    vi.mocked(api.getShipments).mockResolvedValue(page({
      tab: "returned",
      results: [shipment({ status: "returned", returned_at: "2026-11-20T10:00:00Z", postage_cost: "3.10", note: "Refused at the door" })],
    }));
    renderPage("/mtg/shipments?tab=returned&shipment=1");
    const aside = await screen.findByRole("complementary", { name: "Shipment detail" });
    await waitFor(() => expect(aside).toHaveTextContent("Returned20 Nov 2026"));
    expect(within(aside).queryByRole("button", { name: "Mark returned" })).toBeNull();
    expect(within(aside).queryByRole("button", { name: "Mark not delivered" })).toBeNull();
    expect(within(aside).getByLabelText("Postage cost (€)")).toHaveValue("3.10");
    const note = within(aside).getByLabelText("Note");
    expect(note).toHaveValue("Refused at the door");
    await userEvent.clear(note);
    await userEvent.type(note, "Resend");
    await userEvent.click(within(aside).getByRole("button", { name: "Save" }));
    // The postage didn't change: not sent.
    expect(api.updateShipment).toHaveBeenCalledWith(1, { carrier: "Poste Italiane", tracking_code: "CA22109934IT", note: "Resend" });
  });

  it("the sidebar marks Shipments", async () => {
    renderPage("/mtg/shipments");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByRole("link", { name: "Shipments" })).toHaveAttribute("aria-current", "page");
  });
});
