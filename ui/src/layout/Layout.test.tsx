import { screen, waitFor, within } from "@testing-library/react";
import * as account from "../api/account";
import { ApiError } from "../api/client";
import { me, mockMe, renderPage } from "../test/renderPage";
import { section } from "./Layout";

vi.mock("../api/account");
vi.mock("../api/scan");
vi.mock("../api/syncRun");

describe("Layout", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("shows the sidebar with the counters", async () => {
    mockMe(me(
      { pending_changes: 3, orders_to_ship: 9, orders_to_pack: 2, shipment_problems: 4, copies: 48212, live_listings: 20246 },
      { username: "gab", full_name: "Gabriele Rossi", shop_name: "Northgate Cards" },
    ));
    renderPage("/shipments/zzz/nope");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const links = within(nav).getAllByRole("link").map((a) => a.textContent);
    expect(links.slice(0, 12)).toEqual([
      "MTG Ledger", "Overview", "Inventory48,212 copies", "Catalog", "Listings20,246 live listings", "Reports",
      "Orders2 orders to pack", "Shipments4 shipment problems", "Repricing rules", "Purchases", "Locations",
      "Sync3 changes to publish",
    ]);
    const orders = within(nav).getByRole("link", { name: /Orders/ });
    expect(orders).toHaveAttribute("href", "/orders");
    expect(within(orders).getByText("2")).toHaveAttribute("data-variant", "gold");
    const shipments = within(nav).getByRole("link", { name: /Shipments/ });
    expect(shipments).toHaveAttribute("href", "/shipments");
    expect(within(shipments).getByText("4")).toHaveAttribute("data-variant", "bad");
    expect(within(nav).getByText("3")).toHaveAttribute("data-variant", "warn");
    expect(within(nav).getByText("48,212")).toHaveAttribute("data-variant", "muted");
    expect(within(nav).queryByRole("link", { name: /Gabriele Rossi/ })).toBeNull();
    expect(within(nav).queryByText("GR")).toBeNull();
    const settings = within(nav).getByRole("link", { name: /Settings/ });
    expect(settings).toHaveAttribute("href", "/settings");
    expect(settings).toHaveTextContent("SettingsNorthgate Cards");
    for (const [name, href] of [["Overview", "/overview"], ["Catalog", "/catalog"]]) {
      expect(within(nav).getByRole("link", { name })).toHaveAttribute("href", href);
    }
    for (const gone of ["More", "Scan"]) expect(within(nav).queryByRole("link", { name: gone })).toBeNull();
  });

  it("Repricing rules shows the rules on out of all of them, and marks its section", async () => {
    mockMe(me({ rules_on: 6, rules_total: 7 }));
    renderPage("/repricing/history");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const rules = within(nav).getByRole("link", { name: /Repricing rules/ });
    expect(rules).toHaveAttribute("href", "/repricing");
    expect(rules).toHaveTextContent("Repricing rules6/7 rules on");
    expect(within(rules).getByText("6/7", { exact: false })).toHaveAttribute("data-variant", "muted");
    expect(rules).toHaveAttribute("aria-current", "page");
    expect(section("/repricing")).toBe("repricing");
    expect(section("/repricing/history/3")).toBe("repricing");
  });

  it("Purchases shows the lots to process; Purchases, Reports and Storage locations have their sections", async () => {
    mockMe(me({ lots_to_process: 2 }));
    renderPage("/shipments/zzz/nope");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const purchases = within(nav).getByRole("link", { name: /Purchases/ });
    expect(purchases).toHaveAttribute("href", "/purchases");
    expect(purchases).toHaveTextContent("Purchases2 lots to process");
    expect(within(purchases).getByText("2")).toHaveAttribute("data-variant", "muted");
    expect(within(nav).getByRole("link", { name: "Reports" })).toHaveAttribute("href", "/reports");
    expect(section("/purchases")).toBe("purchases");
    expect(section("/reports")).toBe("reports");
    expect(section("/locations")).toBe("locations");
  });

  it("links Storage locations, marked current on its page", async () => {
    mockMe();
    renderPage("/locations");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const link = within(nav).getByRole("link", { name: "Locations" });
    expect(link).toHaveAttribute("href", "/locations");
    expect(link).toHaveAttribute("aria-current", "page");
  });

  it("on the Overview only its link is current, not the logo", async () => {
    mockMe();
    renderPage("/overview");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const current = within(nav).getAllByRole("link").filter((l) => l.getAttribute("aria-current") === "page");
    expect(current.map((l) => l.textContent)).toEqual([expect.stringMatching(/^Overview/)]);
  });

  it("every section has an icon and keeps its name", async () => {
    mockMe();
    renderPage("/overview");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    for (const name of ["Overview", "Inventory", "Catalog", "Listings", "Orders", "Shipments", "Repricing rules", "Purchases", "Locations", "Reports", "Sync"]) {
      const link = within(nav).getByRole("link", { name: new RegExp(`^${name}`) });
      expect(link.querySelector("svg[aria-hidden='true']")).not.toBeNull();
    }
  });

  it("the footer shows Settings (no user), the marketplaces' sync and the UI version (not the API's), no price guide date", async () => {
    mockMe({
      ...me({}, { username: "gab" }),
      markets: [
        { code: "ct", name: "CardTrader", connected: true, status: "ok", last_sync: "2026-11-23T08:00:00Z", handle: "" },
        { code: "cm", name: "Cardmarket", connected: true, status: "error", last_sync: null, handle: "" },
      ],
    });
    renderPage("/catalog");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByRole("link", { name: "Settings" })).toHaveTextContent(/^Settings$/);
    expect(within(nav).queryByText(/@gab/)).toBeNull();
    const ct = within(nav).getByText("CardTrader synced").parentElement!;
    expect(ct).toHaveAttribute("data-status", "ok");
    expect(within(ct).getByLabelText("CardTrader")).toHaveTextContent("CT");
    expect(within(nav).getByText("Cardmarket sync error").parentElement).toHaveAttribute("data-status", "error");
    expect(within(nav).queryByText(/Price guide/)).toBeNull();
    expect(within(nav).getByText(`MTG Ledger · v${__UI_VERSION__}`)).toBeInTheDocument();
    expect(__UI_VERSION__).toMatch(/^\d+\.\d+\.\d+$/);
    expect(within(nav).queryByText(/API/)).toBeNull();
  });

  it("a marketplace not connected or never synced says so", async () => {
    mockMe(me());
    const { unmount } = renderPage("/catalog");
    let nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByText("CardTrader not connected")).toBeInTheDocument();
    expect(within(nav).getByText("Cardmarket not connected")).toBeInTheDocument();
    unmount();
    mockMe({ ...me(), markets: [{ code: "ct", name: "CardTrader", connected: true, status: "never", last_sync: null, handle: "" }] });
    renderPage("/catalog");
    nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByText("CardTrader never synced")).toBeInTheDocument();
  });

  it("the market rows have no Sync: the markets are synced from the Sync page", async () => {
    mockMe(me());
    renderPage("/catalog");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByText(/^Cardmarket /)).toBeInTheDocument();
    expect(within(nav).queryByRole("button", { name: /^Sync / })).toBeNull();
    expect(within(nav).queryByRole("link", { name: /^Sync / })).toBeNull();
  });

  it("hides zero counters and marks the current section", async () => {
    mockMe();
    renderPage("/sync/");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByRole("link", { name: "Sync" })).toHaveAttribute("aria-current", "page");
    expect(within(nav).getByRole("link", { name: "Inventory" })).not.toHaveAttribute("aria-current");
    expect(within(nav).getByRole("link", { name: "Listings" })).toBeInTheDocument();
    expect(within(nav).queryByText(/changes to publish/)).toBeNull();
    expect(within(nav).queryByText(/orders to pack/)).toBeNull();
    expect(within(nav).getByRole("link", { name: "Shipments" })).toBeInTheDocument();
    expect(within(nav).queryByText(/shipment problems/)).toBeNull();
  });

  it("the catalog and the item pages mark their section", async () => {
    mockMe();
    renderPage("/catalog/?q=x");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByRole("link", { name: "Catalog" })).toHaveAttribute("aria-current", "page");
    expect(section("/cards/12")).toBe("collection");
    expect(section("/inventory")).toBe("collection");
    expect(section("/overview")).toBe("overview");
    expect(section("/cards/import")).toBe("collection");
    expect(section("/catalog")).toBe("catalog");
    expect(section("/")).toBe("overview");
    expect(section("/sale/3")).toBe("sale");
    expect(section("/shipments")).toBe("shipments");
    expect(section("/orders")).toBe("orders");
    expect(section("/orders/4")).toBe("orders");
    expect(section("/sync")).toBe("sync");
    expect(section("/settings")).toBe("settings");
    expect(section("/account")).toBeNull();
    expect(section("/more")).toBeNull();
  });

  it("the sidebar links go to the pages", async () => {
    mockMe();
    renderPage("/catalog");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    for (const [name, href] of [
      ["Overview", "/overview"], ["Inventory", "/inventory"], ["Catalog", "/catalog"], ["Listings", "/sale"],
      ["Orders", "/orders"], ["Shipments", "/shipments"], ["Sync", "/sync"],
    ]) expect(within(nav).getByRole("link", { name })).toHaveAttribute("href", href);
    expect(within(nav).getByRole("link", { name: "MTG Ledger" })).toHaveAttribute("href", "/overview");
  });

  it("an unknown page is Not found, inside the layout", async () => {
    mockMe();
    renderPage("/shipments/zzz/nope");
    expect(await screen.findByRole("heading", { name: "Not found" })).toBeInTheDocument();
    expect(screen.getByRole("navigation", { name: "Main navigation" })).toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe("Not found · MTG Ledger"));
  });

  it("has no phone menu nor floating Scan, whatever the width", async () => {
    vi.stubGlobal("matchMedia", () => ({ matches: true, addEventListener() {}, removeEventListener() {} }));
    mockMe();
    renderPage("/overview");
    expect(await screen.findByRole("navigation", { name: "Main navigation" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Open menu" })).not.toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Scan cards" })).not.toBeInTheDocument();
  });

  it("the phone's More screen is gone: /more is Not found", async () => {
    mockMe();
    renderPage("/more");
    expect(await screen.findByRole("heading", { name: "Not found" })).toBeInTheDocument();
  });

  it("a server error on /api/me/ is shown, not a blank page", async () => {
    vi.mocked(account.getMe).mockRejectedValue(new ApiError("Something went wrong (500) — try again", 500, "server"));
    renderPage("/shipments/zzz/nope");
    expect(await screen.findByText("Something went wrong (500) — try again")).toHaveAttribute("data-variant", "error");
  });

  it("renders nothing until the user is known", () => {
    vi.mocked(account.getMe).mockReturnValue(new Promise(() => {}));
    renderPage("/shipments/zzz/nope");
    expect(screen.queryByRole("navigation")).not.toBeInTheDocument();
  });
});
