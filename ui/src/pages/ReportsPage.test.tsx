import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useShownUrl } from "@/test/location";
import * as reports from "../api/reports";
import type { Report } from "../api/reports";
import { mockMe, renderWithRoutes, stubGames } from "../test/renderPage";
import ReportsPage, { rangeDates } from "./ReportsPage";

vi.mock("../api/account");
vi.mock("../api/reports", async (importOriginal) => {
  const real = await importOriginal<typeof import("../api/reports")>();
  return { ...real, getReport: vi.fn() };
});

function report(over: Partial<Report> = {}, kpis: Partial<Report["kpis"]> = {}): Report {
  return {
    range: { from: "2026-10-25", to: "2026-11-23", prev_from: "2026-09-25", prev_to: "2026-10-24" },
    kpis: {
      net_sales: "11420.00", net_sales_prev: "10000.00", gross_profit: "4168.30", profit_coverage_pct: "82.4",
      orders: 261, avg_basket: "43.77", fees: "744.60", postage: "1001.40",
      cost_of_goods: "5000.00", net_profit: "5418.60", ...kpis,
    },
    weeks: [
      { week_start: "2026-10-19", net_sales: "1200.00", profit: "400.00" },
      { week_start: "2026-10-26", net_sales: "2600.00", profit: "900.00" },
      { week_start: "2026-11-02", net_sales: "2400.00", profit: "-50.00" },
      { week_start: "2026-11-09", net_sales: "2700.00", profit: null },
      { week_start: "2026-11-16", net_sales: "2520.00", profit: "1000.00" },
    ],
    by_market: [
      { market: "cm", share_pct: "68.0", net_sales: "7765.60", orders: 180, fees: "520.10", margin_pct: "36.0" },
      { market: "ct", share_pct: "32.0", net_sales: "3654.40", orders: 81, fees: "224.50", margin_pct: null },
    ],
    by_set: [
      { name: "Modern Horizons 2", code: "MH2", game: "mtg", units: 1840, net_sales: "2143.00", profit: "812.00", margin_pct: "37.9", days_to_sell: 19.4 },
      { name: "Scarlet & Violet 151", code: "MEW", game: "pokemon", units: 3120, net_sales: "1422.00", profit: "941.00", margin_pct: "66.2", days_to_sell: null },
      { name: "Dominaria United", code: "DMU", game: "mtg", units: 96, net_sales: "942.00", profit: null, margin_pct: null, days_to_sell: 27 },
    ],
    by_country: [
      { code: "DE", orders: 101, share_pct: "38.7" },
      { code: "IT", orders: 60, share_pct: "23.0" },
      { code: "", orders: 4, share_pct: "1.5" },
    ],
    ...over,
  };
}

function Search() {
  return <output data-testid="search">{useShownUrl().search}</output>;
}

function show(path = "/mtg/reports") {
  stubGames();
  return renderWithRoutes({ "/$game/reports": <><ReportsPage /><Search /></> }, path);
}

const lastCall = () => vi.mocked(reports.getReport).mock.lastCall?.[0];
const lastTable = () => vi.mocked(reports.getReport).mock.lastCall?.[1];

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date("2026-11-23T10:00:00Z"));
  vi.mocked(reports.getReport).mockResolvedValue(report());
  mockMe();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("rangeDates", () => {
  it("ends every preset today", () => {
    expect(rangeDates("30d", "2026-11-23")).toEqual({ from: "2026-10-25", to: "2026-11-23" });
    expect(rangeDates("quarter", "2026-11-23")).toEqual({ from: "2026-10-01", to: "2026-11-23" });
    expect(rangeDates("ytd", "2026-11-23")).toEqual({ from: "2026-01-01", to: "2026-11-23" });
    expect(rangeDates("12m", "2026-11-23")).toEqual({ from: "2025-11-24", to: "2026-11-23" });
  });
});

describe("ReportsPage", () => {
  it("asks for the last 30 days of the game of the path, every market, by default", async () => {
    show();
    await screen.findByRole("heading", { name: "Reports" });
    await screen.findByText("€11,420");
    expect(lastCall()).toEqual({ from: "2026-10-25", to: "2026-11-23", game: "mtg", market: "" });
    expect(screen.getByRole("link", { name: "Last 30 days" })).toHaveAttribute("aria-current", "true");
    expect(await screen.findByText("25 Oct – 23 Nov 2026 · Magic: The Gathering · net of market fees")).toBeInTheDocument();
    expect(screen.queryByRole("combobox", { name: "Game" })).toBeNull(); // chosen in the layout, never all games
  });

  it("shows the key figures", async () => {
    show();
    const kpis = await screen.findByRole("region", { name: "Key figures" });
    await within(kpis).findByText("€11,420");
    expect(within(kpis).getByText("▲ +14.2% vs previous period")).toHaveAttribute("data-tone", "ok");
    expect(within(kpis).getByText("€4,168")).toBeInTheDocument();
    expect(within(kpis).getByText("36.5% of net sales · no cost on 18% of sales, counted €0")).toBeInTheDocument();
    expect(within(kpis).getByText("261")).toBeInTheDocument();
    expect(within(kpis).getByText("avg. basket €43.77")).toBeInTheDocument();
    expect(within(kpis).getByText("€1,746.00")).toBeInTheDocument();
    expect(within(kpis).getByText("market fees €744.60 · postage €1,001.40")).toBeInTheDocument();
    expect(within(kpis).getByText("€5,418.60")).toBeInTheDocument();
    expect(within(kpis).getByText("after postage and €5,000.00 of item costs · no cost counted €0"))
      .toBeInTheDocument();
  });

  it("shows the net profit without item costs", async () => {
    vi.mocked(reports.getReport).mockResolvedValue(report({}, {
      net_sales: "8.40", gross_profit: "8.40", profit_coverage_pct: "0.0", postage: "3.30", cost_of_goods: "0.00", net_profit: "5.10",
    }));
    show();
    const kpis = await screen.findByRole("region", { name: "Key figures" });
    expect(within(kpis).getByText("€5.10")).toBeInTheDocument();
    expect(within(kpis).getByText("after postage · no cost counted €0")).toBeInTheDocument();
  });

  it("shows fees under one euro in cents", async () => {
    vi.mocked(reports.getReport).mockResolvedValue(report({}, { fees: "0.23", postage: "0.00" }));
    show();
    const kpis = await screen.findByRole("region", { name: "Key figures" });
    expect(within(kpis).getByText("€0.23")).toBeInTheDocument();
    expect(within(kpis).getByText("market fees €0.23 · postage €0.00")).toBeInTheDocument();
  });

  it("marks a drop of the net sales and a profit without costs", async () => {
    vi.mocked(reports.getReport).mockResolvedValue(report({}, { net_sales_prev: "12000.00", gross_profit: null, profit_coverage_pct: null }));
    show();
    expect(await screen.findByText("▼ −4.8% vs previous period")).toHaveAttribute("data-tone", "danger");
    expect(screen.getByText("no sales")).toBeInTheDocument();
  });

  it("draws the weekly chart with its table", async () => {
    show();
    const figure = await screen.findByRole("figure", { name: /5 weeks, net sales between €1,200 and €2,700, gross profit between −€50 and €1,000/ });
    expect(figure.querySelectorAll("[data-series=net_sales]")).toHaveLength(5);
    expect(figure.querySelectorAll("[data-series=profit]")).toHaveLength(5);
    const table = within(figure).getByRole("table");
    expect(within(table).getByRole("row", { name: /W45 · 2 Nov 2026 €2,400.00 −€50.00/ })).toBeInTheDocument();
    expect(within(table).getByRole("row", { name: /W46 · 9 Nov 2026 €2,700.00 —/ })).toBeInTheDocument();
  });

  it("splits the sales by market", async () => {
    show();
    const section = await screen.findByRole("region", { name: "By market" });
    expect(within(section).getByRole("img", { name: "Net sales split: Cardmarket 68%, CardTrader 32%" })).toBeInTheDocument();
    expect(within(section).getByText("68% of sales")).toBeInTheDocument();
    expect(within(section).getByText("€7,766")).toBeInTheDocument();
    expect(within(section).getByText("€520.10")).toBeInTheDocument();
    expect(within(section).getByText("—")).toBeInTheDocument(); // CardTrader's margin is unknown
  });

  it("lists the profit by set with the CSV download of the same period", async () => {
    show("/pokemon/reports?range=quarter&market=ct");
    const section = await screen.findByRole("region", { name: "Profit by set" });
    await within(section).findByText("Modern Horizons 2");
    expect(within(section).getByRole("row", { name: /Modern Horizons 2 MH2 1,840 €2,143 €812 37.9% 19/ })).toBeInTheDocument();
    expect(within(section).getByRole("row", { name: /Dominaria United DMU 96 €942 — — 27/ })).toBeInTheDocument();
    expect(within(section).getByRole("link", { name: "Download CSV" })).toHaveAttribute(
      "href", "/api/reports/sets.csv?from=2026-10-01&to=2026-11-23&game=pokemon&market=ct",
    );
  });

  it("downloads the sets CSV from the backend's plain link, with the period and market", async () => {
    show("/mtg/reports?range=quarter&market=cm");
    const link = await screen.findByRole("link", { name: "Download CSV" });
    expect(link).toHaveAttribute("download");
    expect(link).toHaveAttribute("href", "/api/reports/sets.csv?from=2026-10-01&to=2026-11-23&game=mtg&market=cm");
  });

  it("sorts the sets by profit, beside the page's range and market", async () => {
    const user = userEvent.setup();
    show("/pokemon/reports?range=quarter&market=ct");
    const section = await screen.findByRole("region", { name: "Profit by set" });
    await user.click(await within(section).findByRole("button", { name: /^Profit, / }));
    await user.click(await screen.findByRole("button", { name: "Descending" }));
    await waitFor(() => expect(reports.getReport).toHaveBeenLastCalledWith(
      { from: "2026-10-01", to: "2026-11-23", game: "pokemon", market: "ct" }, new URLSearchParams("ordering=-profit"),
    ));
    expect(screen.getByTestId("search")).toHaveTextContent("?range=quarter&market=ct&ordering=-profit");
  });

  it("filters the sets by name and margin; the CSV link stays unfiltered; no sets keep the headers and chips", async () => {
    const user = userEvent.setup();
    show("/mtg/reports?set=zzz");
    vi.mocked(reports.getReport).mockResolvedValue(report({ by_set: [] }));
    const section = await screen.findByRole("region", { name: "Profit by set" });
    await user.click(await within(section).findByRole("button", { name: /^Margin, / }));
    await user.type(await screen.findByLabelText("Min"), "20");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(lastTable()?.toString()).toBe("set=zzz&margin_min=20"));
    expect(await within(section).findByText("No sets.")).toBeInTheDocument();
    expect(within(section).getByRole("button", { name: /^Set, / })).toBeInTheDocument();
    expect(screen.getByText("Set: zzz")).toBeInTheDocument();
    expect(within(section).getByRole("link", { name: "Download CSV" })).toHaveAttribute(
      "href", "/api/reports/sets.csv?from=2026-10-25&to=2026-11-23&game=mtg",
    );
  });

  it("lists the orders by country", async () => {
    show();
    const section = await screen.findByRole("region", { name: "Orders by country" });
    expect(within(section).getByText("Germany")).toBeInTheDocument();
    expect(within(section).getByText("39%")).toBeInTheDocument();
    expect(within(section).getByText("Unknown")).toBeInTheDocument();
  });

  it("changes the period from the range tabs", async () => {
    const user = userEvent.setup();
    show();
    await screen.findByText("€11,420");
    await user.click(screen.getByRole("link", { name: "Year to date" }));
    expect(screen.getByTestId("search")).toHaveTextContent("?range=ytd");
    expect(lastCall()).toMatchObject({ from: "2026-01-01", to: "2026-11-23" });
  });

  it("takes a custom period from the date fields", async () => {
    show("/mtg/reports?range=custom&from=2026-06-01&to=2026-06-30");
    await screen.findByText("€11,420");
    expect(lastCall()).toMatchObject({ from: "2026-06-01", to: "2026-06-30" });
    expect(screen.getByLabelText("From")).toHaveValue("2026-06-01");
    expect(screen.getByLabelText("To")).toHaveValue("2026-06-30");
  });

  it("an invalid range or market is ignored: the last 30 days, every market", async () => {
    show("/mtg/reports?range=x&market=zz");
    await screen.findByText("€11,420");
    expect(screen.getByRole("link", { name: "Last 30 days" })).toHaveAttribute("aria-current", "true");
    expect(lastCall()).toMatchObject({ from: "2026-10-25", to: "2026-11-23", market: "" });
  });

  it("an impossible custom date is ignored: the last 30 days", async () => {
    show("/mtg/reports?range=custom&from=2026-13-40&to=2026-11-23");
    await screen.findByText("€11,420");
    expect(lastCall()).toMatchObject({ from: "2026-10-25", to: "2026-11-23" });
    expect(screen.getByLabelText("From")).toHaveValue("2026-10-25");
  });

  it("filters by market in the URL", async () => {
    const user = userEvent.setup();
    show("/pokemon/reports");
    await screen.findByText("€11,420");
    await user.click(screen.getByRole("radio", { name: /CardTrader/ }));
    expect(lastCall()).toMatchObject({ game: "pokemon", market: "ct" });
    expect(screen.getByTestId("search")).toHaveTextContent("?market=ct");
  });

  it("prints the page from Export PDF", async () => {
    const print = vi.fn();
    vi.stubGlobal("print", print);
    show();
    await screen.findByText("€11,420");
    await userEvent.click(screen.getByRole("button", { name: "Export PDF" }));
    expect(print).toHaveBeenCalled();
  });

  it("says so when there are no orders in the period", async () => {
    vi.mocked(reports.getReport).mockResolvedValue(
      report({ weeks: [], by_market: [], by_set: [], by_country: [] }, { orders: 0, net_sales: "0.00", net_sales_prev: "0.00", gross_profit: null }),
    );
    show();
    expect(await screen.findByRole("heading", { name: "No orders in this period" })).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Key figures" })).not.toBeInTheDocument();
  });
});
