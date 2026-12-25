import { screen } from "@testing-library/react";
import { QueryClient } from "@tanstack/react-query";
import userEvent from "@testing-library/user-event";
import * as catalog from "../api/catalog";
import * as update from "../api/catalogUpdate";
import type { JobStatus } from "../api/catalogUpdate";
import { Messages } from "../notifications";
import { mockMe, renderPage, renderWithRouter } from "../test/renderPage";
import CatalogUpdate from "./CatalogUpdate";

vi.mock("../api/account");
vi.mock("../api/catalog");
vi.mock("../api/catalogUpdate", async (orig) => ({ ...(await orig<typeof update>()), getCatalogUpdate: vi.fn(), startCatalogUpdate: vi.fn() }));

const MB = 1_000_000;
const job = (over: Partial<JobStatus> = {}): JobStatus => ({
  state: "idle", phase: null, done: 0, total: null, started_at: null, finished_at: null, report: [], error: null, last_updated_at: null, ...over,
});

function renderButton() {
  return renderWithRouter(<><CatalogUpdate /><Messages /></>);
}

describe("CatalogUpdate", () => {
  beforeEach(() => vi.resetAllMocks());

  it("shows the phase and progress while running", async () => {
    vi.mocked(update.getCatalogUpdate).mockResolvedValue(job({ state: "running", phase: "download", done: 120 * MB, total: 480 * MB }));
    renderButton();
    const button = await screen.findByRole("button", { name: "Downloading cards… 120 / 480 MB" });
    expect(button).toBeDisabled();
  });

  it("shows_the_images_and_index_phases", async () => {
    vi.mocked(update.getCatalogUpdate).mockResolvedValue(job({ state: "running", phase: "images", done: 1200, total: 98000 }));
    const view = renderButton();
    expect(await screen.findByRole("button", { name: "Downloading card images… 1200 / 98000" })).toBeDisabled();
    view.unmount();
    vi.mocked(update.getCatalogUpdate).mockResolvedValue(job({ state: "running", phase: "index", done: 40, total: 100 }));
    renderButton();
    expect(await screen.findByRole("button", { name: "Building the scan index… 40 / 100" })).toBeDisabled();
  });

  it("polls until done then shows the report as notifications", async () => {
    vi.mocked(update.getCatalogUpdate)
      .mockResolvedValueOnce(job())
      .mockResolvedValueOnce(job({ state: "running", phase: "cardtrader" }))
      .mockResolvedValue(job({
        state: "done", finished_at: "2026-12-23T10:00:00Z", last_updated_at: "2026-12-23T10:00:00Z",
        report: ["Imported 100 printings.", "WARNING: 3 CardTrader blueprints unmatched."],
      }));
    vi.mocked(update.startCatalogUpdate).mockResolvedValue(job({ state: "running", phase: "sets" }));
    renderButton();
    await userEvent.click(await screen.findByRole("button", { name: "Update catalog" }));
    expect(await screen.findByRole("button", { name: "Matching CardTrader…" })).toBeDisabled();
    expect(await screen.findByText("Imported 100 printings.", {}, { timeout: 4000 })).toBeInTheDocument();
    expect(screen.getByText("3 CardTrader blueprints unmatched.")).toBeInTheDocument();
    expect(screen.getByText("Last updated 23 Dec 2026")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Update catalog" })).toBeEnabled();
  }, 10000);

  it("refreshes the catalog as soon as the import is over, not only at the end of the job", async () => {
    const spy = vi.spyOn(QueryClient.prototype, "invalidateQueries");
    const catalogCalls = () => spy.mock.calls.filter(([f]) => JSON.stringify(f?.queryKey) === '["catalog"]').length;
    vi.mocked(update.getCatalogUpdate)
      .mockResolvedValueOnce(job({ state: "running", phase: "import" }))
      .mockResolvedValue(job({ state: "running", phase: "images", done: 5, total: 100 }));
    renderButton();
    expect(await screen.findByRole("button", { name: "Downloading card images… 5 / 100" }, { timeout: 4000 })).toBeDisabled();
    expect(catalogCalls()).toBe(1);
    spy.mockRestore();
  }, 10000);

  it("idle shows the last update kept by the server", async () => {
    vi.mocked(update.getCatalogUpdate).mockResolvedValue(job({ last_updated_at: "2026-12-20T09:00:00Z" }));
    renderButton();
    expect(await screen.findByText("Last updated 20 Dec 2026")).toBeInTheDocument();
  });

  it("a failed job is shown as an error", async () => {
    vi.mocked(update.getCatalogUpdate)
      .mockResolvedValueOnce(job({ state: "running", phase: "import" }))
      .mockResolvedValue(job({ state: "failed", error: "Scryfall is unreachable." }));
    renderButton();
    expect(await screen.findByText("Scryfall is unreachable.", {}, { timeout: 4000 })).toBeInTheDocument();
  }, 10000);

  it("busy answer joins the running update", async () => {
    // The real startCatalogUpdate over a stubbed fetch: its 409 busy is not an error, the update is just running.
    const real = await vi.importActual<typeof update>("../api/catalogUpdate");
    vi.mocked(update.startCatalogUpdate).mockImplementation(real.startCatalogUpdate);
    vi.mocked(update.getCatalogUpdate).mockResolvedValue(job());
    const reply = (status: number, body: unknown) =>
      new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });
    const running = job({ state: "running", phase: "import" });
    vi.stubGlobal("fetch", vi.fn((_url: string, init?: RequestInit) =>
      Promise.resolve(init?.method === "POST"
        ? reply(409, { detail: "A catalog update is already running.", code: "busy", status: running })
        : reply(200, running))));
    renderButton();
    await userEvent.click(await screen.findByRole("button", { name: "Update catalog" }));
    expect(await screen.findByRole("button", { name: "Importing…" })).toBeDisabled();
    expect(screen.queryByText("A catalog update is already running.")).not.toBeInTheDocument();
    vi.unstubAllGlobals();
  });

  it("empty catalog explains how to fill it", async () => {
    mockMe();
    vi.mocked(update.getCatalogUpdate).mockResolvedValue(job());
    vi.mocked(catalog.getCategories).mockResolvedValue([]);
    vi.mocked(catalog.searchCatalog).mockResolvedValue({
      searched: false, filters: { q: "", set: "", number: "", kind: "", category: "", owned: false, rarity: "", ordering: "" },
      results: [], count: 0, page: 1, num_pages: 1,
    });
    renderPage("/mtg/catalog/");
    expect(await screen.findByText("The catalog is empty: press Update catalog to download it.")).toBeInTheDocument();
  });
});
