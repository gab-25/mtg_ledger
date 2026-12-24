import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as collection from "../api/collection";
import type { Collection } from "../api/collection";
import * as orders from "../api/orders";
import * as overview from "../api/overview";
import type { Overview } from "../api/overview";
import type { Orders } from "../api/orders";
import * as sale from "../api/sale";
import type { Listings } from "../api/sale";
import { renderWithRoutes, stubGames } from "../test/renderPage";
import OverviewPage from "./OverviewPage";

vi.mock("../api/collection");
vi.mock("../api/orders");
vi.mock("../api/overview");
vi.mock("../api/sale");

function collectionData(stats: Partial<Collection["stats"]> = {}): Collection {
  return {
    results: [], count: 0, page: 1, num_pages: 1, sets: [], categories: [], filtered: false, view: "all",
    views: { all: 0, below_market: 0, not_listed: 0, stale: 0, bulk: 0 },
    stats: {
      total: 1234, unique: 512, for_sale: 234, cost_value: null, below_market: 0, not_listed: 0, stale: 0, value_on_sale: "4321.60",
      ...stats,
    },
  };
}

function ordersData(stats: Partial<Orders["stats"]> = {}, synced: string | null = null): Orders {
  return {
    tab: "to_ship", market: "", tabs: [], results: [], orders_synced_at: synced,
    stats: { to_ship: 3, items_to_ship: 7, shipped_month: 12, revenue_month: "845.20", shipped_today: 0, ...stats },
  };
}

function listingsData(stats: Partial<Listings["stats"]> = {}): Listings {
  const zero = { active: 0, value: "0.00", sold_month: 0, to_publish: 0, paused: 0, error: 0, below_market: 0 };
  return { status: "", below_market: false, market: "", by_market: { cm: zero, ct: zero }, results: [], stats: { ...zero, active: 40, value: "980.40", sold_month: 9, to_publish: 2, ...stats } };
}

const WEEKS = [
  "2026-08-31", "2026-09-07", "2026-09-14", "2026-09-21", "2026-09-28", "2026-10-05",
  "2026-10-12", "2026-10-19", "2026-10-26", "2026-11-02", "2026-11-09", "2026-11-16",
].map((week_start, i) => ({ week_start, total: String(100 * (i + 1)) + ".00" }));

function overviewData(data: Partial<Overview> = {}): Overview {
  return {
    revenue_weeks: WEEKS, revenue_30d: "1118.00", revenue_prev_30d: "1000.00", orders_30d: 24, avg_basket_30d: "46.58",
    gross_profit_30d: "412.50", net_sales: "1050.00", gross_margin_pct: "39.3",
    stock_by_set: [
      { code: "MH2", name: "Modern Horizons 2", value: "4321.60" },
      { code: "LTR", name: "The Lord of the Rings", value: "2160.80" },
    ],
    ...data,
  };
}

function renderOverview(path = "/mtg/overview") {
  stubGames();
  return renderWithRoutes({ "/$game/overview": <OverviewPage /> }, path);
}

beforeEach(() => {
  vi.mocked(overview.getOverview).mockResolvedValue(overviewData());
  vi.mocked(collection.getCollection).mockResolvedValue(collectionData());
  vi.mocked(orders.getOrders).mockResolvedValue(ordersData());
  vi.mocked(sale.getListings).mockResolvedValue(listingsData());
});

describe("OverviewPage", () => {
  it("asks the endpoints for the game in the URL", async () => {
    renderOverview("/pokemon/overview");
    await screen.findByRole("heading", { name: "Overview" });
    expect(overview.getOverview).toHaveBeenCalledWith("pokemon", { period: "", market: "" });
    expect(collection.getCollection).toHaveBeenCalledWith("pokemon", new URLSearchParams());
    expect(sale.getListings).toHaveBeenCalledWith("pokemon", new URLSearchParams());
    expect(orders.getOrders).toHaveBeenCalledWith(new URLSearchParams());
    expect(await screen.findByText("Pokémon · EUR")).toHaveTextContent(/^\w+day \d+ \w+ · Pokémon · EUR$/);
  });

  it("always one game, chosen in the layout: no game select nor All games in the page", async () => {
    renderOverview("/mtg/overview?all=1"); // an old link: ?all is ignored
    await screen.findByRole("heading", { name: "Overview" });
    expect(overview.getOverview).toHaveBeenCalledWith("mtg", { period: "", market: "" });
    expect(screen.queryByRole("combobox", { name: "Game" })).toBeNull();
    expect(screen.queryByText(/All games/)).toBeNull();
  });

  it("shows the key figures with the change against the previous 30 days", async () => {
    renderOverview();
    expect(await screen.findByText("Magic: The Gathering · EUR")).toBeInTheDocument();
    const kpis = screen.getByRole("region", { name: "Key figures" });
    expect(within(kpis).getByText("Revenue · 30d")).toBeInTheDocument();
    expect(within(kpis).getByText("€1,118")).toBeInTheDocument();
    expect(within(kpis).getByText("▲ +11.8% vs previous 30d")).toHaveAttribute("data-tone", "ok");
    expect(within(kpis).getByText("€413")).toBeInTheDocument();
    expect(within(kpis).getByText("39.3% margin")).toBeInTheDocument();
    expect(within(kpis).getByText("Orders")).toBeInTheDocument();
    expect(within(kpis).getByText("24")).toBeInTheDocument();
    expect(within(kpis).getByText("avg. basket €46.58")).toBeInTheDocument();
    expect(within(kpis).getByText("Value on sale")).toBeInTheDocument();
    expect(within(kpis).getByText("€4,322")).toBeInTheDocument();
    expect(within(kpis).getByText("at your listing prices")).toBeInTheDocument();
    expect(within(kpis).queryByText(/Stock value|week/)).not.toBeInTheDocument();
  });

  it("shows a revenue drop, and no profit without costs", async () => {
    vi.mocked(overview.getOverview).mockResolvedValue(
      overviewData({ revenue_30d: "900.00", revenue_prev_30d: "1000.00", gross_profit_30d: null }),
    );
    renderOverview();
    const kpis = await screen.findByRole("region", { name: "Key figures" });
    expect(within(kpis).getByText("▼ −10.0% vs previous 30d")).toHaveAttribute("data-tone", "danger");
    expect(within(kpis).getByText("—")).toBeInTheDocument();
    expect(within(kpis).getByText("no sales")).toBeInTheDocument();
  });

  it("has no change without a previous period", async () => {
    vi.mocked(overview.getOverview).mockResolvedValue(overviewData({ revenue_prev_30d: null, revenue_30d: null }));
    renderOverview();
    const kpis = await screen.findByRole("region", { name: "Key figures" });
    expect(within(kpis).queryByText(/vs previous 30d/)).not.toBeInTheDocument();
    expect(within(kpis).getByText("€0")).toBeInTheDocument();
  });

  it("draws the revenue by week", async () => {
    renderOverview();
    const chart = await screen.findByRole("region", { name: "Revenue by week" });
    const img = within(chart).getByRole("img", { name: /^Weekly revenue, last 12 weeks \(W36–W47\), between €100 and €1,200/ });
    const bars = img.querySelectorAll("[data-week]");
    expect(bars).toHaveLength(12);
    expect(bars[11]).toHaveStyle({ height: "100%" });
    expect(bars[5]).toHaveStyle({ height: "50%" });
    expect(within(chart).getByText("W36")).toBeInTheDocument();
    expect(within(chart).getByText("W47")).toBeInTheDocument();
  });

  it("shows the value on sale by set of the game, as the server ranks them", async () => {
    renderOverview();
    const panel = await screen.findByRole("region", { name: "Value on sale by set" });
    const rows = within(panel).getAllByRole("listitem");
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent("Modern Horizons 2€4,322");
    expect(rows[1]).toHaveTextContent("The Lord of the Rings€2,161");
    expect(panel).toHaveTextContent("At your listing prices.");
    expect(panel).not.toHaveTextContent(/trend/i);
    expect(screen.queryByRole("region", { name: "Stock value by game" })).toBeNull();
  });

  it("has no market movers", async () => {
    renderOverview();
    await screen.findByRole("region", { name: "Revenue by week" });
    expect(screen.queryByRole("region", { name: /movers/i })).not.toBeInTheDocument();
    expect(screen.queryByText(/trend/i)).not.toBeInTheDocument();
  });

  it("lists what needs attention, with links", async () => {
    vi.mocked(collection.getCollection).mockResolvedValue(collectionData({ below_market: 312, not_listed: 1174, stale: 1 }));
    renderOverview();
    const attention = await screen.findByRole("region", { name: "Needs attention" });
    const ship = within(attention).getByRole("link", { name: /3 orders to pack/ });
    expect(ship).toHaveAttribute("href", "/mtg/shipments");
    expect(ship).toHaveTextContent("7 cards to pick, orders never synced");
    expect(ship).toHaveTextContent("Pick & pack");
    expect(within(attention).getByRole("link", { name: /2 listings to publish/ })).toHaveAttribute(
      "href", "/mtg/sale?status=to_publish",
    );
    const below = within(attention).getByRole("link", { name: /312 listings below market/ });
    expect(below).toHaveAttribute("href", "/mtg/sale?below_market=1");
    expect(below).toHaveTextContent("Priced under their market price");
    const unlisted = within(attention).getByRole("link", { name: /1,174 SKUs not listed/ });
    expect(unlisted).toHaveAttribute("href", "/mtg/inventory?view=not_listed");
    expect(unlisted).toHaveTextContent("List all");
    expect(within(attention).getByRole("link", { name: /1 SKU stale over 90 days/ })).toHaveAttribute("href", "/mtg/inventory?view=stale");
  });

  it("says how long the oldest order to pack has waited", async () => {
    const hours = (h: number) => new Date(Date.now() - h * 3600 * 1000).toISOString();
    const row = { paid_at: hours(2) } as Orders["results"][number];
    vi.mocked(orders.getOrders).mockResolvedValue({ ...ordersData(), results: [row, { ...row, paid_at: hours(5) }, { ...row, paid_at: null }] });
    renderOverview();
    const attention = await screen.findByRole("region", { name: "Needs attention" });
    expect(within(attention).getByRole("link", { name: /3 orders to pack/ })).toHaveTextContent(/oldest paid 5\shours ago/);
  });

  it("only lists real conditions", async () => {
    vi.mocked(orders.getOrders).mockResolvedValue(ordersData({ to_ship: 0, items_to_ship: 0 }));
    vi.mocked(sale.getListings).mockResolvedValue(listingsData({ to_publish: 1 }));
    vi.mocked(collection.getCollection).mockResolvedValue(collectionData({ total: 5, for_sale: 5, not_listed: 0 }));
    renderOverview();
    const attention = await screen.findByRole("region", { name: "Needs attention" });
    expect(within(attention).getAllByRole("link")).toHaveLength(1);
    expect(within(attention).getByRole("link", { name: /1 listing to publish/ })).toBeInTheDocument();
  });

  it("says when nothing needs attention", async () => {
    vi.mocked(orders.getOrders).mockResolvedValue(ordersData({ to_ship: 0, items_to_ship: 0 }));
    vi.mocked(sale.getListings).mockResolvedValue(listingsData({ to_publish: 0 }));
    vi.mocked(collection.getCollection).mockResolvedValue(collectionData({ total: null, unique: 0, value_on_sale: null, for_sale: 0 }));
    renderOverview();
    const attention = await screen.findByRole("region", { name: "Needs attention" });
    expect(within(attention).getByText("Nothing needs attention.")).toBeInTheDocument();
  });

  it("shows when orders were imported", async () => {
    vi.mocked(orders.getOrders).mockResolvedValue(ordersData({}, new Date(Date.now() - 3 * 3600 * 1000).toISOString()));
    renderOverview();
    const attention = await screen.findByRole("region", { name: "Needs attention" });
    expect(within(attention).getByRole("link", { name: /3 orders to pack/ })).toHaveTextContent(/synced 3\shours ago/);
  });

  it("reads the game, market and period from the URL", async () => {
    renderOverview("/pokemon/overview?market=ct&period=qtd");
    expect(await screen.findByText(/Pokémon · EUR/)).toBeInTheDocument();
    expect(overview.getOverview).toHaveBeenCalledWith("pokemon", { period: "qtd", market: "ct" });
    expect(screen.getByRole("radio", { name: "QTD" })).toBeChecked();
    expect(screen.getByRole("radio", { name: /CardTrader/ })).toBeChecked();
    const kpis = screen.getByRole("region", { name: "Key figures" });
    expect(within(kpis).getByText("Revenue · QTD")).toBeInTheDocument();
    expect(within(kpis).getByText("▲ +11.8% vs previous period")).toBeInTheDocument();
  });

  it("an invalid period or market is ignored: 30D, every market", async () => {
    renderOverview("/mtg/overview?period=x&market=zz");
    await screen.findByRole("region", { name: "Key figures" });
    expect(overview.getOverview).toHaveBeenLastCalledWith("mtg", { period: "", market: "" });
    expect(screen.getByRole("radio", { name: "30D" })).toBeChecked();
    expect(screen.getByRole("radio", { name: "All markets" })).toBeChecked();
  });

  it("changes the period and the market", async () => {
    renderOverview();
    await screen.findByRole("region", { name: "Key figures" });
    await userEvent.click(screen.getByRole("radio", { name: "7D" }));
    expect(await screen.findByText("Revenue · 7d")).toBeInTheDocument();
    expect(overview.getOverview).toHaveBeenLastCalledWith("mtg", { period: "7d", market: "" });
    await userEvent.click(screen.getByRole("radio", { name: /Cardmarket/ }));
    await vi.waitFor(() => expect(overview.getOverview).toHaveBeenLastCalledWith("mtg", { period: "7d", market: "cm" }));
    await userEvent.click(screen.getByRole("radio", { name: "30D" }));
    await vi.waitFor(() => expect(overview.getOverview).toHaveBeenLastCalledWith("mtg", { period: "", market: "cm" }));
  });

  describe("with the period figures, sell-through and alerts", () => {
    const split = WEEKS.map((w, i) => ({ ...w, singles: String(80 * (i + 1)), sealed: String(20 * (i + 1)) }));
    beforeEach(() => {
      vi.mocked(overview.getOverview).mockResolvedValue(overviewData({
        period: "30d", revenue: "2000.00", revenue_prev: "2500.00", orders: 40, avg_basket: "50.00", gross_profit: "500.00", gross_margin_pct: "25.0",
        sell_through: "14.2", sell_through_prev: "14.8", revenue_weeks: split,
        alerts: [
          { kind: "orders_to_pack", title: "37 orders to pack", sub: "9 due today, oldest paid 52 h ago", href: "/mtg/shipments", tone: "warn" },
          { kind: "below_market", title: "312 listings below market", sub: "Priced under their market price", href: "/mtg/sale?below_market=1", tone: "danger" },
          { kind: "location_full", title: "Box B3 almost full", sub: "1,940 / 2,000 slots used", href: "/mtg/inventory?location=B3", tone: "off" },
        ],
      }));
    });

    it("shows the KPIs of the period, with the sell-through in place of the stock value", async () => {
      renderOverview();
      const kpis = await screen.findByRole("region", { name: "Key figures" });
      expect(within(kpis).getByText("€2,000")).toBeInTheDocument();
      expect(within(kpis).getByText("▼ −20.0% vs previous 30d")).toHaveAttribute("data-tone", "danger");
      expect(within(kpis).getByText("€500")).toBeInTheDocument();
      expect(within(kpis).getByText("25.0% margin")).toBeInTheDocument();
      expect(within(kpis).getByText("40")).toBeInTheDocument();
      expect(within(kpis).getByText("avg. basket €50.00")).toBeInTheDocument();
      expect(within(kpis).getByText("Sell-through")).toBeInTheDocument();
      expect(within(kpis).getByText("14.2%")).toBeInTheDocument();
      expect(within(kpis).getByText("▼ −0.6 pt · stock grows faster than sales")).toHaveAttribute("data-tone", "danger");
      expect(within(kpis).queryByText("Value on sale")).not.toBeInTheDocument();
      // Nothing left to compute in the page: the counters are not fetched.
      expect(collection.getCollection).not.toHaveBeenCalled();
      expect(orders.getOrders).not.toHaveBeenCalled();
      expect(sale.getListings).not.toHaveBeenCalled();
    });

    it("stacks singles and sealed in the weekly bars, with a legend", async () => {
      renderOverview();
      const chart = await screen.findByRole("region", { name: "Revenue by week" });
      expect(within(chart).getByRole("group", { name: "Legend" })).toHaveTextContent("SinglesSealed");
      const img = within(chart).getByRole("img", { name: /^Weekly revenue, singles and sealed, last 12 weeks/ });
      const bars = img.querySelectorAll("[data-week]");
      expect(bars[11]).toHaveStyle({ height: "100%" });
      expect(bars[11].querySelector("[data-segment=singles]")).toHaveStyle({ height: "80%" });
      expect(bars[11].querySelector("[data-segment=sealed]")).toHaveStyle({ height: "20%" });
      expect(within(chart).getByRole("table", { hidden: true })).toHaveTextContent("W47€960€240€1,200");
      await userEvent.hover(bars[5]);
      expect(within(chart).getByRole("status")).toHaveTextContent("W41 · €600Singles €480 · Sealed €120");
    });

    it("lists the alerts of the server", async () => {
      renderOverview();
      const attention = await screen.findByRole("region", { name: "Needs attention" });
      const links = within(attention).getAllByRole("link");
      expect(links).toHaveLength(3);
      expect(links[0]).toHaveAttribute("href", "/mtg/shipments");
      expect(links[0]).toHaveTextContent("37 orders to pack9 due today, oldest paid 52 h agoPick & pack");
      expect(links[1]).toHaveAttribute("href", "/mtg/sale?below_market=1");
      expect(links[1]).toHaveTextContent("Review");
      expect(links[2]).toHaveTextContent("Box B3 almost full1,940 / 2,000 slots usedLocations");
      expect(attention.querySelectorAll("[data-tone]")[1]).toHaveAttribute("data-tone", "danger");
    });
  });

  it("shows a load error", async () => {
    vi.mocked(overview.getOverview).mockRejectedValue(new Error("Boom"));
    renderOverview();
    expect(await screen.findByText("Boom")).toBeInTheDocument();
  });
});
