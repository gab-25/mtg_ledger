import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Link } from "@tanstack/react-router";
import * as api from "../api/account";
import type { SellerSettings } from "../api/account";
import { ApiError } from "../api/client";
import * as collection from "../api/collection";
import { me, mockMe, renderPage } from "../test/renderPage";
import { chooseOption } from "../test/select";

vi.mock("../api/account");
vi.mock("../api/collection");

const FIVE_MINUTES_AGO = () => new Date(Date.now() - 5 * 60000).toISOString();
/** The user with CardTrader synced five minutes ago. */
const ctSynced = (base = me()) => ({
  ...base,
  markets: base.markets.map((m) => (m.code === "ct" ? { ...m, connected: true, status: "ok" as const, last_sync: FIVE_MINUTES_AGO() } : m)),
});

const SETTINGS: SellerSettings = {
  auto_import_orders: true, push_prices: false, hold_below_cost: false, default_condition: "NM", price_rounding: "",
};


const ok = (text: string) => ({ messages: [{ level: "success" as const, text }] });

beforeEach(() => {
  vi.mocked(api.getSettings).mockResolvedValue(SETTINGS);
  vi.mocked(api.getCardTraderToken).mockResolvedValue({ set: false, handle: "" });
  vi.mocked(collection.getChoices).mockResolvedValue({
    conditions: [["NM", "Near Mint"], ["EX", "Excellent"]], languages: [], listing_statuses: [],
  });
  mockMe(me({}, {
    username: "gab", first_name: "Gabriele", last_name: "S", full_name: "Gabriele S", email: "gab@example.com",
    is_staff: true, date_joined: "2026-01-05T10:00:00Z", last_login: null,
  }));
});

describe("SettingsPage", () => {
  it("shows the shop, the markets and the preferences, no profile", async () => {
    renderPage("/settings/");
    expect(await screen.findByRole("heading", { level: 1, name: "Settings" })).toBeInTheDocument();
    expect(screen.getByText("How MTG Ledger works with your markets.")).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Profile" })).not.toBeInTheDocument();
    for (const gone of ["First name", "Last name", "Email address", "Username"]) {
      expect(screen.queryByLabelText(gone)).not.toBeInTheDocument();
    }
    expect(screen.queryByText("GS")).not.toBeInTheDocument();
    expect(screen.queryByText(/Member since/)).not.toBeInTheDocument();
    const shop = screen.getByRole("region", { name: "Shop" });
    expect(within(shop).getByText("Printed at the top of the packing slips.")).toBeInTheDocument();
    const ct = screen.getByRole("group", { name: "CardTrader connection" });
    expect(within(ct).getByText("Not connected")).toHaveAttribute("data-tone", "off");
    expect(ct).toHaveTextContent("Synced from the Sync page.");
    expect(screen.getByRole("group", { name: "Cardmarket connection" })).toHaveTextContent("Synced from the Sync page.");
    expect(within(screen.getByRole("group", { name: "Cardmarket connection" })).queryByLabelText(/API token/)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Connect|Settings/ })).not.toBeInTheDocument();
    const markets = screen.getByRole("region", { name: "Connected markets" });
    expect(within(markets).getByRole("group", { name: "CardTrader connection" })).toBeInTheDocument();
    expect(within(markets).queryByText("Coming soon")).not.toBeInTheDocument();
    expect(within(markets).queryByRole("button", { name: /Connect market/ })).not.toBeInTheDocument();
    expect(document.title).toBe("Settings · MTG Ledger");
  });

  it("chooses the theme: saved in this browser and applied at once", async () => {
    localStorage.clear();
    renderPage("/settings/");
    const theme = await screen.findByRole("radiogroup", { name: "Theme" });
    expect(within(theme).getByRole("radio", { name: "System" })).toBeChecked();
    await userEvent.click(within(theme).getByRole("radio", { name: "Dark" }));
    expect(within(theme).getByRole("radio", { name: "Dark" })).toBeChecked();
    expect(localStorage.getItem("theme")).toBe("dark");
    expect(document.documentElement).toHaveAttribute("data-theme", "dark");
    await userEvent.click(within(theme).getByRole("radio", { name: "Light" }));
    expect(document.documentElement).toHaveAttribute("data-theme", "light");
  });

  it("saves the shop name alone (prefilled, no VAT number); errors stay under the field", async () => {
    mockMe(me({}, { username: "gab", full_name: "Gabriele S", first_name: "Gabriele", last_name: "S",
      email: "gab@example.com", shop_name: "Northgate Cards" }));
    vi.mocked(api.updateProfile)
      .mockRejectedValueOnce(new ApiError("x", 400, "invalid", undefined, { shop_name: ["Ensure this field has no more than 120 characters."] }))
      .mockResolvedValueOnce(ok("Profile updated."));
    renderPage("/settings/");
    const shop = await screen.findByLabelText("Shop name");
    expect(screen.queryByLabelText("VAT number")).not.toBeInTheDocument();
    expect(shop).toHaveValue("Northgate Cards");
    expect(shop).toHaveAttribute("maxlength", "120");

    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    const error = await screen.findByText("Ensure this field has no more than 120 characters.");
    expect(error.closest('[data-slot="field"]')).toContainElement(shop);
    await userEvent.clear(shop);
    await userEvent.type(shop, "Southgate");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Profile updated.")).toBeInTheDocument();
    expect(api.updateProfile).toHaveBeenLastCalledWith({ shop_name: "Southgate" });
  });

  it("an empty shop name by default", async () => {
    renderPage("/settings/");
    expect(await screen.findByLabelText("Shop name")).toHaveValue("");
  });

  it("no security section: no password change and no activity", async () => {
    renderPage("/settings/");
    await screen.findByRole("heading", { level: 1, name: "Settings" });
    expect(screen.queryByRole("region", { name: "Security" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /password/i })).not.toBeInTheDocument();
    expect(screen.queryByText("Recent activity")).not.toBeInTheDocument();
  });

  it("selling switches and defaults are saved when changed", async () => {
    vi.mocked(api.updateSettings).mockResolvedValue(ok("Settings saved."));
    renderPage("/settings/");
    const group = await screen.findByRole("group", { name: "Selling settings" });
    const auto = await within(group).findByRole("switch", { name: "Import paid orders automatically" });
    expect(auto).toHaveAttribute("aria-checked", "true");
    expect(within(group).getByRole("switch", { name: "Push price changes to listings" })).toHaveAttribute("aria-checked", "false");
    await userEvent.click(within(group).getByRole("switch", { name: "Hold listings below cost" }));
    expect(api.updateSettings).toHaveBeenLastCalledWith({ hold_below_cost: true });
    expect(await screen.findByText("Settings saved.")).toBeInTheDocument();
    expect(group).toHaveAttribute("id", "selling");
    // The rules always run before a sync: no switch for it.
    expect(within(group).queryByRole("switch", { name: /repricing rules before/i })).toBeNull();

    const condition = screen.getByLabelText("Default condition");
    await vi.waitFor(() => expect(condition).toHaveTextContent("Near Mint"));
    await chooseOption(condition, "Excellent");
    expect(api.updateSettings).toHaveBeenLastCalledWith({ default_condition: "EX" });
    const rounding = screen.getByLabelText("Price rounding");
    expect(rounding).toHaveTextContent("Default (€0.05)");
    await chooseOption(rounding, "€0.05");
    expect(api.updateSettings).toHaveBeenLastCalledWith({ price_rounding: "0.05" });
  });

  it("CardTrader connects like Cardmarket: synced status, no Sync button", async () => {
    mockMe(ctSynced());
    renderPage("/settings/");
    const ct = await screen.findByRole("group", { name: "CardTrader connection" });
    expect(within(ct).getByText("Synced")).toHaveAttribute("data-tone", "ok");
    expect(ct).toHaveTextContent("Last sync 5 minutes ago.");
    // The markets are synced from the Sync page.
    expect(within(ct).queryByRole("button", { name: /^Sync/ })).not.toBeInTheDocument();
  });

  it("opening #cardtrader scrolls to the section", async () => {
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    renderPage("/settings/#cardtrader");
    await screen.findByRole("group", { name: "CardTrader connection" });
    await vi.waitFor(() => expect(scroll).toHaveBeenCalled());
    expect(scroll.mock.contexts[0]).toHaveAttribute("id", "cardtrader");
  });

  describe("connected markets", () => {
    it("no extension pairing: no pair button, no paired browsers", async () => {
      renderPage("/settings/");
      const markets = await screen.findByRole("region", { name: "Connected markets" });
      expect(within(markets).queryByRole("group", { name: "CardLedger extension" })).not.toBeInTheDocument();
      expect(within(markets).queryByRole("button", { name: /pair|revoke/i })).not.toBeInTheDocument();
      expect(screen.queryByRole("list", { name: "Paired browsers" })).not.toBeInTheDocument();
      expect(markets).not.toHaveTextContent(/extension/i);
      expect(within(markets).queryByRole("button", { name: /^Sync/ })).not.toBeInTheDocument();
    });

    it("one row per market with its status and handle", async () => {
      mockMe({
        ...me(),
        markets: [
          { code: "cm", name: "Cardmarket", connected: true, status: "error", last_sync: FIVE_MINUTES_AGO(), handle: "northgate_cards" },
          { code: "ct", name: "CardTrader", connected: true, status: "never", last_sync: null, handle: "NorthgateCards" },
        ],
      });
      renderPage("/settings/");
      const markets = await screen.findByRole("region", { name: "Connected markets" });
      const rows = markets.querySelectorAll("div[data-market]");
      expect([...rows].map((r) => r.getAttribute("data-market"))).toEqual(["ct", "cm"]);
      const [ct, cm] = rows as unknown as HTMLElement[];
      expect(ct).toHaveTextContent("CardTraderNorthgateCards");
      expect(within(ct).getByText("Never synced")).toHaveAttribute("data-tone", "info");
      expect(cm).toHaveTextContent("Cardmarketnorthgate_cards");
      expect(within(cm).getByText("Sync error")).toHaveAttribute("data-tone", "bad");
      expect(cm).toHaveTextContent("The last sync failed. Last sync 5 minutes ago.");
    });
  });

  it("one page, no section nav: the anchors scroll to the sections", async () => {
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    renderPage("/settings#preferences");
    expect(await screen.findByRole("region", { name: "Preferences" })).toBeInTheDocument();
    expect(screen.queryByRole("navigation", { name: "Account sections" })).not.toBeInTheDocument();
    await vi.waitFor(() => expect(scroll.mock.contexts.at(-1)).toHaveAttribute("id", "preferences"));
  });

  it("following the same #anchor link again scrolls again", async () => {
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    renderPage("/settings", <Link to="/settings" hash="cardtrader">Go to CardTrader</Link>);
    const link = await screen.findByRole("link", { name: "Go to CardTrader" });
    await userEvent.click(link);
    await vi.waitFor(() => expect(scroll).toHaveBeenCalledTimes(1));
    expect(scroll.mock.contexts[0]).toHaveAttribute("id", "cardtrader");
    await userEvent.click(link);
    await vi.waitFor(() => expect(scroll).toHaveBeenCalledTimes(2));
    expect(scroll.mock.contexts[1]).toHaveAttribute("id", "cardtrader");
  });

  describe("CardTrader API token", () => {
    const ctGroup = async () => within(await screen.findByRole("group", { name: "CardTrader connection" }));

    it("asks for the token when it is missing, with a link to generate one", async () => {
      renderPage("/settings/");
      const ct = await ctGroup();
      expect(await ct.findByText("API token missing")).toBeInTheDocument();
      const field = ct.getByLabelText("CardTrader API token");
      expect(field).toHaveAttribute("type", "password");
      expect(ct.getByRole("button", { name: "Save token" })).toBeInTheDocument();
      expect(ct.getByRole("link", { name: "Generate a token on CardTrader" }))
        .toHaveAttribute("href", "https://www.cardtrader.com/en/full_api_app");
    });

    it("saves the token, shows the handle and empties the field", async () => {
      vi.mocked(api.setCardTraderToken).mockResolvedValue({ set: true, handle: "gab-cards" });
      renderPage("/settings/");
      const ct = await ctGroup();
      await userEvent.type(await ct.findByLabelText("CardTrader API token"), "secret-token");
      vi.mocked(api.getCardTraderToken).mockResolvedValue({ set: true, handle: "gab-cards" });
      await userEvent.click(ct.getByRole("button", { name: "Save token" }));
      expect(api.setCardTraderToken).toHaveBeenCalledWith("secret-token");
      expect(await ct.findByText("Connected as gab-cards")).toBeInTheDocument();
      expect(ct.getByRole("button", { name: "Remove token" })).toBeInTheDocument();
      expect(document.body).not.toHaveTextContent("secret-token");
      expect(ct.queryByLabelText("CardTrader API token")).not.toBeInTheDocument();
    });

    it("keeps the field empty after a save when the form stays visible", async () => {
      vi.mocked(api.setCardTraderToken).mockResolvedValue({ set: false, handle: "" });
      renderPage("/settings/");
      const ct = await ctGroup();
      const field = await ct.findByLabelText("CardTrader API token");
      await userEvent.type(field, "abc");
      await userEvent.click(ct.getByRole("button", { name: "Save token" }));
      await vi.waitFor(() => expect(field).toHaveValue(""));
    });

    it("shows the server's message under the field when the token is refused", async () => {
      vi.mocked(api.setCardTraderToken).mockRejectedValue(
        new ApiError("CardTrader did not accept this token.", 400, "invalid", undefined,
          { token: ["CardTrader did not accept this token."] }));
      renderPage("/settings/");
      const ct = await ctGroup();
      await userEvent.type(await ct.findByLabelText("CardTrader API token"), "bad");
      await userEvent.click(ct.getByRole("button", { name: "Save token" }));
      expect(await ct.findByText("CardTrader did not accept this token.")).toBeInTheDocument();
      expect(ct.getByText("API token missing")).toBeInTheDocument();
    });

    it("removes the token and goes back to missing", async () => {
      vi.mocked(api.getCardTraderToken).mockResolvedValue({ set: true, handle: "gab-cards" });
      vi.mocked(api.clearCardTraderToken).mockImplementation(async () => {
        vi.mocked(api.getCardTraderToken).mockResolvedValue({ set: false, handle: "" });
      });
      renderPage("/settings/");
      const ct = await ctGroup();
      expect(await ct.findByText("Connected as gab-cards")).toBeInTheDocument();
      await userEvent.click(ct.getByRole("button", { name: "Remove token" }));
      expect(api.clearCardTraderToken).toHaveBeenCalled();
      expect(await ct.findByText("API token missing")).toBeInTheDocument();
    });
  });
});
