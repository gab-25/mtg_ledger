import { useQuery } from "@tanstack/react-query";
import { getRouteApi } from "@tanstack/react-router";
import type { ColumnDef } from "@tanstack/react-table";
import { useMemo, useState, type FormEvent, type KeyboardEvent } from "react";
import { PlainLink } from "@/router/PlainLink";
import { toParams } from "@/router/search";
import { hasColumnFilters } from "@/table/useTableSearch";
import { fieldErrors, useAction } from "../actions";
import {
  createLocation, deleteLocation, getLocations, updateLocation, type Location, type LocationFields,
} from "../api/locations";
import DataTable from "../components/DataTable";
import Field from "../components/Field";
import { PageHead } from "../components/Header";
import { TrashIcon } from "../components/icons";
import PageState from "../components/PageState";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { NUM } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { intcomma, pluralize } from "../format";
import { useShownGame } from "../game";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { LOCATIONS_KEY } from "./ItemDialog";

/** At or over this share of its capacity a location shows as almost full. */
export const ALMOST_FULL_PCT = 95;

/** The share of the capacity in use (0–100+), null without a capacity. */
export function usedPct(l: Pick<Location, "capacity" | "used">): number | null {
  if (!l.capacity) return null;
  return (l.used / l.capacity) * 100;
}

const route = getRouteApi("/_app/$game/locations");

/** Storage locations (Main's "location capacity"): how full each box is, its capacity and note, add and delete. */
export default function LocationsPage() {
  useDocumentTitle("Locations");
  const search = route.useSearch();
  const params = toParams(search);
  const query = useQuery({
    queryKey: [...LOCATIONS_KEY, "list", params.toString()], queryFn: () => getLocations(params),
    placeholderData: (prev) => prev,
  });
  // The summary line is of every location, not of the filtered rows.
  const all = useQuery({ queryKey: LOCATIONS_KEY, queryFn: () => getLocations() });
  const game = useShownGame();
  const columns = useMemo(() => makeColumns(game), [game]);
  if (!query.data) return <PageState error={query.error} />;
  const rows = query.data.results;
  const everyRow = all.data?.results ?? rows;
  const used = everyRow.reduce((n, l) => n + l.used, 0);
  const filtered = hasColumnFilters(search);

  return (
    <>
      <PageHead
        title="Locations"
        meta={
          <span className="font-sans text-[13px]">
            Boxes, binders and shelves your stock is stored in. Set a capacity to see the free slots when adding cards.
          </span>
        }
      />
      <AddLocation />
      <section aria-label="Locations" className="overflow-x-auto rounded-[8px] border border-line bg-card">
        <DataTable framed={false} className="min-w-[760px] text-[13px]" columns={columns} data={rows}
          getRowId={(l) => String(l.id ?? `code-${l.code}`)}
          rowProps={(l) => ({ "data-tone": isFull(l) ? "warn" : undefined })}
          empty={filtered ? "No locations match the filters." : "No locations yet: add one above, or set a location on your cards."} />
      </section>
      {everyRow.length > 0 && (
        <p className="m-0 text-[13px] text-muted-foreground">
          {intcomma(everyRow.length)} {pluralize(everyRow.length, "location", "locations")} · {intcomma(used)}{" "}
          {pluralize(used, "copy", "copies")} stored
        </p>
      )}
    </>
  );
}

const isFull = (l: Pick<Location, "capacity" | "used">) => (usedPct(l) ?? 0) >= ALMOST_FULL_PCT;

const makeColumns = (game: string): ColumnDef<Location>[] => [
  {
    id: "code", header: "Location", meta: { sort: "code", filters: [{ kind: "text", param: "code", label: "Location" }] },
    cell: ({ row: { original: l } }) => (
      <PlainLink to="/$game/inventory" params={{ game }} search={{ location: l.code }} title={`Inventory in ${l.code}`}
        className="font-mono font-medium text-foreground no-underline hover:text-brand hover:underline">{l.code}</PlainLink>
    ),
  },
  {
    id: "capacity", header: "Capacity",
    meta: { sort: "capacity", filters: [{ kind: "range", param: "capacity", label: "Capacity" }], align: "right", className: "text-right" },
    cell: ({ row: { original: l } }) => <CapacityCell location={l} />,
  },
  {
    id: "used", header: "Used",
    meta: { sort: "used", filters: [{ kind: "range", param: "used", label: "Used" }], align: "right", className: NUM },
    cell: ({ row: { original: l } }) => intcomma(l.used),
  },
  {
    id: "free", header: "Free", meta: { sort: "free", filters: [{ kind: "range", param: "free", label: "Free" }] },
    cell: ({ row: { original: l } }) => <FreeCell location={l} />,
  },
  {
    id: "note", header: "Note", meta: { filters: [{ kind: "text", param: "note", label: "Note" }], className: "text-muted-foreground" },
    cell: ({ row: { original: l } }) => l.note || "—",
  },
  {
    id: "actions", header: () => <span className="sr-only">Actions</span>, meta: { className: "text-right" },
    cell: ({ row: { original: l } }) => <DeleteCell location={l} />,
  },
];

const EMPTY_FIELDS = { code: "", capacity: "", note: "" };

/** "Add location": code, optional capacity and note in one line. */
function AddLocation() {
  const [fields, setFields] = useState(EMPTY_FIELDS);
  const add = useAction(createLocation);
  const errors = (name: string) => fieldErrors(add.error, name);
  function submit(e: FormEvent) {
    e.preventDefault();
    const body: LocationFields = {
      code: fields.code.trim(), capacity: fields.capacity.trim() ? Number(fields.capacity) : null, note: fields.note.trim(),
    };
    add.mutate(body, { onSuccess: () => setFields(EMPTY_FIELDS) });
  }
  const set = (name: keyof typeof EMPTY_FIELDS) => (e: { target: HTMLInputElement }) =>
    setFields((f) => ({ ...f, [name]: e.target.value }));
  return (
    <form aria-label="Add location" className="flex flex-wrap items-end gap-3 rounded-[8px] border border-line bg-card p-4" onSubmit={submit}>
      <div className="w-40">
        <Field label="Code" id="loc_code" errors={errors("code")}>
          <Input id="loc_code" name="code" required maxLength={40} placeholder="e.g. B3" className="font-mono"
            value={fields.code} onChange={set("code")} />
        </Field>
      </div>
      <div className="w-32">
        <Field label="Capacity" id="loc_capacity" errors={errors("capacity")}>
          <Input id="loc_capacity" name="capacity" type="number" min={0} placeholder="slots" className="font-mono"
            value={fields.capacity} onChange={set("capacity")} />
        </Field>
      </div>
      <div className="min-w-48 flex-1">
        <Field label="Note" id="loc_note" errors={errors("note")}>
          <Input id="loc_note" name="note" maxLength={200} placeholder="optional" value={fields.note} onChange={set("note")} />
        </Field>
      </div>
      <Button type="submit" variant="primary" disabled={add.isPending}>Add location</Button>
    </form>
  );
}

/** The capacity of a location, edited in place (Enter or leaving the field saves, Esc reverts). */
function CapacityCell({ location: l }: { location: Location }) {
  const save = useAction((capacity: number | null) =>
    // A code used only by items has no row yet: setting its capacity creates it.
    l.id === null ? createLocation({ code: l.code, capacity, note: l.note }) : updateLocation(l.id, { capacity }));
  const [capacity, setCapacity] = useState(l.capacity === null ? "" : String(l.capacity));

  function apply() {
    const next = capacity.trim() === "" ? null : Number(capacity);
    if (next !== l.capacity) save.mutate(next);
  }
  function onKeyDown(e: KeyboardEvent<HTMLInputElement>) {
    if (e.key === "Enter") {
      e.preventDefault();
      e.currentTarget.blur();
    } else if (e.key === "Escape") {
      setCapacity(l.capacity === null ? "" : String(l.capacity));
    }
  }
  return (
    <Input type="number" min={0} aria-label={`Capacity of ${l.code}`} placeholder="—" disabled={save.isPending}
      className="ml-auto h-8 min-h-8 w-24 text-right font-mono" value={capacity}
      onChange={(e) => setCapacity(e.target.value)} onBlur={apply} onKeyDown={onKeyDown} />
  );
}

/** How much of the capacity is free: a bar and the slots. */
function FreeCell({ location: l }: { location: Location }) {
  const pct = usedPct(l);
  const warn = pct !== null && pct >= ALMOST_FULL_PCT;
  if (l.free === null) return <span className="text-muted-foreground">—</span>;
  return (
    <div className="flex items-center gap-2.5">
      <span
        role="meter" aria-label={`${l.code} used`} aria-valuemin={0} aria-valuemax={100}
        aria-valuenow={Math.round(Math.min(pct ?? 0, 100))} data-tone={warn ? "warn" : "ok"}
        className="relative h-1.5 w-24 overflow-hidden rounded-full bg-muted"
      >
        <span className={cn("absolute inset-y-0 left-0 rounded-full", warn ? "bg-warn" : "bg-primary")}
          style={{ width: `${Math.min(pct ?? 0, 100)}%` }} />
      </span>
      <span className={cn("font-mono text-xs tabular-nums", warn ? "text-warn" : "text-muted-foreground")}>
        {intcomma(Math.max(l.free, 0))} free
      </span>
    </div>
  );
}

/** Delete a location (only one with a row: a code known only from the items has nothing to delete). */
function DeleteCell({ location: l }: { location: Location }) {
  const remove = useAction(() => deleteLocation(l.id!));
  if (l.id === null) return null;
  return (
    <Button type="button" variant="ghost" size="icon" className="size-8 min-h-8" aria-label={`Delete ${l.code}`}
      title="Delete location (only when empty)" disabled={remove.isPending}
      onClick={() => { if (window.confirm(`Delete location ${l.code}?`)) remove.mutate(); }}>
      <TrashIcon />
    </Button>
  );
}
