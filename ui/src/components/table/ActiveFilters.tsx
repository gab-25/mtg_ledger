import { X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useTableSearch } from "@/table/useTableSearch";
import { filterChip, filterParams, type FilterSpec } from "./FilterControl";

export type ExtraChip = { label: string; clear: Record<string, undefined> };

/**
 * The active filters above a table, one chip each ("Status: To publish, Error ×"), the page's own (`extraChips`, e.g.
 * the search) after the columns', and "Clear all". Nothing when no filter is active.
 */
export default function ActiveFilters({ filters, extraChips = [] }: { filters: FilterSpec[]; extraChips?: ExtraChip[] }) {
  const { search, update } = useTableSearch();
  const chips: ExtraChip[] = [
    ...filters.flatMap((spec) => {
      const label = filterChip(spec, search);
      return label ? [{ label, clear: Object.fromEntries(filterParams(spec).map((key) => [key, undefined])) }] : [];
    }),
    ...extraChips,
  ];
  if (!chips.length) return null;
  const all = Object.assign({}, ...chips.map((chip) => chip.clear)) as Record<string, undefined>;

  return (
    <div className="flex flex-wrap items-center gap-2 px-4 py-2.5 print:hidden">
      <ul aria-label="Active filters" className="m-0 flex list-none flex-wrap gap-2 p-0">
        {chips.map((chip) => (
          <li key={chip.label} className="inline-flex items-center gap-1 rounded-full border border-line-2 bg-brand-bg py-0.5 pr-1 pl-3 text-[13px] text-foreground">
            {chip.label}
            <button
              type="button"
              aria-label={`Remove ${chip.label}`}
              onClick={() => update(chip.clear)}
              className="inline-flex size-6 cursor-pointer items-center justify-center rounded-full border-0 bg-transparent p-0 text-text-2 hover:bg-accent hover:text-foreground"
            >
              <X aria-hidden className="size-3.5" />
            </button>
          </li>
        ))}
      </ul>
      <Button type="button" variant="ghost" size="sm" className="border-0" onClick={() => update(all)}>
        Clear all
      </Button>
    </div>
  );
}
