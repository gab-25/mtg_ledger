import { screen, waitFor, within } from "@testing-library/react";
import { useShownUrl } from "@/test/location";
import * as account from "../api/account";
import * as sale from "../api/sale";
import { mockMe, renderPage } from "../test/renderPage";
import { chooseOption } from "../test/select";
import { gameShort } from "./GameSelect";

vi.mock("../api/account");
vi.mock("../api/sale");

function Probe() {
  const { pathname, search } = useShownUrl();
  return <output data-testid="location">{pathname + search}</output>;
}

describe("GameSelect", () => {
  beforeEach(() => {
    localStorage.clear();
    mockMe();
    vi.mocked(sale.getListings).mockResolvedValue({ stats: { active: 0, value: "0.00", sold_month: 0, to_publish: 0, paused: 0, error: 0, below_market: 0 }, status: "", below_market: false, market: "", by_market: { cm: { active: 0, value: "0.00", sold_month: 0, to_publish: 0, paused: 0, error: 0, below_market: 0 }, ct: { active: 0, value: "0.00", sold_month: 0, to_publish: 0, paused: 0, error: 0, below_market: 0 } }, results: [] });
  });

  it("shows the game of the page and switches to the same page of another game", async () => {
    renderPage("/mtg/sale", <Probe />);
    const [trigger] = await screen.findAllByRole("combobox", { name: "Game" });
    expect(trigger).toHaveTextContent("Magic: The Gathering");
    await chooseOption(trigger, "Pokémon");
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/pokemon\/sale$/));
    expect(account.getMe).toHaveBeenCalledWith("pokemon");
  });

  it("on a page that is the same for every game keeps the page under the new game", async () => {
    renderPage("/mtg/sync", <Probe />);
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const trigger = await within(nav).findByRole("combobox", { name: "Game" });
    expect(trigger).toHaveTextContent("Magic: The Gathering");
    await chooseOption(trigger, "Pokémon");
    await waitFor(() => expect(within(nav).getByRole("combobox", { name: "Game" })).toHaveTextContent("Pokémon"));
    expect(screen.getByTestId("location")).toHaveTextContent(/^\/pokemon\/sync$/);
    expect(localStorage.getItem("lastGame")).toBe("pokemon");
    expect(within(nav).getByRole("link", { name: /Inventory/ })).toHaveAttribute("href", "/pokemon/inventory");
  });

  it("on a page without the game stays there and remembers the game", async () => {
    renderPage("/orders/5", <Probe />);
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(await screen.findByRole("heading", { name: "Not found" })).toBeInTheDocument();
    await chooseOption(within(nav).getByRole("combobox", { name: "Game" }), "Pokémon");
    await waitFor(() => expect(within(nav).getByRole("link", { name: /Inventory/ })).toHaveAttribute("href", "/pokemon/inventory"));
    expect(screen.getByTestId("location")).toHaveTextContent(/^\/orders\/5$/);
    expect(localStorage.getItem("lastGame")).toBe("pokemon");
  });
});

describe("gameShort", () => {
  it("is the initials of the game's words, or the first three letters of one word", () => {
    expect(gameShort("Magic: The Gathering")).toBe("MTG");
    expect(gameShort("Pokémon")).toBe("POK");
    expect(gameShort("One Piece Card Game")).toBe("OPC");
  });
});

describe("GameSelect trigger", () => {
  it("keeps the selected name a direct child of the trigger, so the trigger can clamp it", async () => {
    mockMe();
    renderPage("/mtg/overview");
    const trigger = await screen.findByRole("combobox", { name: "Game" });
    const value = [...trigger.children].find((c) => c.getAttribute("data-slot") === "select-value");
    expect(value).toHaveTextContent("Magic: The Gathering");
  });
});
