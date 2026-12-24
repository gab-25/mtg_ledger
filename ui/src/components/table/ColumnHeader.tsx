import { ArrowDown, ArrowUp, ArrowUpDown, ListFilter } from "lucide-react";
import { useState, type FormEvent, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { TableHead } from "@/components/ui/table";
import { cn } from "@/lib/utils";
import { parseOrdering } from "@/table/params";
import { useTableSearch, type TableSearch } from "@/table/useTableSearch";
import FilterControl, { filterValues, searchText, type FilterSpec } from "./FilterControl";

export type SortDirection = "ascending" | "descending";

type SortProps = { sort?: string; sortDescFirst?: boolean };

/** The direction a column is sorted in by the URL's `ordering`, if it is: a `sortDescFirst` key means descending. */
export function sortDirection({ sort, sortDescFirst }: SortProps, search: TableSearch): SortDirection | null {
  const ordering = parseOrdering(searchText(search, "ordering"));
  if (!sort || ordering?.key !== sort) return null;
  return ordering.desc !== Boolean(sortDescFirst) ? "descending" : "ascending";
}

/** The `ordering` value sorting on `sort` in `direction`. */
function orderingFor({ sort, sortDescFirst }: SortProps, direction: SortDirection): string {
  return (direction === "descending") !== Boolean(sortDescFirst) ? `-${sort}` : sort!;
}

type Props = SortProps & {
  /** The column's title as text: the button's accessible name starts with it. */
  label: string;
  title: ReactNode;
  filters?: FilterSpec[];
  align?: "right";
};

/**
 * A sortable or filterable column's header cell: a button with the title opening a menu with the sort entries
 * (applied at once) and the column's filters (applied by Apply or Enter; closing the menu discards them).
 */
export default function ColumnHeader({ label, title, sort, sortDescFirst, filters = [], align }: Props) {
  const { search, update } = useTableSearch();
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState<Record<string, string>>({});
  const direction = sortDirection({ sort, sortDescFirst }, search);
  const unordered = searchText(search, "ordering") === "";
  /** The column's filter params as the URL has them, canonical (what the schema would drop is left out). */
  const current = (get: (key: string) => string) => Object.assign({}, ...filters.map((spec) => filterValues(spec, get))) as Record<string, string | undefined>;
  const shown = current((key) => searchText(search, key));
  const params = Object.keys(shown);
  const filtered = params.some((key) => shown[key] !== undefined);
  const purpose = sort && filters.length ? "sort and filter" : sort ? "sort" : "filter";
  /** The state the button's name tells: "Price, sorted descending, filtered — sort and filter"; none: "Price, sort and filter". */
  const state = [direction && `sorted ${direction}`, filtered && "filtered"].filter(Boolean);
  const name = state.length ? `${label}, ${state.join(", ")} — ${purpose}` : `${label}, ${purpose}`;

  const onOpenChange = (next: boolean) => {
    if (next) setDraft(Object.fromEntries(params.map((key) => [key, shown[key] ?? ""])));
    setOpen(next);
  };
  const apply = (changes: Record<string, string | undefined>) => {
    update(changes);
    setOpen(false);
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const changes = current((key) => draft[key] ?? "");
    // Nothing changed: no navigation, so the page stays.
    if (params.every((key) => changes[key] === shown[key])) setOpen(false);
    else apply(changes);
  };
  const SortIcon = direction === "ascending" ? ArrowUp : ArrowDown;

  return (
    <TableHead scope="col" aria-sort={direction ?? undefined} className={cn(align === "right" && "text-right")}>
      <Popover open={open} onOpenChange={onOpenChange}>
        <PopoverTrigger asChild>
          <button
            type="button"
            aria-label={name}
            data-filtered={filtered ? "true" : undefined}
            className={cn(
              "-mx-1 inline-flex cursor-pointer items-center gap-1 rounded-sm border-0 bg-transparent px-1 py-0.5 font-[inherit] text-[inherit] uppercase tracking-[inherit] hover:text-foreground focus-visible:outline-2 focus-visible:outline-primary",
              (direction || filtered) && "text-foreground",
              align === "right" && "flex-row-reverse",
            )}
          >
            {title}
            {direction && <SortIcon aria-hidden className="size-3.5 text-brand" />}
            {filtered && <span aria-hidden className="size-1.5 rounded-full bg-brand" />}
            {!direction && !filtered && (filters.length
              ? <ListFilter aria-hidden className="size-3.5 opacity-40" />
              : <ArrowUpDown aria-hidden className="size-3.5 opacity-40" />)}
          </button>
        </PopoverTrigger>
        {/* As tall as the room on screen allows, scrolling inside; Apply and Clear stay at the bottom. */}
        <PopoverContent aria-label={label} className="flex max-h-(--radix-popover-content-available-height) flex-col gap-3 overflow-y-auto normal-case tracking-normal">
          {sort && (
            <div className="flex flex-col gap-1" role="group" aria-label="Sort">
              {(["ascending", "descending"] as const).map((d) => (
                <Button
                  key={d}
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="justify-start border-0"
                  aria-pressed={direction === d}
                  onClick={() => apply({ ordering: orderingFor({ sort, sortDescFirst }, d) })}
                >
                  {d === "ascending" ? <ArrowUp aria-hidden className="size-3.5" /> : <ArrowDown aria-hidden className="size-3.5" />}
                  {d === "ascending" ? "Ascending" : "Descending"}
                </Button>
              ))}
              <Button
                type="button"
                variant="ghost"
                size="sm"
                className="justify-start border-0 pl-[34px]"
                aria-pressed={unordered}
                onClick={() => apply({ ordering: undefined })}
              >
                Default
              </Button>
            </div>
          )}
          {filters.length > 0 && (
            <form onSubmit={submit} className={cn("flex flex-col gap-3", sort && "border-t border-line pt-3")}>
              {filters.map((spec) => (
                <FilterControl key={spec.param} spec={spec} draft={draft} onChange={(changes) => setDraft((d) => ({ ...d, ...changes }))} />
              ))}
              <div className="sticky -bottom-3 -mx-3 -mb-3 flex justify-end gap-2 bg-popover px-3 pt-2 pb-3">
                <Button
                  type="button" size="sm" variant="ghost"
                  // Nothing set: no navigation, so the page stays.
                  onClick={() => (filtered ? apply(Object.fromEntries(params.map((key) => [key, undefined]))) : setOpen(false))}
                >
                  Clear
                </Button>
                <Button type="submit" size="sm" variant="primary">Apply</Button>
              </div>
            </form>
          )}
        </PopoverContent>
      </Popover>
    </TableHead>
  );
}
