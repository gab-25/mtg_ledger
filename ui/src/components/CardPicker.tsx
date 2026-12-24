import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { RadioCard, RadioGroup } from "@/components/ui/radio-group";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { EYEBROW, HINT, SCAN_PANEL, SCAN_WARN, SUB, THUMB } from "@/lib/styles";
import { cn } from "@/lib/utils";
import Field, { ChoiceSelect } from "./Field";
import Kbd from "./Kbd";
import { useShortcuts, type Shortcuts } from "../hooks/useShortcuts";
import { useEffect, useState, type FormEvent } from "react";
import { addManual, confirmLine, search } from "../api/scan";
import type { ScanPrinting, Candidate, Line, LineResult, Setup } from "../api/types";

type Props = {
  sessionUuid: string;
  /** A line to confirm; null to add a card by hand. */
  line: Line | null;
  setup: Pick<Setup, "languages" | "conditions" | "expansions">;
  /** Expansion code to search in first (the session's), or undefined for all loaded expansions. */
  defaultSet?: string;
  onDone: (result: LineResult) => void;
  onClose: () => void;
  /** Confirming: discard the line and shoot the card again (shown only when given). */
  onRetake?: () => void;
  /** Confirming: remove the line (shown only when given). */
  onDiscard?: () => void;
  /** "page": full screen over the page (the review); "panel": fills the camera screen's side panel, the camera
   *  stays in view. */
  variant?: "page" | "panel";
};

const SEARCH_DELAY_MS = 250;

type OptionProps = { p: ScanPrinting; otherCard: boolean; shortcut?: number };

function Option({ p, otherCard, shortcut }: OptionProps) {
  const details = [p.variant, p.rarity].filter(Boolean).join(" · ");
  return (
    <RadioCard value={p.id} aria-keyshortcuts={shortcut ? String(shortcut) : undefined}>
      {shortcut !== undefined && <Kbd className="self-center">{shortcut}</Kbd>}
      {p.image_url ? <img className={THUMB} src={p.image_url} alt="" loading="lazy" /> : <span className={THUMB} aria-hidden="true" />}
      <span className="flex min-w-0 flex-1 flex-col gap-[3px]">
        <span className="text-[15px] font-semibold">{p.name}</span>
        {otherCard && <Badge variant="pending" className="min-h-[22px] self-start">Different card · same number</Badge>}
        <span className={cn(SUB, "font-mono")}>
          {p.expansion.code.toUpperCase()} {p.number}
          {details && ` · ${details}`}
        </span>
      </span>
    </RadioCard>
  );
}

/** Confirm an uncertain card (candidates + search) or add one by hand: full screen, or in the camera's side panel.
 *  Keys: 1–9 pick a card, R retakes, Escape decides later, Enter (outside the fields too) confirms. */
export default function CardPicker({ sessionUuid, line, setup, defaultSet, onDone, onClose, onRetake, onDiscard, variant = "page" }: Props) {
  const confirming = line !== null;
  const candidates: Candidate[] = line?.candidates ?? [];
  const readName = line?.read_name?.trim() ?? "";
  // Only a candidate carrying the name read may be preselected: otherwise a quick confirm adds the wrong card.
  const noNameMatch = readName !== "" && !candidates.some((c) => c.matches_name);
  const [picked, setPicked] = useState<string | null>(candidates[0]?.matches_name ? candidates[0].id : null);
  // No candidate has the name read: the right printing may only be found by searching it.
  const [q, setQ] = useState(noNameMatch ? readName : "");
  const [set, setSet] = useState(defaultSet ?? "all");
  const [results, setResults] = useState<ScanPrinting[]>([]);
  const [warnings, setWarnings] = useState<string[]>([]);
  const [language, setLanguage] = useState(line?.language || setup.languages[0]?.code || "");
  const [condition, setCondition] = useState(line?.condition ?? "");
  const [foil, setFoil] = useState(line?.foil ?? false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const query = q.trim();
    if (!query) {
      setResults([]);
      return;
    }
    let stale = false;
    const timer = setTimeout(() => {
      search(sessionUuid, query, set)
        .then((r) => {
          if (stale) return;
          setResults(r.results);
          setWarnings(r.warnings);
        })
        .catch((e: Error) => !stale && setError(e.message));
    }, SEARCH_DELAY_MS);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [q, set, sessionUuid]);

  async function submit(e?: FormEvent) {
    e?.preventDefault();
    if (busy) return;
    if (picked === null || !language) {
      setError("Pick a card and its language.");
      return;
    }
    setBusy(true);
    setError("");
    try {
      const result = confirming
        ? await confirmLine(line.uuid, { printingId: picked, language, condition: condition || undefined, foil })
        : await addManual(sessionUuid, picked, language, foil);
      onDone(result);
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setBusy(false);
    }
  }

  const title = confirming ? "Which one is it?" : "Search a card";
  const shown = [...candidates, ...results.filter((r) => !candidates.some((c) => c.id === r.id))];

  const keys: Shortcuts = { Escape: onClose, Enter: () => void submit() };
  shown.slice(0, 9).forEach((p, i) => (keys[String(i + 1)] = () => setPicked(p.id)));
  if (confirming && onRetake) keys.r = onRetake;
  useShortcuts(keys);
  const panel = variant === "panel";

  const photo = line?.frame_url && (
    <img className={cn("rounded-lg border-2 border-warn", panel ? "w-[132px] self-start" : "w-40")} src={line.frame_url} alt="Captured photo of the card" />
  );
  const searchBar = (
    <div className="flex flex-wrap items-center gap-2" role="search">
      <label htmlFor="picker-q" className="sr-only">Search by name</label>
      <Input id="picker-q" className="min-w-[160px] flex-1" value={q} placeholder="Search by name…" onChange={(e) => setQ(e.target.value)} />
      <label htmlFor="picker-set" className="sr-only">Expansion</label>
      <Select value={set} onValueChange={setSet}>
        <SelectTrigger id="picker-set" className="w-auto"><SelectValue /></SelectTrigger>
        <SelectContent>
          <SelectItem value="all">All loaded expansions</SelectItem>
          {setup.expansions.map((x) => (
            <SelectItem key={x.id} value={x.code}>
              {x.code.toUpperCase()} · {x.name}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
  const options = (
    <RadioGroup aria-label="Card" className="flex flex-col gap-2" value={picked ?? ""} onValueChange={(v) => setPicked(v)}>
      {shown.map((p, i) => (
        <Option key={p.id} p={p} otherCard={readName !== "" && "matches_name" in p && !p.matches_name} shortcut={i < 9 ? i + 1 : undefined} />
      ))}
      {shown.length === 0 && (
        <p className={cn(HINT, "m-0")}>{q.trim() ? `No cards match “${q.trim()}”.` : "Search the card by name."}</p>
      )}
    </RadioGroup>
  );
  const notices = (
    <>
      {warnings.map((w) => (
        <p className={SCAN_WARN} key={w}>{w}</p>
      ))}
      {noNameMatch && candidates.length > 0 && (
        <p className={SCAN_WARN} role="status">No candidate is named “{readName}” — pick one or search.</p>
      )}
      {error && (
        <ul className="m-0 list-none p-0 text-[13px] text-danger" role="alert">
          <li>{error}</li>
        </ul>
      )}
    </>
  );
  const fields = (
    <div className={cn("flex flex-wrap items-end gap-2.5", panel && "grid grid-cols-3 max-[1099px]:grid-cols-2")}>
      <Field label="Language" id="picker-language">
        <ChoiceSelect id="picker-language" className={panel ? undefined : "w-auto"} value={language} onChange={setLanguage}
          options={setup.languages.map((l) => [l.code, l.label])} />
      </Field>
      {confirming && (
        <Field label="Condition" id="picker-condition">
          <ChoiceSelect id="picker-condition" className={panel ? undefined : "w-auto"} value={condition} onChange={setCondition}
            options={setup.conditions.map((c) => [c.code, c.label])} />
        </Field>
      )}
      <Field label="Foil" id="picker-foil" check>
        <Checkbox id="picker-foil" checked={foil} onCheckedChange={(c) => setFoil(c === true)} />
      </Field>
    </div>
  );
  const retake = confirming && onRetake && (
    <Button type="button" variant={panel ? "default" : "ghost"} size={panel ? "sm" : "default"} onClick={onRetake} aria-keyshortcuts="R">
      Retake photo <Kbd>R</Kbd>
    </Button>
  );
  const later = (
    <Button type="button" variant="ghost" size={panel ? "sm" : "default"} onClick={onClose} aria-keyshortcuts="Escape">
      {confirming ? "Decide later" : "Back to camera"} <Kbd>Esc</Kbd>
    </Button>
  );
  const submitLabel = (
    <>
      {confirming ? "Confirm and continue" : "Add card"} <Kbd className="border-white/40 text-primary-foreground">↵</Kbd>
    </>
  );

  if (panel) {
    return (
      <form role="dialog" aria-labelledby="picker-title" className="flex min-h-0 flex-1 flex-col" onSubmit={submit}>
        <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-5">
          <header>
            <div className={cn(EYEBROW, confirming && "text-warn")}>{confirming ? "Needs confirmation" : "Add by hand"}</div>
            <h2 id="picker-title" className="mt-1 mb-0 text-[22px] font-semibold tracking-[-.01em]">{title}</h2>
          </header>
          <div className="flex gap-4 max-[1099px]:flex-col">
            {photo}
            <div className="flex min-w-0 flex-1 flex-col gap-3">
              {searchBar}
              {notices}
              {options}
            </div>
          </div>
          <div className="border-t border-line pt-4">{fields}</div>
        </div>
        <div className="flex flex-none flex-wrap items-center gap-2 border-t border-line px-5 py-3.5">
          {retake}
          {confirming && onDiscard && (
            <Button type="button" variant="ghost" size="sm" className="text-danger" onClick={onDiscard}>Discard</Button>
          )}
          <span className="flex-1" />
          {later}
          <Button type="submit" variant="primary" size="sm" className="font-semibold" disabled={busy} aria-keyshortcuts="Enter">
            {submitLabel}
          </Button>
        </div>
      </form>
    );
  }

  return (
    <div className="fixed inset-0 z-20 overflow-y-auto overscroll-contain bg-background" role="dialog" aria-modal="true" aria-labelledby="picker-title">
      <div className="mx-auto flex max-w-[760px] flex-col gap-5 px-4 pt-6 pb-6">
        <header className="flex flex-wrap items-end justify-between gap-4">
          <div>
            <div className={EYEBROW}>{confirming ? "Needs confirmation" : "Add by hand"}</div>
            <h1 id="picker-title" className="mt-1 mb-0 text-[26px] font-semibold tracking-[-.01em]">{title}</h1>
          </div>
          <div className="flex flex-wrap gap-2">
            {retake}
            {later}
          </div>
        </header>

        {photo}
        {searchBar}

        <form className={SCAN_PANEL} onSubmit={submit}>
          {notices}
          {options}
          {fields}
          <Button type="submit" variant="primary" size="wide" disabled={busy} aria-keyshortcuts="Enter">
            {submitLabel}
          </Button>
        </form>
      </div>
    </div>
  );
}
