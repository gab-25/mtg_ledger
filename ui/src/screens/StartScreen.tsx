import { useEffect, useState, type FormEvent } from "react";
import { useNavigate } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { ApiError } from "../api/client";
import { discardSession, getSetup, listSessions, startSession } from "../api/scan";
import type { OpenSession, Setup } from "../api/types";
import Field from "../components/Field";
import Header from "../components/Header";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { RadioChip, RadioGroup } from "@/components/ui/radio-group";
import { ALL, Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { APP_MAIN, EYEBROW, HINT, SCAN_BOX, SCAN_WARN } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { useGame } from "../game";
import { naturaltime, pluralize } from "../format";
import { ScanIcon, TrashIcon } from "../components/icons";
import CameraSelect from "../components/CameraSelect";
import Kbd from "../components/Kbd";
import { useCamera } from "../camera/useCamera";

/** /scan/ as a page (direct links, reloads): the start form under the scan header. */
export default function StartScreen() {
  const game = useGame();
  return (
    <main className={APP_MAIN}>
      <Header eyebrow="Collection" title="Scan cards" />
      <ScanStartForm game={game} />
    </main>
  );
}

/** "Scan cards" from the app: the same start form in a modal, over the page the user is on. */
export function ScanStartDialog({ game, open, onOpenChange }: { game: string; open: boolean; onOpenChange: (open: boolean) => void }) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent title="Scan cards" className="w-[min(920px,calc(100vw-48px))]">{open && <ScanStartForm game={game} />}</DialogContent>
    </Dialog>
  );
}

/** Setup warnings, expansion, defaults and lot beside the webcam's preview and the open sessions; start a session
 *  and go to the camera. */
function ScanStartForm({ game }: { game: string }) {
  const navigate = useNavigate();
  const [setup, setSetup] = useState<Setup | null>(null);
  const [expansion, setExpansion] = useState("");
  const [condition, setCondition] = useState("NM");
  const [language, setLanguage] = useState("EN");
  const [lot, setLot] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [open, setOpen] = useState<OpenSession[]>([]);

  // Sessions left open (e.g. still scanning in another tab): offered to resume. Optional, a failure hides them.
  // Another game's answers arriving late (a switch between /mtg/scan and /pokemon/scan) are ignored.
  useEffect(() => {
    let cancelled = false;
    listSessions(game)
      .then((r) => !cancelled && setOpen(r.results))
      .catch(() => !cancelled && setOpen([]));
    return () => {
      cancelled = true;
    };
  }, [game]);

  useEffect(() => {
    let cancelled = false;
    getSetup(game)
      .then((s) => {
        if (cancelled) return;
        setSetup(s);
        setExpansion(s.defaults.expansion_id === null ? "" : String(s.defaults.expansion_id));
        setCondition(s.defaults.condition);
        setLanguage(s.defaults.language || "EN");
      })
      .catch((e: Error) => !cancelled && setError(e.message));
    return () => {
      cancelled = true;
    };
  }, [game]);

  async function discard(uuid: string) {
    try {
      await discardSession(uuid);
    } catch (err) {
      // 404: already discarded (another tab). Anything else is shown and the session stays listed.
      if (!(err instanceof ApiError && err.status === 404)) return void setError((err as Error).message);
    }
    setOpen((list) => list.filter((s) => s.uuid !== uuid));
  }

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    try {
      const { session } = await startSession(game, expansion ? Number(expansion) : null, condition, language, lot.trim());
      void navigate({ to: "/$game/scan/$uuid", params: { game, uuid: session.uuid } });
    } catch (err) {
      setError((err as Error).message);
      setBusy(false);
    }
  }

  return (
    <form className="flex flex-col gap-6" onSubmit={submit}>
      {error && <p className={SCAN_WARN} role="alert">{error}</p>}
      {setup && (setup.missing.length > 0 || setup.warnings.length > 0) && (
        <div className="flex flex-col gap-2">
          {setup.missing.map((m) => (
            <p className={SCAN_WARN} role="alert" key={m.url}>
              {m.message}{m.url && <> <a href={m.url}>See how to set it up</a>.</>}
            </p>
          ))}
          {setup.warnings.map((w) => (
            <p className={SCAN_WARN} key={w}>{w}</p>
          ))}
        </div>
      )}
      {setup && (
        <>
          <div className="grid grid-cols-2 items-start gap-7 max-[899px]:grid-cols-1">
            <div className="flex min-w-0 flex-col gap-5">
              <Field label="Expansion" id="expansion" help="Locking one expansion makes recognition faster and more accurate.">
                <Select value={expansion || ALL} onValueChange={(v) => setExpansion(v === ALL ? "" : v)}>
                  <SelectTrigger id="expansion"><SelectValue /></SelectTrigger>
                  <SelectContent>
                    <SelectItem value={ALL}>All expansions</SelectItem>
                    {setup.expansions.map((x) => (
                      <SelectItem key={x.id} value={String(x.id)}>
                        {x.code.toUpperCase()} · {x.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </Field>

              <fieldset className={SCAN_BOX}>
                <legend className={cn(EYEBROW, "px-1.5")}>Defaults</legend>
                <span id="condition-label" className="text-sm">Condition</span>
                <RadioGroup aria-labelledby="condition-label" className="flex flex-wrap gap-1.5" value={condition} onValueChange={setCondition}>
                  {setup.conditions.map((c) => (
                    <RadioChip key={c.code} value={c.code} aria-label={c.code} title={c.label}>
                      {c.code}
                    </RadioChip>
                  ))}
                </RadioGroup>
                <span id="language-label" className="text-sm">Language</span>
                <RadioGroup aria-labelledby="language-label" className="flex flex-wrap gap-1.5" value={language} onValueChange={setLanguage}>
                  {setup.languages.map((l) => (
                    <RadioChip key={l.code} value={l.code} aria-label={l.label} title={l.code}>
                      {l.code}
                    </RadioChip>
                  ))}
                </RadioGroup>
                <p className={cn(HINT, "m-0")}>Condition and language apply to every card in the session. Foil is read from each card.</p>
              </fieldset>

              <Field label="Purchase lot" id="scan-lot" help="Optional: the lot code (e.g. PL-0415) the scanned cards came from.">
                <Input id="scan-lot" name="lot" maxLength={20} placeholder="PL-0415" autoComplete="off" className="font-mono"
                  value={lot} onChange={(e) => setLot(e.target.value)} />
              </Field>
            </div>

            <div className="flex min-w-0 flex-col gap-5">
              <CameraPreview />
              {open.length > 0 && <OpenSessions game={game} sessions={open} onDiscard={discard} />}
            </div>
          </div>

          <div className="flex items-center gap-4 border-t border-line pt-4 max-[599px]:flex-col max-[599px]:items-stretch">
            <p className={cn(HINT, "m-0 flex-1")}>Cards stay in a draft until you save them.</p>
            <Button type="submit" variant={open.length > 0 ? "raised" : "primary"} disabled={busy} aria-keyshortcuts="Enter">
              Start scanning
              <Kbd className={open.length > 0 ? undefined : "border-white/40 text-primary-foreground"}>↵</Kbd>
            </Button>
          </div>
        </>
      )}
    </form>
  );
}

/** The webcam the camera screen will use, live: pick it and check the framing before starting. */
function CameraPreview() {
  const { videoRef, error, devices, current, select } = useCamera();
  return (
    <div className="flex flex-col gap-2.5">
      <Field label="Camera" id="scan-camera">
        <CameraSelect id="scan-camera" className="w-full max-w-none" devices={devices} current={current} onSelect={select} />
      </Field>
      <div className="relative flex aspect-[16/10] items-center justify-center overflow-hidden rounded-lg bg-sidebar">
        <video ref={videoRef} className="absolute inset-0 h-full w-full object-cover" playsInline muted autoPlay />
        <div aria-hidden="true" className="relative aspect-[63/88] h-[78%] rounded-[10px] border-2 border-dashed border-white/60" />
        {error && <p className="absolute inset-x-3 bottom-3 m-0 rounded-sm bg-black/70 px-2 py-1 text-xs text-white">{error}</p>}
      </div>
      <p className={cn(HINT, "m-0")}>The card should fill the dashed box, on a plain mat. The camera stays on when you start.</p>
    </div>
  );
}

/** The open sessions, newest activity first: the first one stands out, each one resumes at its camera page or is discarded. */
function OpenSessions({ game, sessions, onDiscard }: { game: string; sessions: OpenSession[]; onDiscard: (uuid: string) => Promise<void> }) {
  const [confirming, setConfirming] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  return (
    <section aria-labelledby="open-sessions" className="flex flex-col gap-2.5">
      <h2 id="open-sessions" className={cn(EYEBROW, "m-0 font-normal")}>Open sessions</h2>
      <ul className="m-0 flex list-none flex-col gap-2 p-0">
        {sessions.map((s, i) => {
          const label = `${s.expansion ? `${s.expansion.code.toUpperCase()} · ${s.expansion.name}` : "All expansions"} · ${s.default_condition}${s.default_language ? ` · ${s.default_language}` : ""}`;
          const cards = `${s.count} card${pluralize(s.count)}`;
          return (
            <li
              key={s.uuid}
              className={cn(
                "flex min-h-[66px] items-center gap-3.5 rounded-lg border py-3 pr-3 pl-3.5",
                confirming === s.uuid ? "border-danger-line bg-danger-bg" : i === 0 ? "border-brand-line bg-brand-bg" : "border-line bg-surface-2",
              )}
            >
              {confirming === s.uuid ? (
                <>
                  <p className="m-0 min-w-0 flex-1 text-sm text-danger-hi">
                    Discard this session and its {cards}?
                  </p>
                  <Button type="button" variant="ghost" size="sm" disabled={busy} onClick={() => setConfirming(null)}>Cancel</Button>
                  <Button
                    type="button"
                    variant="danger"
                    size="sm"
                    disabled={busy}
                    onClick={async () => {
                      setBusy(true);
                      await onDiscard(s.uuid);
                      setBusy(false);
                      setConfirming(null);
                    }}
                  >
                    Discard
                  </Button>
                </>
              ) : (
                <>
                  <span aria-hidden="true" className="inline-flex size-10 flex-none items-center justify-center rounded-lg bg-brand-bg text-brand max-[479px]:hidden">
                    <ScanIcon size={20} />
                  </span>
                  <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                    <span className="truncate font-semibold">
                      {s.expansion ? (
                        <>
                          {s.expansion.code.toUpperCase()}
                          <span className="max-[479px]:hidden"> · {s.expansion.name}</span>
                        </>
                      ) : (
                        "All expansions"
                      )}{" "}
                      · {s.default_condition}{s.default_language ? ` · ${s.default_language}` : ""}
                    </span>
                    <span className="text-xs text-muted-foreground">
                      <span className="font-mono text-text-2">{cards}</span> · started {naturaltime(s.created_at)}
                    </span>
                  </div>
                  <Button type="button" variant="ghost" size="icon" className="size-10" aria-label={`Discard ${label}`} title="Discard session"
                    onClick={() => setConfirming(s.uuid)}>
                    <TrashIcon />
                  </Button>
                  <Button asChild variant={i === 0 ? "primary" : "raised"} className="min-h-10">
                    <PlainLink to="/$game/scan/$uuid" params={{ game, uuid: s.uuid }} aria-label={`Resume ${label}`}>Resume</PlainLink>
                  </Button>
                </>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
