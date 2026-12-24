import { useCallback, useEffect, useState } from "react";
import { getRouteApi, useNavigate } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { ApiError } from "../api/client";
import { discardSession, getReview, getSetup, saveSession, undoLine, updateLine } from "../api/scan";
import type { Line, LineChanges, Review, Setup } from "../api/types";
import CardPicker from "../components/CardPicker";
import { ChoiceSelect } from "../components/Field";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogClose, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { APP_MAIN, EMPTY, EYEBROW, HINT, SCAN_WARN, SUB, THUMB } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { useGame } from "../game";
import { useNotify } from "../notifications";
import { sessionLabel } from "./sessionLabel";

const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? "" : "s"}`;

const route = getRouteApi("/$game/scan/$uuid/review");

type View = "all" | "pending" | "foil";

/** The whole session as a table before saving: edit each card in its row, or several at once from the selection. */
export default function ReviewScreen() {
  const { uuid } = route.useParams();
  const game = useGame();
  const navigate = useNavigate();
  const notify = useNotify();
  const [review, setReview] = useState<Review | null>(null);
  const [setup, setSetup] = useState<Setup | null>(null);
  const [confirming, setConfirming] = useState<Line | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [q, setQ] = useState("");
  const [view, setView] = useState<View>("all");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [discarding, setDiscarding] = useState(false);

  const reload = useCallback(() => getReview(uuid).then(setReview), [uuid]);

  useEffect(() => {
    // The review first: its session holds the game (the URL's may be wrong), then the setup of that game.
    getReview(uuid)
      .then(async (r) => {
        if (r.session.game !== game) return void navigate({ to: "/$game/scan/$uuid/review", params: { game: r.session.game, uuid }, replace: true });
        const s = await getSetup(r.session.game);
        setReview(r);
        setSetup(s);
      })
      .catch((e: Error) => setError(e.message));
  }, [uuid, game, navigate]);

  // Every edit can merge or split lines on the server: reload the whole review after it.
  async function act(fn: () => Promise<unknown>) {
    setError("");
    try {
      await fn();
      await reload();
    } catch (err) {
      setError((err as Error).message);
    }
  }

  /** The same change on every selected line, one after the other; the selection is cleared. */
  function bulk(changes: LineChanges) {
    const uuids = [...selected];
    setSelected(new Set());
    return act(async () => {
      for (const u of uuids) await updateLine(u, changes);
    });
  }

  /** Discard the session and its cards, then back to the collection (already discarded elsewhere: the same). */
  async function discard() {
    setBusy(true);
    setError("");
    try {
      await discardSession(uuid);
    } catch (err) {
      if (!(err instanceof ApiError && err.status === 404)) {
        setError((err as Error).message);
        setBusy(false);
        setDiscarding(false);
        return;
      }
    }
    notify([{ level: "success", text: "Scan session discarded." }], { afterNavigation: true });
    void navigate({ to: "/$game/inventory", params: { game } });
  }

  async function save() {
    setBusy(true);
    setError("");
    try {
      const r = await saveSession(uuid);
      notify(r.messages, { afterNavigation: true });
      void navigate({ href: r.redirect });
    } catch (err) {
      setError((err as Error).message);
      setBusy(false);
    }
  }

  if (!review || !setup) {
    return (
      <main className={APP_MAIN}>
        {error ? <p className={SCAN_WARN} role="alert">{error}</p> : <p className={EMPTY}>Loading…</p>}
      </main>
    );
  }

  const { session, lines, pending, copies, unique } = review;
  const foil = lines.filter((l) => l.foil).reduce((n, l) => n + l.quantity, 0);
  const needle = q.trim().toLowerCase();
  const shownLines = view === "pending" ? [] : lines.filter((l) =>
    (view !== "foil" || l.foil) && (!needle || (l.printing?.name ?? "").toLowerCase().includes(needle)));
  const shownPending = view === "foil" || needle ? [] : pending;
  const allSelected = shownLines.length > 0 && shownLines.every((l) => selected.has(l.uuid));
  const toggle = (u: string, on: boolean) =>
    setSelected((s) => {
      const next = new Set(s);
      if (on) next.add(u);
      else next.delete(u);
      return next;
    });
  const conditions = setup.conditions.map((c): [string, string] => [c.code, c.code]);
  const languages = setup.languages.map((l): [string, string] => [l.code, l.code]);

  return (
    <div className="flex min-h-dvh flex-col bg-background">
      <header className="flex flex-none flex-wrap items-center gap-3 border-b border-line bg-card px-5 py-3">
        <Button asChild size="sm">
          <PlainLink to="/$game/scan/$uuid" params={{ game, uuid }}><span aria-hidden="true">←</span> Continue scanning</PlainLink>
        </Button>
        <span className={HINT}>Session · {sessionLabel(session)}{session.default_language ? ` · ${session.default_language}` : ""}</span>
        <div className="ml-auto flex flex-wrap gap-2">
          <Button asChild size="sm" variant="ghost">
            <PlainLink to="/$game/inventory" params={{ game }} onClick={() =>
              notify([{ level: "success", text: "The scan session stays open: resume it from Scan cards." }], { afterNavigation: true })}>
              Exit
            </PlainLink>
          </Button>
          <Button type="button" size="sm" variant="danger" onClick={() => setDiscarding(true)}>Discard session</Button>
        </div>
      </header>

      <Dialog open={discarding} onOpenChange={setDiscarding}>
        <DialogContent title="Discard this session?">
          <p className="m-0 text-sm text-text-2">
            The {plural(copies + pending.length, "card")} scanned in this session are deleted, nothing goes into the collection. This can't be undone.
          </p>
          <div className="flex justify-end gap-2">
            <DialogClose asChild><Button type="button" variant="ghost">Cancel</Button></DialogClose>
            <Button type="button" variant="danger" disabled={busy} onClick={discard}>Discard</Button>
          </div>
        </DialogContent>
      </Dialog>

      <div className="mx-auto flex w-full max-w-[1400px] items-start gap-6 p-6 max-[899px]:flex-col max-[899px]:p-4">
        <main className="flex min-w-0 flex-1 flex-col gap-3.5 max-[899px]:w-full">
          <div>
            <div className={EYEBROW}>Review</div>
            <h1 className="mt-1 mb-0 text-[28px] font-semibold tracking-[-.01em]">{plural(copies, "card")} to save</h1>
            <div className={cn(SUB, "mt-1")}>{unique} unique · duplicates already merged</div>
          </div>

          {error && <p className={SCAN_WARN} role="alert">{error}</p>}

          <div className="flex flex-wrap items-center gap-2.5">
            <label htmlFor="review-q" className="sr-only">Filter by name</label>
            <Input id="review-q" className="w-[260px] max-w-full min-h-9" placeholder="Filter by name…" value={q} onChange={(e) => setQ(e.target.value)} />
            <div className="flex flex-wrap gap-1.5" role="group" aria-label="Show">
              <Button type="button" variant="pill" aria-pressed={view === "all"} onClick={() => setView("all")}>
                All <span className="font-mono">{lines.length + pending.length}</span>
              </Button>
              <Button type="button" variant="pill" aria-pressed={view === "pending"} onClick={() => setView("pending")}
                className={cn(pending.length > 0 && "border-warn-line text-warn")}>
                To confirm <span className="font-mono">{pending.length}</span>
              </Button>
              <Button type="button" variant="pill" aria-pressed={view === "foil"} onClick={() => setView("foil")}>
                Foil <span className="font-mono">{lines.filter((l) => l.foil).length}</span>
              </Button>
            </div>
          </div>

          {selected.size > 0 && (
            <div role="toolbar" aria-label="Selected cards" data-theme="dark"
              className="flex flex-wrap items-center gap-2 rounded-lg bg-bar px-3 py-2 text-foreground">
              <span className="mr-1.5 text-[13px]"><span className="font-mono">{selected.size}</span> selected</span>
              <Select value="" onValueChange={(v) => bulk({ condition: v })}>
                <SelectTrigger aria-label="Set condition" className="min-h-8 w-auto border-bar-line bg-bar-btn"><SelectValue placeholder="Condition" /></SelectTrigger>
                <SelectContent>
                  {setup.conditions.map((c) => <SelectItem key={c.code} value={c.code}>{c.label}</SelectItem>)}
                </SelectContent>
              </Select>
              <Select value="" onValueChange={(v) => bulk({ language: v })}>
                <SelectTrigger aria-label="Set language" className="min-h-8 w-auto border-bar-line bg-bar-btn"><SelectValue placeholder="Language" /></SelectTrigger>
                <SelectContent>
                  {setup.languages.map((l) => <SelectItem key={l.code} value={l.code}>{l.label}</SelectItem>)}
                </SelectContent>
              </Select>
              <Button type="button" size="sm" className="min-h-8 border-bar-line bg-bar-btn" onClick={() => bulk({ foil: true })}>Foil</Button>
              <Button type="button" size="sm" className="min-h-8 border-bar-line bg-bar-btn" onClick={() => bulk({ foil: false })}>Non-foil</Button>
              <Button type="button" size="sm" className="min-h-8 border-bar-line bg-bar-btn text-danger" onClick={() => bulk({ quantity: 0 })}>Remove</Button>
              <Button type="button" size="sm" variant="ghost" className="ml-auto min-h-8" onClick={() => setSelected(new Set())}>Clear</Button>
            </div>
          )}

          <Table>
            <TableHeader>
              <TableRow>
                <TableHead className="w-10">
                  <Checkbox aria-label="Select all" checked={allSelected} disabled={shownLines.length === 0}
                    onCheckedChange={(c) => setSelected(c === true ? new Set(shownLines.map((l) => l.uuid)) : new Set())} />
                </TableHead>
                <TableHead className="w-12"><span className="sr-only">Image</span></TableHead>
                <TableHead>Card</TableHead>
                <TableHead>Set · #</TableHead>
                <TableHead>Condition</TableHead>
                <TableHead>Language</TableHead>
                <TableHead>Finish</TableHead>
                <TableHead className="text-center">Qty</TableHead>
                <TableHead className="w-12"><span className="sr-only">Remove</span></TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {shownPending.map((l) => (
                <TableRow key={l.uuid} className="bg-warn-bg [tbody_&]:hover:bg-warn-bg">
                  <TableCell />
                  <TableCell>
                    {l.frame_url ? <img className={cn(THUMB, "border-warn")} src={l.frame_url} alt="" /> : <span className={THUMB} aria-hidden="true" />}
                  </TableCell>
                  <TableCell colSpan={5}>
                    <span className="font-semibold text-warn">Unconfirmed card</span>{" "}
                    <span className="text-[13px] text-warn">· saving is blocked until it is confirmed or removed</span>
                  </TableCell>
                  <TableCell className="text-center">
                    <Button type="button" size="sm" className="border-warn-line text-warn" onClick={() => setConfirming(l)}>Confirm</Button>
                  </TableCell>
                  <TableCell>
                    <RemoveButton label="Remove unconfirmed card" onClick={() => act(() => updateLine(l.uuid, { quantity: 0 }))} />
                  </TableCell>
                </TableRow>
              ))}
              {shownLines.map((l) => {
                const name = l.printing?.name ?? "";
                const change = (changes: LineChanges) => act(() => updateLine(l.uuid, changes));
                return (
                  <TableRow key={l.uuid} aria-selected={selected.has(l.uuid)}
                    className="aria-selected:bg-row-hover">
                    <TableCell>
                      <Checkbox aria-label={`Select ${name}`} checked={selected.has(l.uuid)} onCheckedChange={(c) => toggle(l.uuid, c === true)} />
                    </TableCell>
                    <TableCell>
                      {l.printing?.image_url ? <img className={THUMB} src={l.printing.image_url} alt="" loading="lazy" /> : <span className={THUMB} aria-hidden="true" />}
                    </TableCell>
                    <TableCell className="font-semibold">{name}</TableCell>
                    <TableCell className="font-mono text-[13px] whitespace-nowrap text-text-2">
                      {l.printing ? `${l.printing.expansion.code.toUpperCase()} ${l.printing.number}` : ""}
                      {l.printing?.variant && <span className={cn(SUB, "block")}>{l.printing.variant}</span>}
                    </TableCell>
                    <TableCell>
                      <ChoiceSelect aria-label={`Condition of ${name}`} className="min-h-9 w-auto font-mono" value={l.condition}
                        onChange={(v) => change({ condition: v })} options={conditions} />
                    </TableCell>
                    <TableCell>
                      <ChoiceSelect aria-label={`Language of ${name}`} className="min-h-9 w-auto font-mono" value={l.language}
                        onChange={(v) => change({ language: v })} options={languages} />
                    </TableCell>
                    <TableCell>
                      <Button type="button" size="sm" aria-pressed={l.foil} aria-label={`Foil ${name}`}
                        className="aria-pressed:border-foil aria-pressed:text-foil" onClick={() => change({ foil: !l.foil })}>
                        {l.foil ? "Foil" : "Non-foil"}
                      </Button>
                    </TableCell>
                    <TableCell className="text-center">
                      <div className="inline-flex items-center gap-1">
                        <Button type="button" size="sm" className="w-9 px-0" aria-label={`Remove one copy of ${name}`} onClick={() => act(() => undoLine(l.uuid))}>−</Button>
                        <span className="min-w-6 text-center font-mono">{l.quantity}</span>
                        <Button type="button" size="sm" className="w-9 px-0" aria-label={`Add one copy of ${name}`} onClick={() => change({ quantity: l.quantity + 1 })}>+</Button>
                      </div>
                    </TableCell>
                    <TableCell>
                      <RemoveButton label={`Remove ${name}`} onClick={() => change({ quantity: 0 })} />
                    </TableCell>
                  </TableRow>
                );
              })}
              {shownLines.length === 0 && shownPending.length === 0 && (
                <TableRow>
                  <TableCell colSpan={9}>
                    <p className={EMPTY}>{lines.length + pending.length === 0 ? "No cards scanned yet." : "No cards match."}</p>
                  </TableCell>
                </TableRow>
              )}
            </TableBody>
          </Table>
        </main>

        <aside aria-label="Save" className="sticky top-6 flex w-[320px] flex-none flex-col gap-3.5 rounded-xl border border-line bg-card p-5 max-[899px]:static max-[899px]:w-full">
          <dl className="m-0 grid grid-cols-[1fr_auto] gap-x-3 gap-y-2.5 text-sm">
            <dt className="text-muted-foreground">Copies</dt><dd className="m-0 text-right font-mono">{copies}</dd>
            <dt className="text-muted-foreground">Unique</dt><dd className="m-0 text-right font-mono">{unique}</dd>
            <dt className="text-muted-foreground">Foil</dt><dd className="m-0 text-right font-mono">{foil}</dd>
            <dt className={pending.length ? "text-warn" : "text-muted-foreground"}>To confirm</dt>
            <dd className={cn("m-0 text-right font-mono", pending.length > 0 && "text-warn")}>{pending.length}</dd>
          </dl>
          <Button type="button" variant="primary" size="wide" disabled={busy || pending.length > 0 || lines.length === 0} onClick={save}>
            Save {plural(copies, "card")}
          </Button>
          {pending.length > 0 && (
            <p className="m-0 text-xs text-warn">Confirm or remove {plural(pending.length, "card")} to save.</p>
          )}
          <p className={cn(HINT, "m-0")}>Saved cards go into the collection.</p>
        </aside>
      </div>

      {confirming && (
        <CardPicker
          sessionUuid={uuid}
          line={confirming}
          setup={setup}
          defaultSet={session.expansion?.code}
          onDone={() => {
            setConfirming(null);
            void act(async () => {});
          }}
          onClose={() => setConfirming(null)}
        />
      )}
    </div>
  );
}

function RemoveButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <Button type="button" size="icon" variant="ghost" className="size-9 border-0" aria-label={label} title={label} onClick={onClick}>
      <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
        <path d="M6 6l12 12M18 6L6 18" />
      </svg>
    </Button>
  );
}
