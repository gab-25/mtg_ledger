import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../api/sync";
import type { SyncData } from "../api/sync";
import * as run from "../api/syncRun";
import { me, mockMe, renderPage } from "../test/renderPage";

vi.mock("../api/account");
vi.mock("../api/sync");
vi.mock("../api/syncRun");

function data(over: Partial<SyncData> = {}): SyncData {
  return {
    pending_changes: 2,
    connections: [{ code: "ct", name: "CardTrader", description: "", direction: "", last_sync: null, orders_synced_at: null, open_conflicts: 1 }],
    conflicts: [{
      id: 4, name: "Counterspell", set_code: "DMR", condition: "NM", language: "EN", service: "CardTrader", market: "ct",
      local_value: "€0.80", remote_value: "€0.70",
    }],
    log: [
      { created_at: "2026-11-04T17:05:09Z", level: "warn", level_label: "Warning", message: "2 listings rejected" },
      { created_at: "2026-11-04T16:00:00Z", level: "ok", level_label: "OK", message: "3 listings published" },
      { created_at: "2026-11-04T15:00:00Z", level: "error", level_label: "Error", message: "CardTrader: sync failed (401)" },
    ],
    ...over,
  };
}

beforeEach(() => {
  vi.mocked(run.getSyncRuns).mockResolvedValue({
    cm: { market: "cm", state: "idle", phase: null, needs_user: false, started_at: null, finished_at: null, summary: null, error: null },
    ct: { market: "ct", state: "idle", phase: null, needs_user: false, started_at: null, finished_at: null, summary: null, error: null },
  });
  mockMe({
    ...me(),
    markets: [
      { code: "cm", name: "Cardmarket", connected: true, status: "ok", last_sync: new Date().toISOString(), handle: "northgate" },
      { code: "ct", name: "CardTrader", connected: true, status: "never", last_sync: null, handle: "" },
    ],
  });
});

describe("SyncPage", () => {
  it("shows the connection, conflicts and log", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data());
    renderPage("/mtg/sync/");
    expect(await screen.findByRole("heading", { name: "Sync" })).toBeInTheDocument();
    expect(screen.getByText(/2 listing changes wait for the next sync/)).toBeInTheDocument();
    const ct = screen.getByRole("article", { name: "CardTrader" });
    expect(within(ct).getByText("1 conflict")).toHaveAttribute("data-variant", "pending");
    expect(within(ct).getByText("Never")).toBeInTheDocument();
    // Each market has its own Sync button.
    expect(within(ct).getByRole("button", { name: "Sync CardTrader" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Sync Cardmarket" })).toBeEnabled();
    expect(within(ct).getByRole("link", { name: "Settings" })).toHaveAttribute("href", "/mtg/settings#cardtrader");
    const cm = screen.getByRole("article", { name: "Cardmarket" });
    expect(within(cm).getByText("In sync")).toHaveAttribute("data-variant", "ok");
    expect(within(cm).getByText(/^Today, \d\d:\d\d$/)).toBeInTheDocument();
    expect(within(cm).getByText("northgate")).toBeInTheDocument();
    expect(within(cm).getByRole("link", { name: "Settings" })).toHaveAttribute("href", "/mtg/settings#cardmarket");
    expect(screen.queryByText(/token/i)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Publish/ })).not.toBeInTheDocument();
    const table = screen.getByRole("table");
    expect(within(table).getByText("DMR · NM · EN")).toBeInTheDocument();
    expect(within(table).getByText("€0.70")).toBeInTheDocument();
    const first = screen.getByText("2 listings rejected").closest("li")!;
    expect(within(first).getByText("Nov 4 18:05:09")).toHaveAttribute("datetime", "2026-11-04T17:05:09Z");
    expect(first.querySelector("[data-slot=log-dot]")).toHaveAttribute("data-tone", "warn");
    expect(within(first).getByText("Warning")).toHaveClass("sr-only");
    const failed = screen.getByText("CardTrader: sync failed (401)").closest("li")!;
    expect(failed.querySelector("[data-slot=log-dot]")).toHaveAttribute("data-tone", "error");
    expect(document.title).toBe("Sync · MTG Ledger");
  });

  it("markets not connected, no conflicts, no activity", async () => {
    mockMe();
    vi.mocked(api.getSync).mockResolvedValue(data({ pending_changes: 0, conflicts: [], connections: [], log: [] }));
    renderPage("/mtg/sync/");
    expect(await screen.findAllByText("Not connected")).toHaveLength(2);
    expect(screen.queryByText(/wait.* for the next sync/)).not.toBeInTheDocument();
    expect(screen.getByRole("cell", { name: "No conflicts — Ledger and connected services agree." })).toBeInTheDocument();
    expect(screen.getByText("No activity yet.")).toBeInTheDocument();
  });

  it("listings waiting for a price are told apart, with a link to Listings", async () => {
    mockMe();
    vi.mocked(api.getSync).mockResolvedValue(data({ pending_changes: 0, unpriced: 11, conflicts: [], log: [] }));
    renderPage("/mtg/sync/");
    expect(await screen.findByText(/11 listings to publish have no price yet/)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "See why in Listings" })).toHaveAttribute("href", "/mtg/sale");
    expect(screen.queryByText(/wait.* for the next sync/)).not.toBeInTheDocument();
  });

  it("resolves a conflict", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data());
    vi.mocked(api.resolveConflict).mockResolvedValue({ messages: [{ level: "success", text: "Conflict on Counterspell resolved." }] });
    renderPage("/mtg/sync/");
    await userEvent.click(await screen.findByRole("button", { name: "Keep remote" }));
    expect(api.resolveConflict).toHaveBeenCalledWith(4, "remote");
    expect(await screen.findByText("Conflict on Counterspell resolved.")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Keep Ledger" }));
    expect(api.resolveConflict).toHaveBeenLastCalledWith(4, "ledger");
  });

  it("sorts the conflicts by card from its header", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data());
    const user = userEvent.setup();
    renderPage("/mtg/sync");
    await user.click(await screen.findByRole("button", { name: /^Card, / }));
    await user.click(await screen.findByRole("button", { name: "Ascending" }));
    await waitFor(() => expect(api.getSync).toHaveBeenLastCalledWith(new URLSearchParams("ordering=name")));
  });

  it("filters the conflicts by card, service and value from the headers", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data());
    const user = userEvent.setup();
    renderPage("/mtg/sync");
    await user.click(await screen.findByRole("button", { name: /^Card, / }));
    await user.type(await screen.findByRole("textbox", { name: "Card" }), "counter");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getSync).toHaveBeenLastCalledWith(new URLSearchParams("name=counter")));
    await user.click(screen.getByRole("button", { name: /^Service, / }));
    await user.click(await screen.findByRole("checkbox", { name: "CardTrader" }));
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getSync).toHaveBeenLastCalledWith(new URLSearchParams("name=counter&service=ct")));
    await user.click(screen.getByRole("button", { name: /^In Ledger, / }));
    await user.type(await screen.findByRole("textbox", { name: "In Ledger" }), "0.80");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getSync).toHaveBeenLastCalledWith(new URLSearchParams("name=counter&service=ct&ledger=0.80")));
  });

  it("no conflicts for a filter keep the headers and the chips", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data({ conflicts: [] }));
    renderPage("/mtg/sync?name=zzz");
    expect(await screen.findByText("No conflicts match the filters.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Service, / })).toBeInTheDocument();
    expect(screen.getByText("Card: zzz")).toBeInTheDocument();
  });

  it("the market cards count every open conflict, whatever the table's filters", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data({
      conflicts: [],
      connections: [{ code: "ct", name: "CardTrader", description: "", direction: "", last_sync: null, orders_synced_at: null, open_conflicts: 2 }],
    }));
    renderPage("/mtg/sync?name=zzz");
    expect(await screen.findByText("No conflicts match the filters.")).toBeInTheDocument();
    expect(within(screen.getByRole("article", { name: "CardTrader" })).getByText("2 conflicts")).toBeInTheDocument();
  });
});
