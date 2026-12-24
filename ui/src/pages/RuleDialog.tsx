import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { fieldErrors, useAction } from "../actions";
import { getChoices } from "../api/collection";
import { useGames, type Game } from "../api/games";
import {
  createRule, getRules, previewRule, updateRule,
  type ConditionField, type ConditionOp, type Reference, type Rule, type RuleCondition, type RuleFields, type RuleKind,
  type RuleMarkets,
} from "../api/repricing";
import { ChoiceSelect, Errors } from "../components/Field";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ALL } from "@/components/ui/select";
import { cn } from "@/lib/utils";
import { intcomma, pluralize } from "../format";
import { useDebouncedCallback } from "../hooks/useDebouncedCallback";
import { useDialogParam } from "../hooks/useDialogParam";
import { DIALOG_FOOT } from "./RepriceDialog";

/* ---------------------------------------------------------------- vocabulary shared with the rules page */

export const RULES_KEY = ["repricing", "rules"] as const;

export const KIND_LABEL: Record<RuleKind, string> = { price: "Price", floor: "Floor", over_time: "Over time" };

export const REFERENCE_LABEL: Record<Reference, string> = {
  market: "Market price (lowest offer)",
  cost: "Cost",
  other_market: "Other market",
  current: "Current price",
};

/** The reference as the rule cards' "then" chip says it. */
const REFERENCE_SHORT: Record<Reference, string> = {
  market: "market", cost: "cost",
  other_market: "other market's price", current: "current price",
};

type FieldMeta = { label: string; ops: ConditionOp[]; value: "choices" | "list" | "bool" | "number" };

/** The condition fields of the builder, in its order. */
export const FIELDS: Record<ConditionField, FieldMeta> = {
  game: { label: "Game", ops: ["in"], value: "choices" },
  set: { label: "Set", ops: ["in"], value: "list" },
  rarity: { label: "Rarity", ops: ["in"], value: "list" },
  condition: { label: "Condition", ops: ["in"], value: "choices" },
  language: { label: "Language", ops: ["in"], value: "choices" },
  foil: { label: "Foil", ops: ["eq"], value: "bool" },
  is_product: { label: "Sealed", ops: ["eq"], value: "bool" },
  market: { label: "Market price (€)", ops: ["gte", "lte", "between"], value: "number" },
  listed_days: { label: "Days listed", ops: ["gte", "lte"], value: "number" },
  both_markets: { label: "Listed on both markets", ops: ["eq"], value: "bool" },
  cost_known: { label: "Cost known", ops: ["eq"], value: "bool" },
};

const OP_LABEL: Record<ConditionOp, string> = { in: "is any of", eq: "is", gte: "at least", lte: "at most", between: "between" };

/** "2.50" → "2.5", "-10.00" → "-10". */
const trim = (n: string) => String(Number(n));
const euroText = (n: string) => `€${trim(n)}`;
const list = (value: RuleCondition["value"]) => (Array.isArray(value) ? value : []);

/** A condition as a chip of the rule cards: "NM or EX", "market ≥ €20", "Foil", "listed on both markets". */
export function conditionText(c: RuleCondition, games: Game[] = []): string {
  const yes = c.value === true;
  switch (c.field) {
    case "game":
      return list(c.value).map((slug) => games.find((g) => g.slug === slug)?.name ?? slug).join(" or ");
    case "set":
      return `set ${list(c.value).join(" or ")}`;
    case "rarity":
    case "condition":
    case "language":
      return list(c.value).join(" or ");
    case "foil":
      return yes ? "Foil" : "Not foil";
    case "is_product":
      return yes ? "Sealed" : "Single cards";
    case "both_markets":
      return yes ? "listed on both markets" : "listed on one market";
    case "cost_known":
      return yes ? "cost known" : "cost unknown";
    case "market":
      if (c.op === "between" && Array.isArray(c.value)) return `market ${euroText(c.value[0])}–${euroText(c.value[1])}`;
      return `market ${c.op === "lte" ? "≤" : "≥"} ${euroText(String(c.value))}`;
    case "listed_days":
      return `listed ${c.op === "lte" ? "≤" : "≥"} ${trim(String(c.value))} days`;
  }
}

/** The adjustment: "−2%", "+€0.50", "+5% −€0.01", "" without one. */
function adjustText(pct: string, abs: string): string {
  const parts: string[] = [];
  if (Number(pct)) parts.push(`${Number(pct) > 0 ? "+" : "−"}${trim(pct.replace(/^-/, ""))}%`);
  if (Number(abs)) parts.push(`${Number(abs) > 0 ? "+" : "−"}€${Number(abs.replace(/^-/, "")).toFixed(2)}`);
  return parts.join(" ");
}

/** What the rule sets, as the "then" chip: "market −2%", "at least cost +15%", "−10% every 30 days". */
export function thenText(r: Pick<RuleFields, "kind" | "reference" | "adjust_pct" | "adjust_abs" | "interval_days">): string {
  const adjust = adjustText(r.adjust_pct, r.adjust_abs);
  if (r.kind === "over_time") {
    const days = r.interval_days ?? 0;
    return `${adjust || "no change"} every ${days} day${pluralize(days)}`;
  }
  const price = [REFERENCE_SHORT[r.reference], adjust].filter(Boolean).join(" ");
  return r.kind === "floor" ? `at least ${price}` : price;
}

/* ---------------------------------------------------------------- the dialog */

const MARKET_OPTIONS: [RuleMarkets, string][] = [["all", "Cardmarket and CardTrader"], ["cm", "Cardmarket"], ["ct", "CardTrader"]];
const ROUND_OPTIONS: [string, string][] = [
  [ALL, "Account setting"], ["0.01", "€0.01"], ["0.05", "€0.05"], ["0.10", "€0.10"], ["0.50", "€0.50"], ["1.00", "€1.00"],
];
const KINDS: [RuleKind, string, string][] = [
  ["price", "Price", "Sets the price from a reference"],
  ["floor", "Floor", "Never lets the price go under"],
  ["over_time", "Over time", "Steps the price while unsold"],
];

/** One row of the conditions builder: every kind of value is kept, the field picks which one is sent. */
type Row = { key: number; field: ConditionField; op: ConditionOp; list: string[]; text: string; bool: boolean; a: string; b: string };

let nextKey = 1;
function newRow(field: ConditionField = "condition"): Row {
  return { key: nextKey++, field, op: FIELDS[field].ops[0], list: [], text: "", bool: true, a: "", b: "" };
}

function rowOf(c: RuleCondition): Row {
  const row = newRow(c.field);
  row.op = c.op;
  if (Array.isArray(c.value) && c.op === "between") [row.a, row.b] = c.value as [string, string];
  else if (Array.isArray(c.value)) {
    row.list = c.value;
    row.text = c.value.join(", ");
  } else if (typeof c.value === "boolean") row.bool = c.value;
  else row.a = String(c.value);
  return row;
}

function conditionOf(row: Row): RuleCondition {
  const kind = FIELDS[row.field].value;
  if (kind === "bool") return { field: row.field, op: "eq", value: row.bool };
  if (kind === "choices") return { field: row.field, op: "in", value: row.list };
  if (kind === "list") return { field: row.field, op: "in", value: row.text.split(",").map((s) => s.trim()).filter(Boolean) };
  if (row.op === "between") return { field: row.field, op: "between", value: [row.a.trim(), row.b.trim()] };
  return { field: row.field, op: row.op, value: row.a.trim() };
}

type Form = {
  name: string; kind: RuleKind; rows: Row[]; reference: Reference; adjust_pct: string; adjust_abs: string;
  round_to: RuleFields["round_to"]; interval_days: string; markets: RuleMarkets; position: number;
};

function formOf(rule: Rule | undefined, last: number): Form {
  return rule
    ? {
        name: rule.name, kind: rule.kind, rows: rule.conditions.map(rowOf), reference: rule.reference,
        adjust_pct: trimOrEmpty(rule.adjust_pct), adjust_abs: trimOrEmpty(rule.adjust_abs), round_to: rule.round_to,
        interval_days: rule.interval_days === null ? "" : String(rule.interval_days), markets: rule.markets,
        position: rule.position,
      }
    : {
        name: "", kind: "price", rows: [], reference: "market", adjust_pct: "", adjust_abs: "", round_to: "",
        interval_days: "30", markets: "all", position: last,
      };
}
const trimOrEmpty = (n: string) => (Number(n) ? trim(n) : "");

/** The fields sent to the API (without enabled/draft, which the button chooses). */
function fieldsOf(f: Form): Omit<RuleFields, "enabled" | "draft"> {
  return {
    name: f.name.trim(),
    kind: f.kind,
    markets: f.markets,
    conditions: f.rows.map(conditionOf),
    reference: f.kind === "over_time" ? "current" : f.reference,
    adjust_pct: f.adjust_pct.trim() || "0",
    adjust_abs: f.kind === "over_time" ? "0" : f.adjust_abs.trim() || "0",
    round_to: f.round_to,
    interval_days: f.kind === "over_time" ? Number(f.interval_days) || null : null,
    position: f.position,
  };
}

/**
 * ModalNewRule: a repricing rule, opened by `?rule=new` or `?rule=<id>` over the rules page. The impact line asks the
 * server what the rule would do today, 400 ms after the last change.
 */
export default function RuleDialog() {
  const dialog = useDialogParam("rule");
  const isNew = dialog.pk === "new";
  const open = dialog.pk !== null;
  const rules = useQuery({ queryKey: RULES_KEY, queryFn: getRules, enabled: open });
  const all = rules.data?.results ?? [];
  const rule = isNew ? undefined : all.find((r) => r.id === dialog.pk);
  const ready = rules.data !== undefined && (isNew || rule !== undefined);

  return (
    <Dialog open={open} onOpenChange={(o) => !o && dialog.close()}>
      {open && (
        <DialogContent title={isNew ? "New repricing rule" : "Edit repricing rule"}
          className="w-[min(760px,calc(100vw-48px))]">
          {ready ? (
            <RuleForm key={rule?.id ?? "new"} rule={rule} rules={all} close={dialog.close} />
          ) : (
            <p className="m-0 text-[13px] text-muted-foreground">
              {rules.error ? rules.error.message : rules.data ? "This rule no longer exists." : "Loading…"}
            </p>
          )}
        </DialogContent>
      )}
    </Dialog>
  );
}

type Impact = { matched: number; moves: number; up: number; down: number };

function RuleForm({ rule, rules, close }: { rule: Rule | undefined; rules: Rule[]; close: () => void }) {
  const others = rules.filter((r) => r.id !== rule?.id);
  const [form, setForm] = useState<Form>(() => formOf(rule, others.length + 1));
  const set = <K extends keyof Form>(key: K, value: Form[K]) => setForm((f) => ({ ...f, [key]: value }));
  const setRow = (key: number, changes: Partial<Row>) =>
    set("rows", form.rows.map((r) => (r.key === key ? { ...r, ...changes } : r)));

  const save = useAction(
    (on: boolean) => {
      const data: RuleFields = { ...fieldsOf(form), enabled: on, draft: !on };
      return rule ? updateRule(rule.id, data) : createRule(data);
    },
    { navigates: true },
  );
  const errors = (name: string) => fieldErrors(save.error, name);

  const impact = useImpact(form, rule?.id);
  const positions: [string, string][] = Array.from({ length: others.length + 1 }, (_, i) => [
    String(i + 1),
    i === 0 ? "1 · first" : `${i + 1} · after ${others[i - 1].name}`,
  ]);

  function submit(e: { preventDefault(): void }, on: boolean) {
    e.preventDefault();
    save.mutate(on, { onSuccess: close });
  }

  return (
    <form className="flex flex-col gap-4" onSubmit={(e) => submit(e, true)} aria-label="Repricing rule">
      <Errors errors={errors("non_field_errors")} />
      <Block label="Rule name" id="rule-name" errors={errors("name")}>
        <Input id="rule-name" required value={form.name} onChange={(e) => set("name", e.target.value)}
          placeholder="High value: match market price" />
      </Block>

      <fieldset className="m-0 flex flex-col gap-2 border-0 p-0">
        <legend className="mb-2 p-0 text-[12.5px] font-medium text-text-3">Kind</legend>
        <div className="grid grid-cols-1 gap-2 min-[560px]:grid-cols-3" role="radiogroup" aria-label="Kind">
          {KINDS.map(([value, label, sub]) => (
            <button key={value} type="button" role="radio" aria-checked={form.kind === value}
              onClick={() => set("kind", value)}
              className="flex cursor-pointer flex-col items-start gap-0.5 rounded-md border border-line-2 bg-background px-3 py-2 text-left font-sans text-foreground aria-checked:border-primary aria-checked:bg-brand-bg">
              <span className="text-sm font-semibold">{label}</span>
              <span className="text-xs text-muted-foreground">{sub}</span>
            </button>
          ))}
        </div>
        <Errors errors={errors("kind")} />
      </fieldset>

      <Conditions rows={form.rows} setRows={(rows) => set("rows", rows)} setRow={setRow} errors={errors("conditions")} />

      <div className="flex flex-col gap-2">
        <span className="text-[12.5px] font-medium text-text-3">
          {form.kind === "floor" ? "Then never let the price go under" : form.kind === "over_time" ? "Then change the price" : "Then set the price to"}
        </span>
        <div className="grid grid-cols-1 gap-3 min-[560px]:grid-cols-3">
          {form.kind === "over_time" ? (
            <Block label="Every (days)" id="rule-interval" errors={errors("interval_days")}>
              <Input id="rule-interval" type="number" min="1" step="1" required inputMode="numeric" className="font-mono"
                value={form.interval_days} onChange={(e) => set("interval_days", e.target.value)} />
            </Block>
          ) : (
            <Block label="Reference" id="rule-reference" errors={errors("reference")}>
              <ChoiceSelect id="rule-reference" value={form.reference} onChange={(v) => set("reference", v as Reference)}
                options={Object.entries(REFERENCE_LABEL) as [Reference, string][]} />
            </Block>
          )}
          <Block label="Adjust (%)" id="rule-pct" errors={errors("adjust_pct")}>
            <Input id="rule-pct" type="number" step="0.01" inputMode="decimal" className="font-mono" placeholder="0"
              value={form.adjust_pct} onChange={(e) => set("adjust_pct", e.target.value)} />
          </Block>
          {form.kind !== "over_time" && (
            <Block label="Adjust (€)" id="rule-abs" errors={errors("adjust_abs")}>
              <Input id="rule-abs" type="number" step="0.01" inputMode="decimal" className="font-mono" placeholder="0.00"
                value={form.adjust_abs} onChange={(e) => set("adjust_abs", e.target.value)} />
            </Block>
          )}
          <Block label="Round to" id="rule-round" errors={errors("round_to")}>
            <ChoiceSelect id="rule-round" value={form.round_to || ALL} options={ROUND_OPTIONS}
              onChange={(v) => set("round_to", (v === ALL ? "" : v) as RuleFields["round_to"])} />
          </Block>
        </div>
      </div>

      <div className="grid grid-cols-1 gap-3 min-[560px]:grid-cols-2">
        <Block label="Markets" id="rule-markets" errors={errors("markets")}>
          <ChoiceSelect id="rule-markets" value={form.markets} options={MARKET_OPTIONS}
            onChange={(v) => set("markets", v as RuleMarkets)} />
        </Block>
        <Block label="Position in the list" id="rule-position" errors={errors("position")}>
          <ChoiceSelect id="rule-position" value={String(form.position)} options={positions}
            onChange={(v) => set("position", Number(v))} />
        </Block>
      </div>

      <p role="status" aria-label="Impact" className="m-0 rounded-lg bg-muted px-3.5 py-3 text-[13px]">
        {impact === "loading" ? (
          "Checking what the rule would do…"
        ) : impact === "error" ? (
          "The impact could not be computed: check the fields."
        ) : (
          <>
            Would match <b>{intcomma(impact.matched)} {pluralize(impact.matched, "listing", "listings")}</b> today and
            move <b>{intcomma(impact.moves)} {pluralize(impact.moves, "price", "prices")}</b> ({intcomma(impact.down)} down,{" "}
            {intcomma(impact.up)} up). Floors still apply.
          </>
        )}
      </p>

      <div className={DIALOG_FOOT}>
        <span className="flex-grow text-[12.5px] text-muted-foreground">Saved rules apply from the next run.</span>
        <Button type="button" disabled={save.isPending} onClick={(e) => submit(e, false)}>Save as draft</Button>
        <Button type="submit" variant="primary" disabled={save.isPending}>Save and turn on</Button>
      </div>
    </form>
  );
}

/** What the rule would do today: asked 400 ms after the last change; answers to older forms are dropped. */
function useImpact(form: Form, id: number | undefined): Impact | "loading" | "error" {
  const [impact, setImpact] = useState<Impact | "loading" | "error">("loading");
  const latest = useRef(0);
  const payload = JSON.stringify({ ...fieldsOf(form), enabled: true, draft: false, ...(id ? { id } : {}) });
  const ask = useDebouncedCallback((body: string, n: number) => {
    previewRule(JSON.parse(body) as RuleFields & { id?: number }).then(
      (result) => n === latest.current && setImpact(result),
      () => n === latest.current && setImpact("error"),
    );
  }, 400);
  useEffect(() => {
    const n = ++latest.current;
    setImpact("loading");
    ask(payload, n);
  }, [payload, ask]);
  return impact;
}

function Block({ label, id, errors, children }: { label: string; id: string; errors?: string[]; children: ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <Label htmlFor={id} className="text-[12.5px] font-medium text-text-3">{label}</Label>
      {children}
      <Errors errors={errors} />
    </div>
  );
}

type ConditionsProps = {
  rows: Row[];
  setRows: (rows: Row[]) => void;
  setRow: (key: number, changes: Partial<Row>) => void;
  errors?: string[];
};

/** "When a listing matches": one row per condition (all of them must match); none means any listing. */
function Conditions({ rows, setRows, setRow, errors }: ConditionsProps) {
  const { data: games } = useGames();
  const choices = useQuery({ queryKey: ["choices"], queryFn: getChoices });
  const options: Partial<Record<ConditionField, [string, string][]>> = {
    game: (games ?? []).map((g) => [g.slug, g.name]),
    condition: (choices.data?.conditions ?? []).map(([code]) => [code, code]),
    language: choices.data?.languages ?? [],
  };
  const fieldOptions = Object.entries(FIELDS).map(([f, meta]) => [f, meta.label] as [string, string]);

  return (
    <fieldset className="m-0 flex flex-col gap-2 border-0 p-0" aria-label="Conditions">
      <legend className="mb-2 p-0 text-[12.5px] font-medium text-text-3">When a listing matches</legend>
      {rows.length === 0 && <p className="m-0 text-[13px] text-muted-foreground">Any listing (no conditions).</p>}
      {rows.map((row, i) => {
        const meta = FIELDS[row.field];
        const n = i + 1;
        return (
          <div key={row.key} role="group" aria-label={`Condition ${n}`} className="flex flex-wrap items-center gap-2">
            <span className="w-10 text-[12.5px] text-muted-foreground">{i === 0 ? "If" : "and"}</span>
            <ChoiceSelect aria-label={`Condition ${n} field`} className="min-h-10 w-auto flex-[1_1_160px]" value={row.field}
              options={fieldOptions} onChange={(v) => setRow(row.key, { ...newRow(v as ConditionField), key: row.key })} />
            <ChoiceSelect aria-label={`Condition ${n} operator`} className="min-h-10 w-auto flex-[0_0_120px]" value={row.op}
              options={meta.ops.map((op) => [op, OP_LABEL[op]])} onChange={(v) => setRow(row.key, { op: v as ConditionOp })} />
            <div className="flex min-w-0 flex-[1_1_200px] flex-wrap items-center gap-1.5">
              <ConditionValue row={row} n={n} options={options[row.field] ?? []} setRow={(c) => setRow(row.key, c)} />
            </div>
            <Button type="button" variant="ghost" size="icon" className="size-9 min-h-9 border-0 text-lg"
              aria-label={`Remove condition ${n}`} onClick={() => setRows(rows.filter((r) => r.key !== row.key))}>
              ×
            </Button>
          </div>
        );
      })}
      <Errors errors={errors} />
      <button type="button" onClick={() => setRows([...rows, newRow()])}
        className="w-fit cursor-pointer border-0 bg-transparent p-0 font-sans text-[13px] text-brand hover:underline">
        + Add condition
      </button>
    </fieldset>
  );
}

function ConditionValue({ row, n, options, setRow }: { row: Row; n: number; options: [string, string][]; setRow: (c: Partial<Row>) => void }) {
  const meta = FIELDS[row.field];
  const label = `Condition ${n} value`;
  if (meta.value === "choices") {
    return (
      <div role="group" aria-label={label} className="flex flex-wrap gap-1.5">
        {options.map(([value, text]) => {
          const on = row.list.includes(value);
          return (
            <Button key={value} type="button" variant="pill" aria-pressed={on} className="min-h-8"
              onClick={() => setRow({ list: on ? row.list.filter((v) => v !== value) : [...row.list, value] })}>
              {text}
            </Button>
          );
        })}
      </div>
    );
  }
  if (meta.value === "list") {
    return (
      <Input aria-label={label} className="min-h-10" value={row.text} onChange={(e) => setRow({ text: e.target.value })}
        placeholder={row.field === "set" ? "MH2, LTR" : "Mythic, Special Illustration Rare"} />
    );
  }
  if (meta.value === "bool") {
    return (
      <span className="flex items-center gap-2 text-[13px] text-text-3">
        <Switch label={label} checked={row.bool} onChange={(bool) => setRow({ bool })} />
        {row.bool ? "Yes" : "No"}
      </span>
    );
  }
  const unit = row.field === "market" ? "€" : "days";
  const input = (key: "a" | "b", aria: string) => (
    <Input aria-label={aria} type="number" min="0" step={row.field === "market" ? "0.01" : "1"} inputMode="decimal"
      className="min-h-10 w-auto min-w-0 flex-1 font-mono" value={row[key]} onChange={(e) => setRow({ [key]: e.target.value })} />
  );
  return row.op === "between" ? (
    <>
      {input("a", `${label} from`)}
      <span className="text-[13px] text-muted-foreground">and</span>
      {input("b", `${label} to`)}
      <span className="text-[13px] text-muted-foreground">{unit}</span>
    </>
  ) : (
    <>
      {input("a", label)}
      <span className="text-[13px] text-muted-foreground">{unit}</span>
    </>
  );
}

/** A switch (mockup toggles): a button with role="switch". */
export function Switch({ label, checked, disabled, onChange }: { label: string; checked: boolean; disabled?: boolean; onChange: (value: boolean) => void }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cn(
        "flex h-6 w-10 flex-none cursor-pointer rounded-full border-0 p-0.5 transition-colors disabled:cursor-default disabled:opacity-70",
        checked ? "justify-end bg-primary" : "justify-start bg-line-hover",
      )}
    >
      <span className="size-5 rounded-full bg-white shadow-sm" aria-hidden="true" />
    </button>
  );
}
