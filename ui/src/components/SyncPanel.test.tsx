import { QueryClient } from "@tanstack/react-query";
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ApiError } from "../api/client";
import * as api from "../api/syncRun";
import type { RunSummary, SyncRuns, SyncStatus } from "../api/syncRun";
import { Messages } from "../notifications";
import { renderWithRouter } from "../test/renderPage";
import SyncPanel from "./SyncPanel";

vi.mock("../api/account");
vi.mock("../api/syncRun", async (orig) => ({ ...(await orig<typeof api>()), getSyncRuns: vi.fn(), startSyncRun: vi.fn() }));

const status = (market: "cm" | "ct", over: Partial<SyncStatus> = {}): SyncStatus => ({
  market, state: "idle", phase: null, needs_user: false, started_at: null, finished_at: null, summary: null, error: null, ...over,
});
const runs = (cm: Partial<SyncStatus> = {}, ct: Partial<SyncStatus> = {}): SyncRuns => ({ cm: status("cm", cm), ct: status("ct", ct) });

const summary = (over: Partial<RunSummary> = {}): RunSummary => ({
  run_id: "r1", market: "ct", started_at: "2026-12-24T10:00:00Z", finished_at: "2026-12-24T10:01:00Z", ok: true,
  handle: "northgate", changes: 5, published: 4, failed: 1, stock: 120, orders: 2,
  prices: { read: 30, saved: 28, repriced: 6, unresolved: 2 }, lookups: { known: 3, found: 1, missing: 1 },
  failures: [{ listing_id: 77, error: "Price too low" }], response: { applied: 4, conflicts: 1, orders_new: 1, unmatched: [] },
  ...over,
});

beforeEach(() => vi.resetAllMocks());

describe("SyncPanel", () => {
  it("starts a sync and polls while running", async () => {
    vi.mocked(api.getSyncRuns)
      .mockResolvedValueOnce(runs())
      .mockResolvedValueOnce(runs({}, { state: "running", phase: "plan" }))
      .mockResolvedValue(runs({}, { state: "done", summary: summary() }));
    vi.mocked(api.startSyncRun).mockResolvedValue(runs({}, { state: "running", phase: "prices" }));
    renderWithRouter(<SyncPanel market="ct" />);
    await userEvent.click(await screen.findByRole("button", { name: "Sync CardTrader" }));
    expect(api.startSyncRun).toHaveBeenCalledWith("ct");
    expect(await screen.findByText("Reading market prices…")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Syncing…" })).toBeDisabled();
    expect(await screen.findByText("Planning the changes…", {}, { timeout: 4000 })).toBeInTheDocument();
    expect(await screen.findByText("Last sync OK", {}, { timeout: 4000 })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Sync CardTrader" })).toBeEnabled();
  }, 12000);

  it("busy joins the running job", async () => {
    vi.mocked(api.getSyncRuns).mockResolvedValue(runs({ state: "running", phase: "apply" }));
    vi.mocked(api.startSyncRun).mockResolvedValue(runs({ state: "running", phase: "apply" }));
    renderWithRouter(<SyncPanel market="cm" />);
    expect(await screen.findByText("Applying the changes…")).toBeInTheDocument();
  });

  it("startSyncRun answers the running status on 409 busy", async () => {
    const real = await vi.importActual<typeof api>("../api/syncRun");
    const client = await import("../api/client");
    const spy = vi.spyOn(client, "request");
    try {
      spy.mockRejectedValueOnce(new ApiError("busy", 409, "busy")).mockResolvedValueOnce(runs({ state: "running" }));
      await expect(real.startSyncRun("cm")).resolves.toMatchObject({ cm: { state: "running" } });
    } finally {
      spy.mockRestore();
    }
  });

  it("startSyncRun rethrows busy when the market is not syncing (a shipment holds it)", async () => {
    const real = await vi.importActual<typeof api>("../api/syncRun");
    const client = await import("../api/client");
    const spy = vi.spyOn(client, "request");
    try {
      spy.mockRejectedValueOnce(new ApiError("A shipment is running for this market: try again when it ends.", 409, "busy")).mockResolvedValueOnce(runs());
      await expect(real.startSyncRun("cm")).rejects.toThrow("A shipment is running for this market");
    } finally {
      spy.mockRestore();
    }
  });

  it("tells the user when a shipment holds the market", async () => {
    vi.mocked(api.getSyncRuns).mockResolvedValue(runs());
    vi.mocked(api.startSyncRun).mockRejectedValue(new ApiError("A shipment is running for this market: try again when it ends.", 409, "busy"));
    renderWithRouter(<><SyncPanel market="cm" /><Messages /></>);
    await userEvent.click(await screen.findByRole("button", { name: "Sync Cardmarket" }));
    expect(await screen.findByText(/A shipment is running for this market/)).toBeInTheDocument();
  });

  it("a failed run shows its error and its summary", async () => {
    vi.mocked(api.getSyncRuns).mockResolvedValue(runs({}, {
      state: "failed", error: "CardTrader rejected the upload.",
      summary: summary({ ok: false, error: "CardTrader rejected the upload." }),
    }));
    renderWithRouter(<SyncPanel market="ct" />);
    expect(await screen.findByText("Last sync failed")).toBeInTheDocument();
    expect(screen.getAllByText("CardTrader rejected the upload.")).toHaveLength(1);
    expect(screen.getByText("Listing 77: Price too low")).toBeInTheDocument();
    expect(screen.getByText("Market prices: 30 read, 28 saved, 6 repriced, 2 not found (see Listings)")).toBeInTheDocument();
  });

  it("a report error alone is shown with its prefix", async () => {
    vi.mocked(api.getSyncRuns).mockResolvedValue(runs({}, {
      state: "failed", error: null, summary: summary({ ok: false, reportError: "Ledger unreachable", failures: [] }),
    }));
    renderWithRouter(<SyncPanel market="ct" />);
    expect(await screen.findByText("Report not delivered: Ledger unreachable")).toBeInTheDocument();
  });

  it("asks to log in when the market window needs the user", async () => {
    vi.mocked(api.getSyncRuns).mockResolvedValue(runs({ state: "failed", needs_user: true, error: "Cardmarket: you are not logged in." }));
    renderWithRouter(<SyncPanel market="cm" />);
    expect(await screen.findByText(/Cardmarket: you are not logged in\./)).toBeInTheDocument();
    expect(screen.getByText(/Log in or confirm you're human in the Cardmarket window, then press Sync again\./)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Sync Cardmarket" })).toBeEnabled();
  });

  it("shows the summary and refreshes the page data", async () => {
    const invalidate = vi.spyOn(QueryClient.prototype, "invalidateQueries");
    vi.mocked(api.getSyncRuns)
      .mockResolvedValueOnce(runs({}, { state: "running", phase: "report" }))
      .mockResolvedValue(runs({}, { state: "done", summary: summary() }));
    renderWithRouter(<SyncPanel market="ct" />);
    expect(await screen.findByText("Last sync OK", {}, { timeout: 4000 })).toBeInTheDocument();
    expect(screen.getByText(/4\/5 changes applied/)).toBeInTheDocument();
    expect(screen.getByText("Market prices: 30 read, 28 saved, 6 repriced, 2 not found (see Listings)")).toBeInTheDocument();
    expect(screen.getByText("Product ids: 3 known, 1 looked up, 1 not found")).toBeInTheDocument();
    expect(screen.getByText("120 listings read")).toBeInTheDocument();
    expect(screen.getByText("Listing 77: Price too low")).toBeInTheDocument();
    const keys = invalidate.mock.calls.map(([f]) => (f?.queryKey as string[])[0]);
    expect(keys).toEqual(expect.arrayContaining(["sync", "me", "listings", "collection"]));
    invalidate.mockRestore();
  }, 10000);

  it("resumes a running job when the page opens", async () => {
    vi.mocked(api.getSyncRuns).mockResolvedValue(runs({ state: "running", phase: "prices" }));
    renderWithRouter(<SyncPanel market="cm" />);
    expect(await screen.findByText("Reading market prices…")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Syncing…" })).toBeDisabled();
  });
});
