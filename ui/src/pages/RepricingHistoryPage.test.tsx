import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../api/repricing";
import type { Run } from "../api/repricing";
import { useShownUrl } from "@/test/location";
import { mockMe, renderPage } from "../test/renderPage";

vi.mock("../api/account");
vi.mock("../api/repricing");

/** The URL on screen. */
function Probe() {
  const { pathname, search } = useShownUrl();
  return <output data-testid="location">{pathname + search}</output>;
}

const run = (over: Partial<Run> = {}): Run => ({
  id: 7, started_at: "2026-11-20T10:58:00Z", finished_at: "2026-11-20T10:58:04Z", trigger: "manual", dry_run: false,
  changes: 486, raised: 173, lowered: 313, value_delta: "1212.40", blocked: 37, ...over,
});

describe("RepricingHistoryPage", () => {
  beforeEach(() => {
    localStorage.clear();
    mockMe();
  });

  it("lists the runs: when, trigger, changes, raised, lowered, value delta, blocked", async () => {
    vi.mocked(api.getRuns).mockResolvedValue({
      results: [run(), run({ id: 6, trigger: "sync", started_at: "2026-11-19T08:00:00Z", changes: 3, raised: 0, lowered: 3, value_delta: "-4.50", blocked: 0 })],
    });
    renderPage("/mtg/repricing/history");
    expect(await screen.findByRole("heading", { level: 1, name: "Repricing history" })).toBeInTheDocument();
    expect(document.title).toBe("Repricing history · MTG Ledger");
    expect(screen.getByRole("link", { name: "← Repricing rules" })).toHaveAttribute("href", "/mtg/repricing");
    const rows = within(screen.getByRole("region", { name: "Runs" })).getAllByRole("row");
    expect(rows[0]).toHaveTextContent("WhenTriggerChangesRaisedLoweredValue deltaBlocked");
    expect(rows[1]).toHaveTextContent("20 Nov 2026 11:58Run now486173313+€1,212.4037");
    expect(within(rows[1]).getByRole("link", { name: "20 Nov 2026 11:58" })).toHaveAttribute("href", "/mtg/repricing/history/7");
    expect(within(rows[1]).getByText("+€1,212.40")).toHaveAttribute("data-tone", "ok");
    expect(rows[2]).toHaveTextContent("19 Nov 2026 09:00Before sync303−€4.500");
    expect(within(rows[2]).getByText("−€4.50")).toHaveAttribute("data-tone", "bad");
  });

  it("without runs it says how to start one", async () => {
    vi.mocked(api.getRuns).mockResolvedValue({ results: [] });
    renderPage("/mtg/repricing/history");
    expect(await screen.findByText("No runs yet: press Run now on the rules page.")).toBeInTheDocument();
  });

  it("a run's page shows its figures and the changes, paged", async () => {
    vi.mocked(api.getRun).mockResolvedValue({
      ...run({ trigger: "adhoc" }),
      results: [{ listing_id: 9, item_id: 90, name: "Mana Crypt", set_code: "EMA", condition: "NM", language: "EN", foil: false,
        market: "cm", from: "159.00", to: "164.60", rule: "High value: match trend", floor_rule: null, blocked_by_floor: false }],
      count: 486, page: 1, num_pages: 10,
    });
    renderPage("/mtg/repricing/history/7");
    expect(await screen.findByRole("heading", { level: 1, name: "Run of 20 Nov 2026 11:58" })).toBeInTheDocument();
    expect(api.getRun).toHaveBeenCalledWith(7, new URLSearchParams());
    expect(screen.getByText("Bulk reprice")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "← Repricing history" })).toHaveAttribute("href", "/mtg/repricing/history");
    const figures = screen.getByLabelText("Run figures");
    expect(figures).toHaveTextContent("Changes486Raised173Lowered313Value delta+€1,212.40Blocked by floors37");
    const rows = within(screen.getByRole("region", { name: "Changes" })).getAllByRole("row");
    expect(rows[1]).toHaveTextContent("Mana CryptEMA · NM · ENCM€159.00€164.60High value: match trend");
    expect(screen.getByText("Showing 1 of 486")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Next" })).toHaveAttribute("href", "/mtg/repricing/history/7?page=2");
  });
});

describe("URL", () => {
  beforeEach(() => mockMe());

  it("a run that is not a number is Not found, inside the layout", async () => {
    renderPage("/mtg/repricing/history/abc");
    expect(await screen.findByRole("heading", { name: "Not found" })).toBeInTheDocument();
    expect(screen.getByRole("navigation", { name: "Main navigation" })).toBeInTheDocument();
    expect(api.getRun).not.toHaveBeenCalled();
  });

  it("a bad page and unknown params are dropped from a run's URL", async () => {
    vi.mocked(api.getRun).mockResolvedValue({ ...run(), results: [], count: 0, page: 1, num_pages: 1 });
    renderPage("/mtg/repricing/history/7?page=x&zzz=1", <Probe />);
    await screen.findByRole("heading", { name: /^Run of/ });
    expect(api.getRun).toHaveBeenLastCalledWith(7, new URLSearchParams());
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/repricing\/history\/7$/));
  });

  it("unknown params are dropped from the history's URL", async () => {
    vi.mocked(api.getRuns).mockResolvedValue({ results: [] });
    renderPage("/mtg/repricing/history?zzz=1", <Probe />);
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/repricing\/history$/));
  });
});

const change = (over: Partial<api.PriceChange> = {}): api.PriceChange => ({
  listing_id: 9, item_id: 90, name: "Mana Crypt", set_code: "EMA", condition: "NM", language: "EN", foil: false,
  market: "cm", from: "159.00", to: "164.60", rule: "High value: match trend", floor_rule: null, blocked_by_floor: false, ...over,
});

describe("column sort and filters", () => {
  beforeEach(() => {
    localStorage.clear();
    mockMe();
    vi.mocked(api.getRuns).mockResolvedValue({ results: [run()] });
    vi.mocked(api.getRun).mockResolvedValue({ ...run(), results: [change()], count: 1, page: 1, num_pages: 1 });
  });

  it("the runs sort by their header", async () => {
    const user = userEvent.setup();
    renderPage("/mtg/repricing/history");
    await user.click(await screen.findByRole("button", { name: /^Changes, / }));
    await user.click(await screen.findByRole("button", { name: "Descending" }));
    await waitFor(() => expect(api.getRuns).toHaveBeenLastCalledWith(new URLSearchParams("ordering=-changes")));
  });

  it("the runs filter by trigger and by range", async () => {
    const user = userEvent.setup();
    renderPage("/mtg/repricing/history");
    await user.click(await screen.findByRole("button", { name: /^Trigger, / }));
    await user.click(await screen.findByRole("checkbox", { name: "Before sync" }));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getRuns).toHaveBeenLastCalledWith(new URLSearchParams("trigger=sync")));
    expect(screen.getByText("Trigger: Before sync")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /^Blocked, / }));
    await user.type(await screen.findByLabelText("Min"), "10");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getRuns).toHaveBeenLastCalledWith(new URLSearchParams("trigger=sync&blocked_min=10")));
  });

  it("no runs for a filter keep the headers and the chips", async () => {
    vi.mocked(api.getRuns).mockResolvedValue({ results: [] });
    renderPage("/mtg/repricing/history?trigger=adhoc");
    expect(await screen.findByText("No runs match the filters.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Trigger, / })).toBeInTheDocument();
    expect(screen.getByText("Trigger: Bulk reprice")).toBeInTheDocument();
  });

  it("a run's changes sort and filter by column, the page dropped", async () => {
    const user = userEvent.setup();
    renderPage("/mtg/repricing/history/7?page=2");
    await user.click(await screen.findByRole("button", { name: /^To, / }));
    await user.click(await screen.findByRole("button", { name: "Descending" }));
    await waitFor(() => expect(api.getRun).toHaveBeenLastCalledWith(7, new URLSearchParams("ordering=-new")));
    await user.click(screen.getByRole("button", { name: /^Rule, / }));
    await user.click(await screen.findByRole("checkbox", { name: "Blocked only" }));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getRun).toHaveBeenLastCalledWith(7, new URLSearchParams("blocked=1&ordering=-new")));
    expect(screen.getByText("Held by floor: Blocked only")).toBeInTheDocument();
  });

  it("no changes for a filter keep the headers and the chips", async () => {
    vi.mocked(api.getRun).mockResolvedValue({ ...run(), results: [], count: 0, page: 1, num_pages: 1 });
    renderPage("/mtg/repricing/history/7?rule=floor");
    expect(await screen.findByText("No price changes match the filters.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Rule, / })).toBeInTheDocument();
    expect(screen.getByText("Rule: floor")).toBeInTheDocument();
  });
});
