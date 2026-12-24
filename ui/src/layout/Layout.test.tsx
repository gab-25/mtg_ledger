import { screen, waitFor, within } from "@testing-library/react";
import * as account from "../api/account";
import { ApiError } from "../api/client";
import { me, mockMe, renderPage } from "../test/renderPage";
import { section } from "./Layout";
import { useExtension } from "../extension";

vi.mock("../api/account");
vi.mock("../api/scan");
vi.mock("../extension");

function mockExtension(over: Partial<ReturnType<typeof useExtension>> = {}) {
  vi.mocked(useExtension).mockReturnValue({
    available: false, checking: false, paired: false, version: null, ship: vi.fn(), ...over,
  });
}

describe("Layout", () => {
  beforeEach(() => {
    localStorage.clear();
    mockExtension();
  });

  it("shows the sidebar with the counters", async () => {
    mockMe(me(
      { pending_changes: 3, orders_to_ship: 9, orders_to_pack: 2, shipment_problems: 4, copies: 48212, live_listings: 20246 },
      { username: "gab", full_name: "Gabriele Rossi", shop_name: "Northgate Cards" },
    ));
    renderPage("/mtg/shipments/zzz/nope");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const links = within(nav).getAllByRole("link").map((a) => a.textContent);
    expect(links.slice(0, 12)).toEqual([
      "CardLedger", "Overview", "Inventory48,212 copies", "Catalog", "Listings20,246 live listings", "Reports",
      "Orders2 orders to pack", "Shipments4 shipment problems", "Repricing rules", "Purchases", "Locations",
      "Sync3 changes to publish",
    ]);
    const orders = within(nav).getByRole("link", { name: /Orders/ });
    expect(orders).toHaveAttribute("href", "/mtg/orders");
    expect(within(orders).getByText("2")).toHaveAttribute("data-variant", "gold");
    const shipments = within(nav).getByRole("link", { name: /Shipments/ });
    expect(shipments).toHaveAttribute("href", "/mtg/shipments");
    expect(within(shipments).getByText("4")).toHaveAttribute("data-variant", "bad");
    expect(within(nav).getByText("3")).toHaveAttribute("data-variant", "warn");
    expect(within(nav).getByText("48,212")).toHaveAttribute("data-variant", "muted");
    const user = within(nav).getByRole("link", { name: /Gabriele Rossi/ });
    expect(user).toHaveAttribute("href", "/mtg/account");
    expect(user).toHaveTextContent("GRGabriele RossiNorthgate Cards");
    expect(within(user).getByText("GR")).toHaveAttribute("aria-hidden", "true");
    for (const [name, href] of [["Overview", "/mtg/overview"], ["Catalog", "/mtg/catalog"]]) {
      expect(within(nav).getByRole("link", { name })).toHaveAttribute("href", href);
    }
    for (const gone of ["More", "Scan"]) expect(within(nav).queryByRole("link", { name: gone })).toBeNull();
  });

  it("Repricing rules shows the rules on out of all of them, and marks its section", async () => {
    mockMe(me({ rules_on: 6, rules_total: 7 }));
    renderPage("/mtg/repricing/history");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const rules = within(nav).getByRole("link", { name: /Repricing rules/ });
    expect(rules).toHaveAttribute("href", "/mtg/repricing");
    expect(rules).toHaveTextContent("Repricing rules6/7 rules on");
    expect(within(rules).getByText("6/7", { exact: false })).toHaveAttribute("data-variant", "muted");
    expect(rules).toHaveAttribute("aria-current", "page");
    expect(section("/mtg/repricing")).toBe("repricing");
    expect(section("/mtg/repricing/history/3")).toBe("repricing");
  });

  it("Purchases shows the lots to process; Purchases, Reports and Storage locations have their sections", async () => {
    mockMe(me({ lots_to_process: 2 }));
    renderPage("/mtg/shipments/zzz/nope");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const purchases = within(nav).getByRole("link", { name: /Purchases/ });
    expect(purchases).toHaveAttribute("href", "/mtg/purchases");
    expect(purchases).toHaveTextContent("Purchases2 lots to process");
    expect(within(purchases).getByText("2")).toHaveAttribute("data-variant", "muted");
    expect(within(nav).getByRole("link", { name: "Reports" })).toHaveAttribute("href", "/mtg/reports");
    expect(section("/mtg/purchases")).toBe("purchases");
    expect(section("/mtg/reports")).toBe("reports");
    expect(section("/mtg/locations")).toBe("locations");
  });

  it("links Storage locations, marked current on its page", async () => {
    mockMe();
    renderPage("/mtg/locations");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const link = within(nav).getByRole("link", { name: "Locations" });
    expect(link).toHaveAttribute("href", "/mtg/locations");
    expect(link).toHaveAttribute("aria-current", "page");
  });

  it("on the Overview only its link is current, not the logo", async () => {
    mockMe();
    renderPage("/mtg/overview");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const current = within(nav).getAllByRole("link").filter((l) => l.getAttribute("aria-current") === "page");
    expect(current.map((l) => l.textContent)).toEqual([expect.stringMatching(/^Overview/)]);
  });

  it("every section has an icon and keeps its name", async () => {
    mockMe();
    renderPage("/mtg/overview");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    for (const name of ["Overview", "Inventory", "Catalog", "Listings", "Orders", "Shipments", "Repricing rules", "Purchases", "Locations", "Reports", "Sync"]) {
      const link = within(nav).getByRole("link", { name: new RegExp(`^${name}`) });
      expect(link.querySelector("svg[aria-hidden='true']")).not.toBeNull();
    }
  });

  it("the footer shows the user, the marketplaces' sync and the UI version (not the API's), no price guide date", async () => {
    mockMe({
      ...me({}, { username: "gab" }),
      markets: [
        { code: "ct", name: "CardTrader", connected: true, status: "ok", last_sync: "2026-11-23T08:00:00Z", handle: "" },
        { code: "cm", name: "Cardmarket", connected: true, status: "error", last_sync: null, handle: "" },
      ],
    });
    renderPage("/mtg/catalog");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByRole("link", { name: /gab/ })).toHaveTextContent("Ggab@gab");
    const ct = within(nav).getByText("CardTrader synced").parentElement!;
    expect(ct).toHaveAttribute("data-status", "ok");
    expect(within(ct).getByLabelText("CardTrader")).toHaveTextContent("CT");
    expect(within(nav).getByText("Cardmarket sync error").parentElement).toHaveAttribute("data-status", "error");
    expect(within(nav).queryByText(/Price guide/)).toBeNull();
    expect(within(nav).getByText(`CardLedger · v${__UI_VERSION__}`)).toBeInTheDocument();
    expect(__UI_VERSION__).toMatch(/^\d+\.\d+\.\d+$/);
    expect(within(nav).queryByText(/API/)).toBeNull();
  });

  it("a marketplace not connected or never synced says so", async () => {
    mockMe(me());
    const { unmount } = renderPage("/mtg/catalog");
    let nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByText("CardTrader not connected")).toBeInTheDocument();
    expect(within(nav).getByText("Cardmarket not connected")).toBeInTheDocument();
    unmount();
    mockMe({ ...me(), markets: [{ code: "ct", name: "CardTrader", connected: true, status: "never", last_sync: null, handle: "" }] });
    renderPage("/mtg/catalog");
    nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByText("CardTrader never synced")).toBeInTheDocument();
  });

  it("the market rows have no Sync: the extension's popup syncs the markets", async () => {
    mockExtension({ available: true, paired: true });
    mockMe(me());
    renderPage("/mtg/catalog");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByText(/^Cardmarket /)).toBeInTheDocument();
    expect(within(nav).queryByRole("button", { name: /^Sync / })).toBeNull();
    expect(within(nav).queryByRole("link", { name: /^Sync / })).toBeNull();
  });

  it("hides zero counters and marks the current section", async () => {
    mockMe();
    renderPage("/mtg/sync/");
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
    renderPage("/mtg/catalog/?q=x");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByRole("link", { name: "Catalog" })).toHaveAttribute("aria-current", "page");
    expect(section("/pokemon/cards/12")).toBe("collection");
    expect(section("/pokemon/inventory")).toBe("collection");
    expect(section("/pokemon")).toBe("overview");
    expect(section("/pokemon/cards/import")).toBe("collection");
    expect(section("/pokemon/catalog")).toBe("catalog");
    expect(section("/pokemon/overview")).toBe("overview");
    expect(section("/pokemon/sale/3")).toBe("sale");
    expect(section("/mtg/shipments")).toBe("shipments");
    expect(section("/mtg/orders")).toBe("orders");
    expect(section("/mtg/orders/4")).toBe("orders");
    expect(section("/mtg/sync")).toBe("sync");
    expect(section("/mtg/account")).toBe("profile");
    expect(section("/mtg/more")).toBeNull(); // it redirects to the account
  });

  it("the sidebar links carry the game of the page", async () => {
    mockMe();
    renderPage("/pokemon/catalog");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    for (const [name, href] of [
      ["Overview", "/pokemon/overview"], ["Inventory", "/pokemon/inventory"], ["Catalog", "/pokemon/catalog"], ["Listings", "/pokemon/sale"],
      ["Orders", "/pokemon/orders"], ["Shipments", "/pokemon/shipments"], ["Sync", "/pokemon/sync"],
    ]) expect(within(nav).getByRole("link", { name })).toHaveAttribute("href", href);
    expect(within(nav).getByRole("link", { name: "CardLedger" })).toHaveAttribute("href", "/pokemon/overview");
  });

  it("the sidebar has the game selector, for every page", async () => {
    mockMe();
    renderPage("/mtg/shipments/zzz/nope");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(await within(nav).findByRole("combobox", { name: "Game" })).toHaveTextContent("Magic: The Gathering");
  });

  it("the game selector heads the pages it filters; the pages the same for every game are outside it", async () => {
    mockMe();
    renderPage("/mtg/orders");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const group = within(nav).getByRole("group", { name: "Pages of this game" });
    expect(await within(group).findByRole("combobox", { name: "Game" })).toBeInTheDocument();
    expect(within(group).getAllByRole("link").map((a) => a.textContent)).toEqual(["Overview", "Inventory", "Catalog", "Listings", "Reports"]);
    for (const name of ["Orders", "Shipments", "Repricing rules", "Purchases", "Locations", "Sync"]) {
      expect(within(group).queryByRole("link", { name })).toBeNull();
      expect(within(nav).getByRole("link", { name })).toBeInTheDocument();
    }
  });

  it("an unknown page is Not found, inside the layout", async () => {
    mockMe();
    renderPage("/mtg/shipments/zzz/nope");
    expect(await screen.findByRole("heading", { name: "Not found" })).toBeInTheDocument();
    expect(screen.getByRole("navigation", { name: "Main navigation" })).toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe("Not found · CardLedger"));
  });


  it("has no phone menu nor floating Scan, whatever the width", async () => {
    vi.stubGlobal("matchMedia", () => ({ matches: true, addEventListener() {}, removeEventListener() {} }));
    mockMe();
    renderPage("/mtg/overview");
    expect(await screen.findByRole("navigation", { name: "Main navigation" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Open menu" })).not.toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Scan cards" })).not.toBeInTheDocument();
  });

  it("the phone's More screen is gone: /<game>/more is Not found", async () => {
    mockMe();
    renderPage("/mtg/more");
    expect(await screen.findByRole("heading", { name: "Not found" })).toBeInTheDocument();
  });

  it("a server error on /api/me/ is shown, not a blank page", async () => {
    vi.mocked(account.getMe).mockRejectedValue(new ApiError("Something went wrong (500) — try again", 500, "server"));
    renderPage("/mtg/shipments/zzz/nope");
    expect(await screen.findByText("Something went wrong (500) — try again")).toHaveAttribute("data-variant", "error");
  });

  it("renders nothing until the user is known", () => {
    vi.mocked(account.getMe).mockReturnValue(new Promise(() => {}));
    renderPage("/mtg/shipments/zzz/nope");
    expect(screen.queryByRole("navigation")).not.toBeInTheDocument();
  });
});
