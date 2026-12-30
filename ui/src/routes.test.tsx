import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useShownUrl } from "@/test/location";
import * as collection from "./api/collection";
import * as orders from "./api/orders";
import * as sale from "./api/sale";
import { mockMe, renderPage } from "./test/renderPage";

vi.mock("./api/account");
vi.mock("./api/collection");
vi.mock("./api/orders");
vi.mock("./api/overview");
vi.mock("./api/sale");

/** Shows where the app is, whatever the page. */
function Probe() {
  const { pathname, search, hash } = useShownUrl();
  return <output data-testid="location">{pathname + search + hash}</output>;
}

const at = (path: string) => renderPage(path, <Probe />);
const location = () => screen.getByTestId("location");

describe("routes", () => {
  beforeEach(() => {
    mockMe();
  });

  it("/ goes to the Overview", async () => {
    at("/");
    await waitFor(() => expect(location()).toHaveTextContent(/^\/overview$/));
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    expect(within(nav).getByRole("link", { name: /Inventory/ })).toHaveAttribute("href", "/inventory");
  });

  it("keeps the layout between pages", async () => {
    vi.mocked(sale.getListings).mockReturnValue(new Promise(() => {}));
    vi.mocked(collection.getChoices).mockReturnValue(new Promise(() => {}));
    vi.mocked(orders.getOrders).mockReturnValue(new Promise(() => {}));
    at("/sale");
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    await userEvent.click(within(nav).getByRole("link", { name: /Orders/ }));
    await waitFor(() => expect(location()).toHaveTextContent(/^\/orders$/));
    expect(nav).toBeInTheDocument();
  });
});
