import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../api/purchases";
import type { LotDetail, LotRow, Purchases } from "../api/purchases";
import { chooseOption } from "../test/select";
import { useShownUrl } from "@/test/location";
import { me, mockMe, renderPage } from "../test/renderPage";

vi.mock("../api/account");
vi.mock("../api/purchases");

/** The URL on screen. */
function Probe() {
  const { pathname, search } = useShownUrl();
  return <output data-testid="location">{pathname + search}</output>;
}

const row = (over: Partial<LotRow> = {}): LotRow => ({
  id: 12, code: "PL-0412", type: "collection", seller: "Davide Ferri", where: "Torino", cards_estimate: 3800, cards: 3820,
  price_paid: "2400.00", paid_by: "bank_transfer", bought_on: "2026-11-14", next_step: "List the rest", status: "listing",
  created_at: "2026-11-14T10:00:00Z", ...over,
});

const detail = (over: Partial<LotDetail> = {}): LotDetail => ({
  ...row(), notes: "Two binders.", attachments: [{ id: 5, name: "receipt.pdf", url: "/media/receipt.pdf", uploaded_at: "2026-11-14T10:00:00Z" }],
  progress: { sorted: 3820, graded: 3820, priced: 3410, listed: 2646, total: 3820 },
  unlisted: 1174, ...over,
});

const page = (over: Partial<Purchases> = {}): Purchases => ({
  tab: "all",
  tabs: [
    { key: "all", label: "All lots", count: 64 }, { key: "to_grade", label: "To grade", count: 2 },
    { key: "listing", label: "Listing", count: 1 }, { key: "done", label: "Done", count: 61 },
  ],
  kpis: { spent_30d: "6830.00", lots_30d: 7, cards_30d: 9420, waiting: 2, waiting_cards: 3310 },
  results: [
    row(),
    row({ id: 13, code: "PL-0419", type: "buylist", seller: "Kevin Moretti", where: "mail-in", cards: null, price_paid: "410.00",
      status: "in_post", bought_on: "2026-11-21" }),
  ],
  count: 64, page: 1, num_pages: 4, ...over,
});

const done = { messages: [{ level: "success" as const, text: "Done." }] };

describe("PurchasesPage", () => {
  beforeEach(() => {
    localStorage.clear();
    mockMe(me({}, {}));
    vi.mocked(api.getPurchases).mockResolvedValue(page());
    vi.mocked(api.getPurchase).mockResolvedValue(detail());
    vi.mocked(api.getNextCode).mockResolvedValue({ code: "PL-0420" });
    for (const fn of [api.updatePurchase, api.deletePurchase, api.listLot, api.deleteAttachment, api.uploadAttachment]) {
      vi.mocked(fn).mockResolvedValue(done);
    }
  });

  it("sorts by Paid from its header", async () => {
    const user = userEvent.setup();
    renderPage("/mtg/purchases");
    await user.click(await screen.findByRole("button", { name: /^Paid, / }));
    await user.click(await screen.findByRole("button", { name: "Descending" }));
    await waitFor(() => expect(api.getPurchases).toHaveBeenLastCalledWith(new URLSearchParams("ordering=-paid&tab=all")));
  });

  it("filters by seller from its header, keeping the tab", async () => {
    const user = userEvent.setup();
    renderPage("/mtg/purchases?tab=listing&page=2");
    await user.click(await screen.findByRole("button", { name: /^Seller, / }));
    await user.type(await screen.findByRole("textbox", { name: "Seller" }), "kev");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getPurchases).toHaveBeenLastCalledWith(new URLSearchParams("tab=listing&seller=kev")));
    expect(screen.getByText("Seller: kev")).toBeInTheDocument();
  });

  it("no lots for a filter keep the headers and the chips; the tab counts are the response's", async () => {
    vi.mocked(api.getPurchases).mockResolvedValue(page({ results: [], count: 0, num_pages: 1 }));
    renderPage("/mtg/purchases?status=done");
    expect(await screen.findByText("No lots here.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Status, / })).toBeInTheDocument();
    expect(screen.getByText("Status: Done")).toBeInTheDocument();
    expect(within(screen.getByRole("navigation", { name: "Lot status" })).getByRole("link", { name: "To grade 2" })).toBeInTheDocument();
  });

  it("shows the figures, the tabs and the lots", async () => {
    renderPage("/mtg/purchases");
    expect(await screen.findByRole("heading", { level: 1, name: "Purchases" })).toBeInTheDocument();
    expect(document.title).toBe("Purchases · CardLedger");
    expect(api.getPurchases).toHaveBeenCalledWith(new URLSearchParams("tab=all"));
    expect(screen.getByRole("link", { name: "+ New purchase" })).toHaveAttribute("href", "/mtg/purchases?purchase=new");
    expect(screen.queryByText("Buylist prices")).toBeNull();

    const kpis = screen.getByRole("region", { name: "Purchase figures" });
    expect(kpis).toHaveTextContent("Spent · 30d€6,8307 lots, 9,420 cards");
    expect(kpis).not.toHaveTextContent(/trend|value bought/i);
    expect(kpis).toHaveTextContent("Waiting to process2 lots3,310 cards not yet graded");
    expect(within(kpis).getByText("3,310 cards not yet graded")).toHaveAttribute("data-tone", "warn");

    const tabs = screen.getByRole("navigation", { name: "Lot status" });
    expect(within(tabs).getByRole("link", { name: /All lots/ })).toHaveAttribute("aria-current", "true");
    expect(within(tabs).getByRole("link", { name: /To grade/ })).toHaveAttribute("href", "/mtg/purchases?tab=to_grade");

    const rows = within(screen.getByRole("region", { name: "Lots" })).getAllByRole("row");
    expect(rows[1]).toHaveTextContent("PL-0412");
    expect(rows[1]).toHaveTextContent("Davide FerriCollection buy · Torino");
    expect(rows[1]).toHaveTextContent("14 Nov 2026");
    expect(rows[1]).toHaveTextContent("14 Nov 20263,820€2,400.00Listing");
    expect(rows[0]).not.toHaveTextContent(/trend|return/i);
    expect(within(rows[1]).getByText("Listing")).toHaveAttribute("data-tone", "info");
    expect(rows[2]).toHaveTextContent("Kevin MorettiBuylist · mail-in");
    expect(within(rows[2]).getByText("In the post")).toHaveAttribute("data-tone", "off");
    expect(screen.getByText("Select a lot to see its detail.")).toBeInTheDocument();
  });

  it("selecting a lot shows its detail, progress and attachments", async () => {
    renderPage("/pokemon/purchases");
    const rows = within(await screen.findByRole("region", { name: "Lots" })).getAllByRole("row");
    await userEvent.click(rows[1]);
    const aside = screen.getByRole("complementary", { name: "Lot detail" });
    expect(await within(aside).findByRole("heading", { name: "PL-0412" })).toBeInTheDocument();
    expect(api.getPurchase).toHaveBeenCalledWith(12);
    expect(rows[1]).toHaveAttribute("aria-selected", "true");
    expect(aside).toHaveTextContent("Collection buy · Davide Ferri, Torino");
    expect(aside).toHaveTextContent("Paid €2,400.00 by bank transfer · 14 Nov 2026");
    const listed = within(aside).getByRole("progressbar", { name: "Listed" });
    expect(listed).toHaveAttribute("aria-valuenow", "2646");
    expect(listed).toHaveAttribute("data-tone", "info");
    expect(within(aside).getByRole("progressbar", { name: "Sorted" })).toHaveAttribute("data-tone", "ok");
    expect(aside).toHaveTextContent("Priced3,410 / 3,820");
    expect(aside).not.toHaveTextContent(/trend|top card|return/i);
    expect(within(aside).getByRole("link", { name: "receipt.pdf" })).toHaveAttribute("href", "/media/receipt.pdf");
    expect(within(aside).getByRole("textbox", { name: "Notes" })).toHaveValue("Two binders.");
    expect(within(aside).getByRole("link", { name: "Open lot" })).toHaveAttribute("href", "/pokemon/inventory?lot=PL-0412");
  });

  it("the status select saves the lot; notes save when changed", async () => {
    renderPage("/mtg/purchases?lot=12");
    const aside = await screen.findByRole("complementary", { name: "Lot detail" });
    const status = await within(aside).findByLabelText("Status");
    expect(status).toHaveTextContent("Listing");
    await chooseOption(status, "Done");
    await waitFor(() => expect(api.updatePurchase).toHaveBeenCalledWith(12, { status: "done" }));

    expect(within(aside).queryByRole("button", { name: "Save notes" })).toBeNull();
    const notes = within(aside).getByRole("textbox", { name: "Notes" });
    await userEvent.type(notes, " Check foils.");
    await userEvent.click(within(aside).getByRole("button", { name: "Save notes" }));
    await waitFor(() => expect(api.updatePurchase).toHaveBeenCalledWith(12, { notes: "Two binders. Check foils." }));
  });

  it("List N cards asks on which markets, then lists the lot", async () => {
    renderPage("/mtg/purchases?lot=12");
    const aside = await screen.findByRole("complementary", { name: "Lot detail" });
    await userEvent.click(await within(aside).findByRole("button", { name: "List 1,174 cards" }));
    const form = within(aside).getByRole("form", { name: "List the lot" });
    await userEvent.click(within(form).getByRole("checkbox", { name: /Cardmarket/ }));
    await userEvent.click(within(form).getByRole("button", { name: "List 1,174 cards" }));
    await waitFor(() => expect(api.listLot).toHaveBeenCalledWith(12, ["ct"]));
    expect(await screen.findByText("Done.")).toBeInTheDocument();
  });

  it("List is disabled when every card is listed", async () => {
    vi.mocked(api.getPurchase).mockResolvedValue(detail({ unlisted: 0 }));
    renderPage("/mtg/purchases?lot=12");
    expect(await screen.findByRole("button", { name: "List 0 cards" })).toBeDisabled();
  });

  it("Delete lot asks first; there is no Allocate cost", async () => {
    const confirm = vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValue(true);
    renderPage("/mtg/purchases?lot=12");
    const remove = await screen.findByRole("button", { name: "Delete lot" });
    expect(screen.queryByRole("button", { name: /Allocate/ })).toBeNull();
    await userEvent.click(remove);
    expect(api.deletePurchase).not.toHaveBeenCalled();
    await userEvent.click(remove);
    await waitFor(() => expect(api.deletePurchase).toHaveBeenCalledWith(12));
    expect(await screen.findByText("Select a lot to see its detail.")).toBeInTheDocument();
    confirm.mockRestore();
  });

  it("uploads a file and links the attachment to its /media/purchases URL", async () => {
    const url = "/media/purchases/3f9a1c2e7b.pdf";
    vi.mocked(api.getPurchase).mockResolvedValue({
      ...detail(), attachments: [{ id: 6, name: "receipt.pdf", url, uploaded_at: "2026-11-14T10:00:00Z" }],
    });
    renderPage("/mtg/purchases?lot=12");
    const aside = await screen.findByRole("complementary", { name: "Lot detail" });
    const file = new File(["%PDF"], "receipt.pdf", { type: "application/pdf" });
    await userEvent.upload(await within(aside).findByLabelText("Attachment file"), file);
    await waitFor(() => expect(api.uploadAttachment).toHaveBeenCalledWith(12, file));
    expect(within(aside).getByRole("link", { name: "receipt.pdf" })).toHaveAttribute("href", url);
  });

  it("uploads and removes attachments", async () => {
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
    renderPage("/mtg/purchases?lot=12");
    const aside = await screen.findByRole("complementary", { name: "Lot detail" });
    const file = new File(["%PDF"], "photo.pdf", { type: "application/pdf" });
    await userEvent.upload(await within(aside).findByLabelText("Attachment file"), file);
    await waitFor(() => expect(api.uploadAttachment).toHaveBeenCalledWith(12, file));
    await userEvent.click(within(aside).getByRole("button", { name: "Remove receipt.pdf" }));
    await waitFor(() => expect(api.deleteAttachment).toHaveBeenCalledWith(12, 5));
    confirm.mockRestore();
  });
});

describe("URL", () => {
  beforeEach(() => {
    mockMe(me({}, {}));
    vi.mocked(api.getPurchases).mockResolvedValue(page());
  });

  it("an unknown tab, lot, purchase or param is dropped; the default tab is not written", async () => {
    renderPage("/mtg/purchases?tab=boh&lot=abc&purchase=zzz&zzz=1", <Probe />);
    await screen.findByRole("heading", { level: 1, name: "Purchases" });
    expect(api.getPurchases).toHaveBeenLastCalledWith(new URLSearchParams("tab=all"));
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/purchases$/));
    expect(screen.queryByRole("dialog")).toBeNull();
    const tabs = screen.getByRole("navigation", { name: "Lot status" });
    expect(within(tabs).getByRole("link", { name: /All lots/ })).toHaveAttribute("href", "/mtg/purchases");
  });

  it("?tab=all is the default and leaves the URL", async () => {
    renderPage("/mtg/purchases?tab=all&page=2", <Probe />);
    await screen.findByRole("heading", { level: 1, name: "Purchases" });
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/purchases\?page=2$/));
  });
});
