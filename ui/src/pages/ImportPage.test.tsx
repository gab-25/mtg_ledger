import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useShownUrl } from "@/test/location";
import { ApiError } from "../api/client";
import * as api from "../api/collection";
import { mockMe, renderPage } from "../test/renderPage";
import { parseCsv, previewCsv } from "./ImportPage";

vi.mock("../api/account");
vi.mock("../api/collection");

const COLUMNS = ["name", "set", "condition", "language", "foil", "quantity", "number", "variant", "cost", "location"];

beforeEach(() => {
  mockMe();
  vi.mocked(api.exportUrl).mockImplementation((game) => `/api/collection/export/?game=${game}`);
  vi.mocked(api.getImportColumns).mockResolvedValue({ columns: COLUMNS });
  vi.mocked(api.getCollection).mockResolvedValue({
    results: [], count: 0, page: 1, num_pages: 1, stats: { total: 0, unique: 0, for_sale: 0, cost_value: null, below_market: 0, not_listed: 0, stale: 0, value_on_sale: null },
    views: { all: 0, below_market: 0, not_listed: 0, stale: 0, bulk: 0 }, view: "all",
    sets: [], categories: [], filtered: false,
  });
});

function Probe() {
  const { pathname, search } = useShownUrl();
  return <output data-testid="location">{pathname + search}</output>;
}

const csv = (text: string, name = "stock.csv") => new File([text], name, { type: "text/csv" });

/** Chooses the file and goes to the columns step (jsdom ignores files set by upload for `required`: submit directly). */
async function chooseFile(file: File) {
  const dialog = await screen.findByRole("dialog", { name: "Import stock from CSV" });
  await userEvent.upload(await within(dialog).findByLabelText("CSV file"), file);
  fireEvent.submit(within(dialog).getByRole("button", { name: "Match columns" }).closest("form")!);
  await within(dialog).findByRole("table", { name: "Columns" });
  return dialog;
}

describe("parseCsv / previewCsv", () => {
  it("reads quoted fields, escaped quotes, CRLF and a BOM", () => {
    expect(parseCsv('﻿name,set\r\n"Bolt, the ""red""",M10\r\n"two\nlines",X\n')).toEqual([
      ["name", "set"], ['Bolt, the "red"', "M10"], ["two\nlines", "X"],
    ]);
  });

  it("matches the header case-insensitively and counts the rows with a name", () => {
    const preview = previewCsv("Name,SET,Comments\nBolt,M10,signed\n,M10,\nGiant Growth,M10,\n", COLUMNS);
    expect(preview.columns).toEqual([
      { name: "Name", field: "name", sample: "Bolt" },
      { name: "SET", field: "set", sample: "M10" },
      { name: "Comments", field: "", sample: "signed" },
    ]);
    expect(preview.rows).toBe(2);
    expect(preview.missing).toEqual([]);
    expect(previewCsv("name,qty\nBolt,2\n", COLUMNS).missing).toEqual(["set"]);
  });

  it("a row is ready with a set and a number or a name; no name column is needed", () => {
    const byNumber = previewCsv("set,number,variant\nM10,149,\nM10,150,foil\n,151,\nM10,,\n", COLUMNS);
    expect(byNumber.rows).toBe(2);
    expect(byNumber.missing).toEqual([]);
    expect(byNumber.columns.map((c) => c.field)).toEqual(["set", "number", "variant"]);
    expect(previewCsv("name,set\nBolt,M10\n,M10\nGiant Growth,\n", COLUMNS).rows).toBe(1);
  });
});

describe("ImportDialog", () => {
  it("the old page opens the dialog over the inventory", async () => {
    renderPage("/mtg/cards/import/", <Probe />);
    await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent("/mtg/inventory?import=1"));
    const dialog = await screen.findByRole("dialog", { name: "Import stock from CSV" });
    expect(await within(dialog).findByLabelText("CSV file")).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Inventory", hidden: true })).toBeInTheDocument();
  });

  it("step 1 lists the accepted columns, only set required", async () => {
    renderPage("/mtg/inventory?import=1");
    const dialog = await screen.findByRole("dialog", { name: "Import stock from CSV" });
    await within(dialog).findByLabelText("CSV file");
    expect(dialog).toHaveTextContent("Columns: name, set, condition, language, foil, quantity, number, variant, cost, location.");
    expect(dialog).toHaveTextContent("Only set is required.");
  });

  it("a file without a name column is not missing anything", async () => {
    renderPage("/mtg/inventory?import=1");
    const dialog = await chooseFile(csv("set,number,variant\nM10,149,foil\n"));
    expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument();
    const rows = within(within(dialog).getByRole("table", { name: "Columns" })).getAllByRole("row").slice(1);
    expect(rows.map((r) => within(r).getAllByRole("cell").map((c) => c.textContent))).toEqual([
      ["set", "Set", "M10"], ["number", "Collector #", "149"], ["variant", "Variant", "foil"],
    ]);
    expect(within(dialog).getByRole("button", { name: "Import 1 row" })).toBeEnabled();
  });

  it("shows the unmatched rows warning apart from the success", async () => {
    vi.mocked(api.importCsv).mockResolvedValue({ messages: [
      { level: "success", text: "Imported: 1 new, 0 updated." },
      { level: "warning", text: "1 rows not imported (no catalog printing): row 3: xyz 999" }] });
    renderPage("/mtg/inventory?import=1");
    const dialog = await chooseFile(csv("set,number\nM10,149\nxyz,999\n"));
    await userEvent.click(within(dialog).getByRole("button", { name: "Import 2 rows" }));
    expect(await within(dialog).findByRole("status")).toHaveTextContent("Imported: 1 new, 0 updated.");
    expect(within(dialog).getByRole("status")).not.toHaveTextContent("not imported");
    expect(within(dialog).getByRole("alert")).toHaveTextContent(/1 rows not imported \(no catalog printing\)/);
  });

  it("step 1 lists the accepted columns", async () => {
    renderPage("/mtg/inventory?import=1");
    const dialog = await screen.findByRole("dialog", { name: "Import stock from CSV" });
    await within(dialog).findByLabelText("CSV file");
    expect(within(dialog).getAllByText("name")[0].tagName).toBe("CODE");
    expect(within(dialog).getByRole("link", { name: "Export CSV" })).toHaveAttribute("href", "/api/collection/export/?game=mtg");
    expect(within(dialog).getByRole("listitem", { current: "step" })).toHaveTextContent("1 · File");
    expect(within(dialog).getByRole("button", { name: "Match columns" })).toBeDisabled();
  });

  it("step 2 shows how the columns are read, then imports and shows the result", async () => {
    vi.mocked(api.importCsv).mockResolvedValue({ messages: [{ level: "success", text: "Import complete: 2 new, 0 updated." }] });
    renderPage("/mtg/inventory?import=1", <Probe />);
    const file = csv("Name,Set,Amount,Comments\nMox Opal,SOM,2,signed?\nBolt,M10,1,\n");
    const dialog = await chooseFile(file);
    expect(within(dialog).getByRole("listitem", { current: "step" })).toHaveTextContent("2 · Match columns");
    expect(dialog).toHaveTextContent("stock.csv");
    const rows = within(within(dialog).getByRole("table", { name: "Columns" })).getAllByRole("row").slice(1);
    expect(rows.map((r) => within(r).getAllByRole("cell").map((c) => c.textContent))).toEqual([
      ["Name", "Card name", "Mox Opal"], ["Set", "Set", "SOM"], ["Amount", "Ignored", "2"], ["Comments", "Ignored", "signed?"],
    ]);
    expect(dialog).toHaveTextContent("Step 2 of 3 · 2 rows ready");
    await userEvent.click(within(dialog).getByRole("button", { name: "Import 2 rows" }));
    expect(api.importCsv).toHaveBeenCalledWith("mtg", file);
    expect(await within(dialog).findByRole("status")).toHaveTextContent("Import complete: 2 new, 0 updated.");
    expect(within(dialog).getByRole("listitem", { current: "step" })).toHaveTextContent("3 · Import");
    await userEvent.click(within(dialog).getByRole("button", { name: "Done" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByTestId("location")).toHaveTextContent(/^\/mtg\/inventory$/);
    expect(await screen.findByText("Import complete: 2 new, 0 updated.")).toBeInTheDocument();
  });

  it("a file without the required columns can't be imported; Back chooses another", async () => {
    renderPage("/mtg/inventory?import=1");
    const dialog = await chooseFile(csv("Card,Qty\nBolt,2\n"));
    expect(within(dialog).getByRole("alert")).toHaveTextContent("Missing required column: set.");
    expect(within(dialog).getByRole("button", { name: /^Import/ })).toBeDisabled();
    await userEvent.click(within(dialog).getByRole("button", { name: "Back" }));
    expect(await within(dialog).findByLabelText("CSV file")).toBeInTheDocument();
  });

  it("shows the server's file error in the dialog", async () => {
    vi.mocked(api.importCsv).mockRejectedValue(
      new ApiError("x", 400, "invalid", undefined, { file: ["Line 2: invalid condition “XX”."] }),
    );
    renderPage("/mtg/inventory?import=1");
    const dialog = await chooseFile(csv("name,set,condition\nBolt,M10,XX\n"));
    await userEvent.click(within(dialog).getByRole("button", { name: "Import 1 row" }));
    expect(await within(dialog).findByText("Line 2: invalid condition “XX”.")).toBeInTheDocument();
  });
});
