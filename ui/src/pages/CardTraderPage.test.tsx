import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../api/sync";
import type { SyncData } from "../api/sync";
import * as run from "../api/syncRun";
import { me, mockMe, renderPage } from "../test/renderPage";
import { useShownUrl } from "@/test/location";

vi.mock("../api/account");
vi.mock("../api/sync");
vi.mock("../api/syncRun");

function data(over: Partial<SyncData> = {}): SyncData {
  return {
    pending_changes: 2,
    connection: { connected: true, status: "never", handle: "", last_sync: null, orders_synced_at: null, open_conflicts: 1 },
    conflicts: [{
      id: 4, name: "Counterspell", set_code: "DMR", condition: "NM", language: "EN",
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
  vi.mocked(run.getSyncRun).mockResolvedValue({
    state: "idle", phase: null, needs_user: false, started_at: null, finished_at: null, summary: null, error: null,
  });
  mockMe({
    ...me(),
    connection: { connected: true, status: "ok", last_sync: new Date().toISOString(), handle: "northgate" },
  });
});

function Probe() {
  const { pathname, search } = useShownUrl();
  return <output data-testid="location">{pathname + search}</output>;
}

describe("CardTraderPage", () => {
  it("old sync links redirect, keeping the filters", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data({ conflicts: [] }));
    renderPage("/sync?name=zzz", <Probe />);
    expect(await screen.findByRole("heading", { name: "CardTrader", level: 1 })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/cardtrader\?name=zzz$/));
    expect(screen.getByText("Card: zzz")).toBeInTheDocument();
  });


  it("shows the connection, conflicts and log", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data());
    renderPage("/cardtrader/");
    expect(await screen.findByRole("heading", { name: "CardTrader", level: 1 })).toBeInTheDocument();
    expect(screen.getByText(/2 listing changes wait for the next sync/)).toBeInTheDocument();
    const ct = screen.getByRole("article", { name: "Connection" });
    expect(within(ct).getByText("1 conflict")).toHaveAttribute("data-variant", "pending");
    expect(within(ct).getByText(/^Today, \d\d:\d\d$/)).toBeInTheDocument();
    expect(within(ct).getByText("northgate")).toBeInTheDocument();
    // One Sync button, with no market name.
    expect(within(ct).getByRole("button", { name: "Sync" })).toBeEnabled();
    expect(screen.queryByText(/Cardmarket/)).not.toBeInTheDocument();
    expect(within(ct).getByRole("link", { name: "Settings" })).toHaveAttribute("href", "/settings#cardtrader");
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
    expect(document.title).toBe("CardTrader · MTG Ledger");
  });

  it("not connected, no conflicts, no activity", async () => {
    mockMe();
    vi.mocked(api.getSync).mockResolvedValue(data({ pending_changes: 0, conflicts: [], log: [], connection: { connected: false, status: "off", handle: "", last_sync: null, orders_synced_at: null, open_conflicts: 0 } }));
    renderPage("/cardtrader/");
    expect(await screen.findByText("Not connected")).toBeInTheDocument();
    expect(screen.queryByText(/wait.* for the next sync/)).not.toBeInTheDocument();
    expect(screen.getByRole("cell", { name: "No conflicts — Ledger and CardTrader agree." })).toBeInTheDocument();
    expect(screen.getByText("No activity yet.")).toBeInTheDocument();
  });

  it("listings waiting for a price are told apart, with a link to Listings", async () => {
    mockMe();
    vi.mocked(api.getSync).mockResolvedValue(data({ pending_changes: 0, unpriced: 11, conflicts: [], log: [] }));
    renderPage("/cardtrader/");
    expect(await screen.findByText(/11 listings to publish have no price yet/)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "See why in Listings" })).toHaveAttribute("href", "/sale");
    expect(screen.queryByText(/wait.* for the next sync/)).not.toBeInTheDocument();
  });

  it("resolves a conflict", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data());
    vi.mocked(api.resolveConflict).mockResolvedValue({ messages: [{ level: "success", text: "Conflict on Counterspell resolved." }] });
    renderPage("/cardtrader/");
    await userEvent.click(await screen.findByRole("button", { name: "Keep remote" }));
    expect(api.resolveConflict).toHaveBeenCalledWith(4, "remote");
    expect(await screen.findByText("Conflict on Counterspell resolved.")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Keep Ledger" }));
    expect(api.resolveConflict).toHaveBeenLastCalledWith(4, "ledger");
  });

  it("sorts the conflicts by card from its header", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data());
    const user = userEvent.setup();
    renderPage("/cardtrader");
    await user.click(await screen.findByRole("button", { name: /^Card, / }));
    await user.click(await screen.findByRole("button", { name: "Ascending" }));
    await waitFor(() => expect(api.getSync).toHaveBeenLastCalledWith(new URLSearchParams("ordering=name")));
  });

  it("filters the conflicts by card and value from the headers", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data());
    const user = userEvent.setup();
    renderPage("/cardtrader");
    await user.click(await screen.findByRole("button", { name: /^Card, / }));
    await user.type(await screen.findByRole("textbox", { name: "Card" }), "counter");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getSync).toHaveBeenLastCalledWith(new URLSearchParams("name=counter")));
    await user.click(screen.getByRole("button", { name: /^In Ledger, / }));
    await user.type(await screen.findByRole("textbox", { name: "In Ledger" }), "0.80");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getSync).toHaveBeenLastCalledWith(new URLSearchParams("name=counter&ledger=0.80")));
  });

  it("no conflicts for a filter keep the headers and the chips", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data({ conflicts: [] }));
    renderPage("/cardtrader?name=zzz");
    expect(await screen.findByText("No conflicts match the filters.")).toBeInTheDocument();
    expect(screen.getByText("Card: zzz")).toBeInTheDocument();
  });

  it("the card counts every open conflict, whatever the table's filters", async () => {
    vi.mocked(api.getSync).mockResolvedValue(data({
      conflicts: [],
      connection: { connected: true, status: "never", handle: "", last_sync: null, orders_synced_at: null, open_conflicts: 2 },
    }));
    renderPage("/cardtrader?name=zzz");
    expect(await screen.findByText("No conflicts match the filters.")).toBeInTheDocument();
    expect(within(screen.getByRole("article", { name: "Connection" })).getByText("2 conflicts")).toBeInTheDocument();
  });
});
