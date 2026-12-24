import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../api/purchases";
import { ApiError } from "../api/client";
import { chooseOption } from "../test/select";
import { mockMe, renderPage } from "../test/renderPage";

vi.mock("../api/account");
vi.mock("../api/purchases");

const empty: api.Purchases = {
  tab: "all", tabs: [{ key: "all", label: "All lots", count: 0 }],
  kpis: { spent_30d: "0.00", lots_30d: 0, cards_30d: 0, waiting: 0, waiting_cards: 0 },
  results: [], count: 0, page: 1, num_pages: 1,
};

describe("PurchaseDialog", () => {
  beforeEach(() => {
    localStorage.clear();
    mockMe();
    vi.mocked(api.getPurchases).mockResolvedValue(empty);
    vi.mocked(api.getNextCode).mockResolvedValue({ code: "PL-0420" });
    vi.mocked(api.createPurchase).mockResolvedValue({ messages: [{ level: "success", text: "Lot PL-0420 created." }], id: 20, code: "PL-0420" });
    vi.mocked(api.uploadAttachment).mockResolvedValue({ messages: [] });
  });

  it("opens from + New purchase and creates the lot, then uploads the files", async () => {
    renderPage("/mtg/purchases");
    await userEvent.click(await screen.findByRole("link", { name: "+ New purchase" }));
    const dialog = await screen.findByRole("dialog", { name: "New purchase" });
    expect(await within(dialog).findByText(/Creates lot PL-0420\. Cards get this lot when you add or scan them\./)).toBeInTheDocument();
    const types = within(dialog).getByRole("radiogroup", { name: "Purchase type" });
    expect(within(types).getByRole("radio", { name: "Collection" })).toHaveAttribute("aria-checked", "true");
    await userEvent.click(within(types).getByRole("radio", { name: "Buylist" }));
    expect(within(types).getByRole("radio", { name: "Buylist" })).toHaveAttribute("aria-checked", "true");

    await userEvent.type(within(dialog).getByLabelText("Seller"), "Alessia Greco");
    await userEvent.type(within(dialog).getByLabelText("Where"), "In store · Torino");
    await userEvent.type(within(dialog).getByLabelText("Cards (approx.)"), "670");
    await userEvent.type(within(dialog).getByLabelText("Price paid (€)"), "520,00");
    await chooseOption(within(dialog).getByLabelText("Paid by"), "Cash");
    const date = within(dialog).getByLabelText("Date");
    await userEvent.clear(date);
    await userEvent.type(date, "2026-11-17");
    await userEvent.type(within(dialog).getByLabelText("Next step"), "Sort and grade");
    await userEvent.type(within(dialog).getByLabelText("Notes"), "Two binders.");
    const file = new File(["x"], "receipt.pdf", { type: "application/pdf" });
    await userEvent.upload(within(dialog).getByLabelText("Receipt or photos"), file);
    expect(dialog).toHaveTextContent("receipt.pdf");

    await userEvent.click(within(dialog).getByRole("button", { name: "Create lot" }));
    await waitFor(() => expect(api.createPurchase).toHaveBeenCalledWith({
      type: "buylist", seller: "Alessia Greco", where: "In store · Torino", cards_estimate: 670, price_paid: "520.00",
      paid_by: "cash", bought_on: "2026-11-17", next_step: "Sort and grade", notes: "Two binders.",
    }));
    await waitFor(() => expect(api.uploadAttachment).toHaveBeenCalledWith(20, file));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await screen.findByText("Lot PL-0420 created.")).toBeInTheDocument();
  });

  it("shows field errors and stays open", async () => {
    vi.mocked(api.createPurchase).mockRejectedValue(
      new ApiError("Enter a price.", 400, "invalid", undefined, { price_paid: ["Enter a price."] }),
    );
    renderPage("/mtg/purchases?purchase=new");
    const dialog = await screen.findByRole("dialog", { name: "New purchase" });
    await userEvent.type(within(dialog).getByLabelText("Price paid (€)"), "x");
    await userEvent.click(within(dialog).getByRole("button", { name: "Create lot" }));
    expect(await within(dialog).findByText("Enter a price.")).toBeInTheDocument();
    expect(api.uploadAttachment).not.toHaveBeenCalled();
  });

  it("a file that fails to upload is said, the lot stays created", async () => {
    vi.mocked(api.uploadAttachment).mockRejectedValue(new Error("File too large"));
    renderPage("/mtg/purchases?purchase=new");
    const dialog = await screen.findByRole("dialog", { name: "New purchase" });
    await userEvent.type(within(dialog).getByLabelText("Price paid (€)"), "10");
    await userEvent.upload(within(dialog).getByLabelText("Receipt or photos"), new File(["x"], "big.jpg", { type: "image/jpeg" }));
    await userEvent.click(within(dialog).getByRole("button", { name: "Create lot" }));
    expect(await screen.findByText("big.jpg was not uploaded: File too large")).toBeInTheDocument();
    expect(screen.getByText("Lot PL-0420 created.")).toBeInTheDocument();
  });

  it("Cancel closes it", async () => {
    renderPage("/mtg/purchases?purchase=new");
    const dialog = await screen.findByRole("dialog", { name: "New purchase" });
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(api.createPurchase).not.toHaveBeenCalled();
  });
});
