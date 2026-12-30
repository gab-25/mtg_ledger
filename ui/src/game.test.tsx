import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { HrefLink } from "@/router/HrefLink";
import { useShownUrl } from "@/test/location";
import * as account from "./api/account";
import * as catalog from "./api/catalog";
import { ApiError } from "./api/client";
import * as collection from "./api/collection";
import type { Collection } from "./api/collection";
import * as orders from "./api/orders";
import * as sale from "./api/sale";
import { gamePath, splitGamePath, switchGamePath } from "./game";
import { collectionRow } from "./test/fixtures";
import { me, mockMe, renderPage } from "./test/renderPage";

vi.mock("./api/account");
vi.mock("./api/catalog");
vi.mock("./api/collection");
vi.mock("./api/orders");
vi.mock("./api/overview");
vi.mock("./api/sale");

describe("gamePath", () => {
  it("prefixes a path with the game", () => {
    expect(gamePath("pokemon")).toBe("/pokemon");
    expect(gamePath("pokemon", "sale")).toBe("/pokemon/sale");
    expect(gamePath("pokemon", "/sale/")).toBe("/pokemon/sale/");
  });
});

describe("splitGamePath", () => {
  it("splits the game from the rest; the print views have none", () => {
    expect(splitGamePath("/mtg/orders/5?tab=packed")).toEqual(["mtg", "orders/5"]);
    expect(splitGamePath("/sync")).toEqual(["sync", ""]); // an unknown game: Not found
    expect(splitGamePath("/orders/print?ids=5")).toBeNull();
    expect(splitGamePath("/")).toBeNull();
  });
});

describe("switchGamePath", () => {
  it("swaps the game and drops what belongs to the old one", () => {
    for (const [from, to] of [
      ["/mtg/sale", "/pokemon/sale"],
      ["/mtg/sale?status=sold", "/pokemon/sale?status=sold"],
      ["/mtg/sale?status=sold&page=3&q=bolt", "/pokemon/sale?status=sold"],
      ["/mtg/sale?q=bolt", "/pokemon/sale"],
      ["/mtg/sale/5?status=sold", "/pokemon/sale?status=sold"],
      ["/mtg/?status=sold&q=x", "/pokemon"],
      ["/mtg/catalog?status=sold", "/pokemon/catalog"],
      ["/mtg/sale/5", "/pokemon/sale"],
      ["/mtg/cards/12", "/pokemon"],
      ["/mtg/cards/import", "/pokemon/cards/import"],
      ["/mtg/catalog?q=x", "/pokemon/catalog"],
      ["/mtg/overview?period=7d", "/pokemon/overview"],
      ["/mtg/reports?range=ytd&market=ct", "/pokemon/reports"],
      ["/mtg/scan/0b1e", "/pokemon/scan"],
      ["/mtg/scan/0b1e/review", "/pokemon/scan"],
      ["/mtg/", "/pokemon"],
      ["/mtg/inventory?view=stale&q=x", "/pokemon/inventory"],
      ["/mtg", "/pokemon"],
      ["/mtg/orders", "/pokemon/orders"],
      ["/mtg/orders/5?tab=packed", "/pokemon/orders/5?tab=packed"],
      ["/mtg/shipments?market=ct", "/pokemon/shipments?market=ct"],
      ["/mtg/settings#preferences", "/pokemon/settings#preferences"],
      ["/mtg/sync", "/pokemon/sync"],
      ["/orders/print?ids=5,7", "/pokemon"],
    ]) expect(switchGamePath(from, "pokemon")).toBe(to);
  });
});

/** Shows where the app is, whatever the page. */
function Probe() {
  const { pathname, search, hash } = useShownUrl();
  return <output data-testid="location">{pathname + search + hash}</output>;
}

const at = (path: string) => renderPage(path, <Probe />);
const location = () => screen.getByTestId("location");

describe("game routes", () => {
  beforeEach(() => {
    localStorage.clear();
    mockMe();
    vi.mocked(catalog.searchCatalog).mockReturnValue(new Promise(() => {}));
  });

  it("/ goes to the Overview of the last game", async () => {
    localStorage.setItem("lastGame", "pokemon");
    at("/");
    await waitFor(() => expect(location()).toHaveTextContent(/^\/pokemon\/overview$/));
  });

  it("/<game> goes to the game's Overview; the Inventory is /<game>/inventory", async () => {
    at("/pokemon");
    await waitFor(() => expect(location()).toHaveTextContent(/^\/pokemon\/overview$/));
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByRole("link", { name: /Inventory/ })).toHaveAttribute("href", "/pokemon/inventory");
  });

  it("/ with a game that no longer exists goes to mtg", async () => {
    localStorage.setItem("lastGame", "chess");
    at("/");
    await waitFor(() => expect(location()).toHaveTextContent(/^\/mtg\/overview$/));
    expect(await screen.findByRole("navigation", { name: "Main navigation" })).toBeInTheDocument();
    expect(account.getMe).not.toHaveBeenCalledWith("chess");
  });

  it("/ without storage goes to mtg", async () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("denied");
    });
    at("/");
    await waitFor(() => expect(location()).toHaveTextContent(/^\/mtg\/overview$/));
  });

  it("an unknown game is not found", async () => {
    at("/chess/catalog");
    expect(await screen.findByRole("heading", { name: "Not found" })).toBeInTheDocument();
    const list = screen.getByRole("list");
    expect(within(list).getByRole("link", { name: "Pokémon" })).toHaveAttribute("href", "/pokemon");
    expect(within(list).getAllByRole("link")).toHaveLength(6);
    expect(catalog.searchCatalog).not.toHaveBeenCalled();
  });

  it("an unknown game is not found even when the API refuses it", async () => {
    vi.mocked(account.getMe).mockImplementation((game) =>
      game === "chess" ? Promise.reject(new ApiError("Unknown game.", 400, "invalid")) : Promise.resolve(me()));
    at("/chess/catalog");
    expect(await screen.findByRole("heading", { name: "Not found" })).toBeInTheDocument();
    const nav = screen.getByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByRole("link", { name: "Inventory" })).toHaveAttribute("href", "/mtg/inventory");
    const list = screen.getByRole("list");
    expect(within(list).getAllByRole("link")).toHaveLength(6);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(account.getMe).not.toHaveBeenCalledWith("chess");
  });

  it("keeps the layout between a game page and a page that is the same for every game, under the game", async () => {
    vi.mocked(sale.getListings).mockReturnValue(new Promise(() => {}));
    vi.mocked(collection.getChoices).mockReturnValue(new Promise(() => {}));
    vi.mocked(orders.getOrders).mockReturnValue(new Promise(() => {}));
    at("/mtg/sale");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    await userEvent.click(within(nav).getByRole("link", { name: /Orders/ }));
    await waitFor(() => expect(location()).toHaveTextContent(/^\/mtg\/orders$/));
    expect(nav).toBeInTheDocument();
  });

  it("opening a game remembers it", async () => {
    at("/lorcana/catalog");
    await waitFor(() => expect(localStorage.getItem("lastGame")).toBe("lorcana"));
  });

  it("switching game never shows the previous game's rows", async () => {
    const counterspell = collectionRow({
      id: 1, name: "Counterspell", set_code: "DMR", image_url: "", image_large_url: "", quantity: 1,
      market_price: "1.00", added_at: "2026-01-05T10:00:00Z",
    });
    const full: Collection = {
      results: [counterspell], count: 1, page: 1, num_pages: 1,
      stats: { total: 1, unique: 1, for_sale: 0, cost_value: null, below_market: 0, not_listed: 0, stale: 0, value_on_sale: "1.00" }, views: { all: 0, below_market: 0, not_listed: 0, stale: 0, bulk: 0 }, view: "all", sets: [], categories: [], filtered: false,
    };
    vi.mocked(collection.getChoices).mockResolvedValue({ conditions: [], languages: [], listing_statuses: [] });
    vi.mocked(collection.getCollection).mockImplementation((game) =>
      game === "mtg" ? Promise.resolve(full) : new Promise(() => {}));
    renderPage("/mtg/inventory", <HrefLink href="/pokemon/inventory">go pokemon</HrefLink>);
    expect(await screen.findByText("Counterspell")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("link", { name: "go pokemon" }));
    await waitFor(() => expect(collection.getCollection).toHaveBeenCalledWith("pokemon", expect.anything()));
    // The layout is back with the new game's counters while its collection is still loading.
    await waitFor(() => expect(account.getMe).toHaveBeenCalledWith("pokemon"));
    await screen.findByRole("navigation", { name: "Main navigation" });
    expect(screen.queryByText("Counterspell")).not.toBeInTheDocument();
  });
});
