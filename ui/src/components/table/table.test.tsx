import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ColumnDef } from "@tanstack/react-table";
import DataTable from "@/components/DataTable";
import { useShownUrl } from "@/test/location";
import { renderWithRouter } from "@/test/renderPage";
import { useTableSearch } from "@/table/useTableSearch";

type Row = { id: number; name: string; price: string; status: string; year: number };

const columns: ColumnDef<Row, any>[] = [
  { id: "name", header: "Name", cell: ({ row }) => row.original.name },
  { id: "price", header: "Price", cell: ({ row }) => row.original.price, meta: { sort: "price", filters: [{ kind: "range", param: "price", label: "Price" }] } },
  {
    id: "status",
    header: "Status",
    cell: ({ row }) => row.original.status,
    meta: {
      filters: [{
        kind: "enum", param: "status", label: "Status",
        options: [{ value: "to_publish", label: "To publish" }, { value: "error", label: "Error" }, { value: "live", label: "Live" }],
      }],
    },
  },
  { id: "year", header: "Year", cell: ({ row }) => row.original.year, meta: { sort: "year", sortDescFirst: true } },
  { id: "added", header: () => <span>Added</span>, cell: () => "", meta: { label: "Date added", sort: "added" } },
  { id: "sold", header: "Sold", cell: () => "", meta: { filters: [{ kind: "dates", param: "sold", label: "Sold" }, { kind: "text", param: "buyer", label: "Buyer" }] } },
];

const rows: Row[] = [{ id: 1, name: "Bolt", price: "1.00", status: "live", year: 2010 }];

function Probe() {
  const { search } = useShownUrl();
  return <output aria-label="url">{search}</output>;
}

/** The table, with the search `q` as an extra chip as a page would. */
function Table() {
  const q = useTableSearch().search.q;
  const extraChips = q ? [{ label: `Search: ${q}`, clear: { q: undefined } }] : undefined;
  return <DataTable columns={columns} data={rows} empty="Nothing" getRowId={(r) => String(r.id)} extraChips={extraChips} />;
}

function setup(path = "/t") {
  const user = userEvent.setup();
  renderWithRouter(
    <>
      <Table />
      <Probe />
    </>,
    path,
  );
  return user;
}

const url = () => screen.getByLabelText("url");
const header = (name: string) => screen.getByRole("button", { name: new RegExp(`^${name}, `) });
const th = (name: string) => screen.getByRole("columnheader", { name: new RegExp(`^${name}`) });

describe("DataTable column headers", () => {
  it("keeps plain titles for columns without sort or filters", () => {
    setup();
    expect(screen.getByRole("columnheader", { name: "Name" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Name/ })).not.toBeInTheDocument();
    expect(header("Price")).toHaveAccessibleName("Price, sort and filter");
    expect(header("Status")).toHaveAccessibleName("Status, filter");
    expect(header("Year")).toHaveAccessibleName("Year, sort");
    expect(header("Date added")).toHaveAccessibleName("Date added, sort");
  });

  it("the header's accessible name tells its sort and filter", () => {
    setup("/t?ordering=-price&price_min=5&status=error");
    expect(header("Price")).toHaveAccessibleName("Price, sorted descending, filtered — sort and filter");
    expect(header("Status")).toHaveAccessibleName("Status, filtered — filter");
    expect(header("Year")).toHaveAccessibleName("Year, sort");
  });

  it("a descending-first key's header is named sorted descending", () => {
    setup("/t?ordering=year");
    expect(header("Year")).toHaveAccessibleName("Year, sorted descending — sort");
  });

  it("Clear with no filter set closes the menu without navigating", async () => {
    const user = setup("/t?page=2");
    await user.click(header("Price"));
    await user.click(await screen.findByRole("button", { name: "Clear" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(url()).toHaveTextContent(/^\?page=2$/);
  });

  it("sorts asc then desc then default", async () => {
    const user = setup();
    expect(th("Price")).not.toHaveAttribute("aria-sort");
    await user.click(header("Price"));
    await user.click(await screen.findByRole("button", { name: "Ascending" }));
    await vi.waitFor(() => expect(url()).toHaveTextContent(/^\?ordering=price$/));
    expect(screen.queryByRole("button", { name: "Ascending" })).not.toBeInTheDocument();
    expect(th("Price")).toHaveAttribute("aria-sort", "ascending");

    await user.click(header("Price"));
    await user.click(await screen.findByRole("button", { name: "Descending" }));
    await vi.waitFor(() => expect(url()).toHaveTextContent(/^\?ordering=-price$/));
    expect(th("Price")).toHaveAttribute("aria-sort", "descending");

    await user.click(header("Price"));
    await user.click(await screen.findByRole("button", { name: "Default" }));
    await vi.waitFor(() => expect(url()).toBeEmptyDOMElement());
    expect(th("Price")).not.toHaveAttribute("aria-sort");
  });

  it("reads a descending-first key the other way round", async () => {
    const user = setup("/t?ordering=year");
    expect(th("Year")).toHaveAttribute("aria-sort", "descending");
    await user.click(header("Year"));
    await user.click(await screen.findByRole("button", { name: "Ascending" }));
    await vi.waitFor(() => expect(url()).toHaveTextContent(/^\?ordering=-year$/));
    expect(th("Year")).toHaveAttribute("aria-sort", "ascending");
    await user.click(header("Year"));
    await user.click(await screen.findByRole("button", { name: "Descending" }));
    await vi.waitFor(() => expect(url()).toHaveTextContent(/^\?ordering=year$/));
  });

  it("enum filter applies on Apply only", async () => {
    const user = setup();
    header("Status").focus();
    await user.keyboard("{Enter}");
    const dialog = await screen.findByRole("dialog");
    await user.click(within(dialog).getByRole("checkbox", { name: "To publish" }));
    await user.click(within(dialog).getByRole("checkbox", { name: "Error" }));
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(header("Status")).toHaveFocus();
    expect(url()).toBeEmptyDOMElement();

    await user.keyboard(" ");
    const again = await screen.findByRole("dialog");
    expect(within(again).getByRole("checkbox", { name: "To publish" })).not.toBeChecked();
    // Clicked in the other order: the URL lists them in the options' order.
    await user.click(within(again).getByRole("checkbox", { name: "Error" }));
    await user.click(within(again).getByRole("checkbox", { name: "To publish" }));
    await user.click(within(again).getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(url()).toHaveTextContent(/^\?status=to_publish,error$/));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("range with one end", async () => {
    const user = setup();
    await user.click(header("Price"));
    await user.type(await screen.findByRole("textbox", { name: "Min" }), "5");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(url()).toHaveTextContent(/^\?price_min=5$/));

    await user.click(header("Price"));
    const min = await screen.findByRole("textbox", { name: "Min" });
    expect(min).toHaveValue("5");
    await user.clear(min);
    await user.type(min, "{Enter}");
    await vi.waitFor(() => expect(url()).toBeEmptyDOMElement());
  });

  it("dates and text filters write their params; Clear removes the column's", async () => {
    const user = setup("/t?status=error");
    await user.click(header("Sold"));
    const dialog = await screen.findByRole("dialog");
    await user.type(within(dialog).getByLabelText("From"), "2026-01-02");
    await user.type(within(dialog).getByRole("textbox", { name: "Buyer" }), "anna");
    await user.click(within(dialog).getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(url()).toHaveTextContent(/^\?status=error&sold_from=2026-01-02&buyer=anna$/));
    expect(screen.getByText("Sold: from 2026-01-02")).toBeInTheDocument();

    await user.click(header("Sold"));
    await user.click(await screen.findByRole("button", { name: "Clear" }));
    await vi.waitFor(() => expect(url()).toHaveTextContent(/^\?status=error$/));
  });

  it("normalises range ends: comma as decimal point, not a number dropped", async () => {
    const user = setup();
    await user.click(header("Price"));
    await user.type(await screen.findByRole("textbox", { name: "Min" }), "9,5");
    await user.type(screen.getByRole("textbox", { name: "Max" }), "abc");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(url()).toHaveTextContent(/^\?price_min=9\.5$/));
  });

  it("does not navigate when Apply changes nothing", async () => {
    const user = setup("/t?page=3&status=error,to_publish");
    await user.click(header("Status"));
    await user.click(await screen.findByRole("button", { name: "Apply" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(url()).toHaveTextContent(/^\?page=3&status=error,to_publish$/);
  });

  it("ignores values the schema would drop", () => {
    setup("/t?status=bogus&price_min=abc");
    expect(screen.queryByRole("list", { name: "Active filters" })).not.toBeInTheDocument();
    expect(header("Status")).not.toHaveAttribute("data-filtered");
    expect(header("Price")).not.toHaveAttribute("data-filtered");
  });

  it("marks Default only without any ordering", async () => {
    const user = setup("/t?ordering=year");
    await user.click(header("Price"));
    expect(await screen.findByRole("button", { name: "Default" })).toHaveAttribute("aria-pressed", "false");
    await user.keyboard("{Escape}");
    await user.click(header("Year"));
    expect(await screen.findByRole("button", { name: "Descending" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: "Default" })).toHaveAttribute("aria-pressed", "false");
  });

  it("drops page", async () => {
    const user = setup("/t?page=3");
    await user.click(header("Price"));
    await user.type(await screen.findByRole("textbox", { name: "Max" }), "9.5");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await vi.waitFor(() => expect(url()).toHaveTextContent(/^\?price_max=9\.5$/));
  });

  it("active chips", async () => {
    const user = setup("/t?status=error,to_publish&price_min=5&q=bolt");
    const chips = screen.getByRole("list", { name: "Active filters" });
    expect(within(chips).getAllByRole("listitem").map((li) => li.textContent)).toEqual([
      "Price: ≥ 5", "Status: To publish, Error", "Search: bolt",
    ]);
    await user.click(within(chips).getByRole("button", { name: "Remove Status: To publish, Error" }));
    await vi.waitFor(() => expect(url()).toHaveTextContent(/^\?price_min=5&q=bolt$/));
    await user.click(screen.getByRole("button", { name: "Clear all" }));
    await vi.waitFor(() => expect(url()).toBeEmptyDOMElement());
    expect(screen.queryByRole("list", { name: "Active filters" })).not.toBeInTheDocument();
  });

  it("shows no chips without active filters", () => {
    setup("/t?ordering=price");
    expect(screen.queryByRole("list", { name: "Active filters" })).not.toBeInTheDocument();
  });

  it("header indicator", () => {
    setup("/t?price_max=3");
    expect(header("Price")).toHaveAttribute("data-filtered", "true");
    expect(header("Status")).not.toHaveAttribute("data-filtered");
  });
});

describe("useTableSearch", () => {
  it("reads the search and updates it dropping page", async () => {
    const user = userEvent.setup();
    function Probe2() {
      const { search, update } = useTableSearch();
      return <button onClick={() => update({ status: "live" })}>{String(search.page)}</button>;
    }
    renderWithRouter(<><Probe2 /><Probe /></>, "/t?page=2");
    await user.click(screen.getByRole("button", { name: "2" }));
    await vi.waitFor(() => expect(url()).toHaveTextContent(/^\?status=live$/));
  });
});
