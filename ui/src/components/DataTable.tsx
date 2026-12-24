import { flexRender, getCoreRowModel, useReactTable, type ColumnDef, type RowData } from "@tanstack/react-table";
import type { ComponentProps, CSSProperties, ReactNode } from "react";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { cn } from "@/lib/utils";
import ActiveFilters, { type ExtraChip } from "./table/ActiveFilters";
import ColumnHeader from "./table/ColumnHeader";
import type { FilterSpec } from "./table/FilterControl";

export type { FilterSpec } from "./table/FilterControl";

declare module "@tanstack/react-table" {
  interface ColumnMeta<TData extends RowData, TValue> {
    /** Right-aligned header (numbers). */
    align?: "right";
    /** Tailwind classes of the body cells, e.g. "text-right font-mono". */
    className?: string;
    /** The column's name as text, for its header's accessible name (default: the header if a string, else the id). */
    label?: string;
    /** The column's `ordering` key: its header opens a menu sorting on it (`?ordering=key` / `-key`). */
    sort?: string;
    /** `ordering=<sort>` means descending (e.g. Catalog's `year`, newest first), `-<sort>` ascending. */
    sortDescFirst?: boolean;
    /** The column's filters, in its header's menu and as chips above the table. */
    filters?: FilterSpec[];
  }
}

/** A body row's attributes; `data-*` keys typed, so they need no cast. */
export type RowProps = ComponentProps<"tr"> & { [key: `data-${string}`]: string | undefined };

type Props<T> = {
  columns: ColumnDef<T, any>[];
  data: T[];
  empty: ReactNode;
  className?: string;
  style?: CSSProperties;
  getRowId?: (row: T) => string;
  /** false inside a TablePanel, which draws the frame. */
  framed?: boolean;
  /** Chips of the page's own filters (not a column's, e.g. the search `q`), beside the columns' ones. */
  extraChips?: ExtraChip[];
  /** Attributes of a body row (e.g. `data-selected` and its highlight). */
  rowProps?: (row: T) => RowProps;
};

/**
 * The tables of the app, on TanStack Table. Sorting, filtering and pagination happen on the server (manual mode),
 * from the URL: a column with `meta.sort` or `meta.filters` gets a header menu (`ColumnHeader`) writing them, and
 * the active filters show as chips above the table.
 */
export default function DataTable<T>({ columns, data, empty, className, style, getRowId, framed = true, extraChips, rowProps }: Props<T>) {
  const table = useReactTable({
    data,
    columns,
    getRowId,
    getCoreRowModel: getCoreRowModel(),
    manualPagination: true,
    manualFiltering: true,
    manualSorting: true,
    enableSorting: false,
  });
  const filters = table.getAllLeafColumns().flatMap((column) => column.columnDef.meta?.filters ?? []);
  return (
    <>
      {(filters.length > 0 || (extraChips?.length ?? 0) > 0) && <ActiveFilters filters={filters} extraChips={extraChips} />}
      <Table className={className} style={style} framed={framed}>
        <TableHeader>
          {table.getHeaderGroups().map((group) => (
            <TableRow key={group.id}>
              {group.headers.map((header) => {
                const { columnDef } = header.column;
                const meta = columnDef.meta;
                const title = flexRender(columnDef.header, header.getContext());
                if (meta?.sort || meta?.filters?.length) {
                  return (
                    <ColumnHeader
                      key={header.id}
                      label={meta.label ?? (typeof columnDef.header === "string" ? columnDef.header : header.column.id)}
                      title={title}
                      sort={meta.sort}
                      sortDescFirst={meta.sortDescFirst}
                      filters={meta.filters}
                      align={meta.align}
                    />
                  );
                }
                return (
                  <TableHead key={header.id} scope="col" className={cn(meta?.align === "right" && "text-right")}>
                    {title}
                  </TableHead>
                );
              })}
            </TableRow>
          ))}
        </TableHeader>
        <TableBody>
          {table.getRowModel().rows.map((row) => (
            <TableRow key={row.id} {...rowProps?.(row.original)}>
              {row.getVisibleCells().map((cell) => (
                <TableCell key={cell.id} className={cell.column.columnDef.meta?.className}>
                  {flexRender(cell.column.columnDef.cell, cell.getContext())}
                </TableCell>
              ))}
            </TableRow>
          ))}
          {data.length === 0 && (
            <TableRow>
              <TableCell colSpan={table.getAllLeafColumns().length} className="px-5 py-10 text-center text-muted-foreground">
                {empty}
              </TableCell>
            </TableRow>
          )}
        </TableBody>
      </Table>
    </>
  );
}

/** The line under a table: "Showing n of N" on the left, the pager on the right. */
export function TableFoot({ children }: { children: ReactNode }) {
  return <div className="flex flex-wrap items-center justify-between gap-3 text-[13px] text-muted-foreground">{children}</div>;
}

/**
 * One box holding a table and what goes with it: the search and filters on top, the table, "Showing n of N" and the
 * pager below.
 */
export function TablePanel({ label, toolbar, footer, children }: { label: string; toolbar?: ReactNode; footer?: ReactNode; children: ReactNode }) {
  return (
    <section
      aria-label={label}
      className="flex flex-col gap-0 overflow-hidden rounded-xl border border-line bg-card print:border-0"
    >
      {toolbar && (
        <div className="flex gap-3 flex-row flex-wrap items-center border-b border-line px-4 py-3 print:hidden">
          {toolbar}
        </div>
      )}
      {children}
      {footer && <div className="border-t border-line px-4 py-3">{footer}</div>}
    </section>
  );
}
