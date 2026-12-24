import { useId } from "react";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { joinList, parseList } from "@/table/params";
import type { TableSearch } from "@/table/useTableSearch";

/** A column's filter: the URL params it writes are `param` (enum, text), `param_min/_max` (range), `param_from/_to` (dates). */
export type FilterSpec =
  /** `ignoreCase`: a selected value matches its option in any case (set codes: a legacy link's `?set=m21` is M21). */
  | { kind: "enum"; param: string; label: string; options: { value: string; label: string }[]; ignoreCase?: boolean }
  | { kind: "text"; param: string; label: string }
  | { kind: "range"; param: string; label: string }
  | { kind: "dates"; param: string; label: string };

/** The URL params of a filter. */
export function filterParams(spec: FilterSpec): string[] {
  switch (spec.kind) {
    case "range":
      return [`${spec.param}_min`, `${spec.param}_max`];
    case "dates":
      return [`${spec.param}_from`, `${spec.param}_to`];
    default:
      return [spec.param];
  }
}

/** A search value as text ("" when absent). */
export function searchText(search: TableSearch, key: string): string {
  const value = search[key];
  return value === undefined || value === null ? "" : String(value);
}

/** A range end as the API takes it: "9,5" → "9.5"; not a number → undefined. */
function numeric(value: string): string | undefined {
  const normal = value.trim().replace(",", ".");
  return normal !== "" && Number.isFinite(Number(normal)) ? normal : undefined;
}

/**
 * A filter's params in canonical form, read with `get` (from the URL or from a menu's draft): enum values that are
 * options, in the options' order; range ends that are numbers; trimmed text. A param without a value is undefined.
 * The search is the raw URL, so this also hides what the route's schema would drop (`?status=bogus`).
 */
export function filterValues(spec: FilterSpec, get: (key: string) => string): Record<string, string | undefined> {
  const keys = filterParams(spec);
  switch (spec.kind) {
    case "enum": {
      const fold = (value: string) => (spec.ignoreCase ? value.toUpperCase() : value);
      const selected = parseList(get(spec.param)).map(fold);
      return { [spec.param]: joinList(spec.options.map((o) => o.value).filter((value) => selected.includes(fold(value)))) };
    }
    case "range":
      return Object.fromEntries(keys.map((key) => [key, numeric(get(key))]));
    default:
      return Object.fromEntries(keys.map((key) => [key, get(key).trim() || undefined]));
  }
}

/** The chip text of an active filter ("Status: To publish, Error", "Price: 5–10"), or null when it is not active. */
export function filterChip(spec: FilterSpec, search: TableSearch): string | null {
  const values = filterValues(spec, (key) => searchText(search, key));
  const [a, b] = filterParams(spec).map((key) => values[key] ?? "");
  if (!a && !b) return null;
  switch (spec.kind) {
    case "enum": {
      const labels = parseList(a).map((value) => spec.options.find((o) => o.value === value)?.label ?? value);
      return `${spec.label}: ${labels.join(", ")}`;
    }
    case "text":
      return `${spec.label}: ${a}`;
    case "range":
      return `${spec.label}: ${a && b ? `${a}–${b}` : a ? `≥ ${a}` : `≤ ${b}`}`;
    case "dates":
      return `${spec.label}: ${a && b ? `${a} – ${b}` : a ? `from ${a}` : `until ${b}`}`;
  }
}

type Draft = Record<string, string>;

/** One filter's fields in a column's menu, editing a draft (applied by the menu's Apply). */
export default function FilterControl({ spec, draft, onChange }: { spec: FilterSpec; draft: Draft; onChange: (changes: Draft) => void }) {
  const id = useId();
  const keys = filterParams(spec);
  const value = (key: string) => draft[key] ?? "";

  if (spec.kind === "enum") {
    const selected = parseList(value(spec.param));
    const toggle = (option: string, on: boolean) => {
      const next = on ? [...selected, option] : selected.filter((v) => v !== option);
      onChange({ [spec.param]: joinList(next) ?? "" });
    };
    return (
      <fieldset className="m-0 flex flex-col gap-2 border-0 p-0">
        <legend className="mb-2 p-0 text-xs font-medium text-muted-foreground">{spec.label}</legend>
        {spec.options.map((option, i) => (
          <div key={option.value} className="flex items-center gap-2">
            <Checkbox
              id={`${id}-${i}`}
              checked={selected.includes(option.value)}
              onCheckedChange={(checked) => toggle(option.value, checked === true)}
            />
            <Label htmlFor={`${id}-${i}`} className="font-normal text-foreground">{option.label}</Label>
          </div>
        ))}
      </fieldset>
    );
  }

  if (spec.kind === "text") {
    return (
      <div className="flex flex-col gap-1.5">
        <Label htmlFor={id} className="text-xs text-muted-foreground">{spec.label}</Label>
        <Input id={id} className="min-h-9" value={value(spec.param)} onChange={(e) => onChange({ [spec.param]: e.target.value })} />
      </div>
    );
  }

  const [first, second] = keys;
  const range = spec.kind === "range";
  const labels = range ? ["Min", "Max"] : ["From", "To"];
  return (
    <fieldset className="m-0 border-0 p-0">
      <legend className="mb-2 p-0 text-xs font-medium text-muted-foreground">{spec.label}</legend>
      <div className="grid grid-cols-2 gap-2">
        {[first, second].map((key, i) => (
          <Input
            key={key}
            aria-label={labels[i]}
            placeholder={range ? labels[i] : undefined}
            className="min-h-9 font-mono"
            {...(range ? { inputMode: "decimal" as const } : { type: "date" })}
            value={value(key)}
            onChange={(e) => onChange({ [key]: e.target.value })}
          />
        ))}
      </div>
    </fieldset>
  );
}
