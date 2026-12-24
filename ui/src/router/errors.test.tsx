import { screen, within } from "@testing-library/react";
import { mockMe, renderPage } from "../test/renderPage";

vi.mock("../api/account");
// A page that cannot render what it got: the route's error boundary shows the error page instead.
vi.mock("../pages/OverviewPage", () => ({
  default: () => {
    throw new Error("Cannot read the overview");
  },
}));

describe("route errors", () => {
  beforeEach(() => {
    localStorage.clear();
    mockMe();
  });

  it("a page that fails to render shows the error page, inside the layout", async () => {
    const consoleError = vi.spyOn(console, "error").mockImplementation(() => {});
    renderPage("/pokemon/overview");
    expect(await screen.findByRole("heading", { name: "Something went wrong" })).toBeInTheDocument();
    const nav = screen.getByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByRole("link", { name: "Inventory" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Reload" })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Back to overview" })).toHaveAttribute("href", "/pokemon/overview");
    expect(consoleError).toHaveBeenCalledWith(expect.objectContaining({ message: "Cannot read the overview" }));
  });

  it("Reload reloads the page", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const reload = vi.fn();
    vi.stubGlobal("location", { ...window.location, reload });
    renderPage("/mtg/overview");
    (await screen.findByRole("button", { name: "Reload" })).click();
    expect(reload).toHaveBeenCalled();
  });

  it("an unknown game is Not found, with links to the games", async () => {
    renderPage("/xyz/orders");
    expect(await screen.findByRole("heading", { name: "Not found" })).toBeInTheDocument();
    const list = screen.getByRole("list");
    expect(within(list).getByRole("link", { name: "Lorcana" })).toBeInTheDocument();
    expect(within(list).getAllByRole("link")).toHaveLength(6);
    expect(screen.getByRole("navigation", { name: "Main navigation" })).toBeInTheDocument();
  });

  it("an unknown page of a game is Not found, inside the layout", async () => {
    renderPage("/mtg/more");
    expect(await screen.findByRole("heading", { name: "Not found" })).toBeInTheDocument();
    expect(screen.getByRole("navigation", { name: "Main navigation" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Something went wrong" })).toBeNull();
  });
});
