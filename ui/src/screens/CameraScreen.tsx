import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { getRouteApi, useNavigate } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { ApiError } from "../api/client";
import { capture, getReview, getSession, getSetup, isNetworkError, undoLine, updateLine } from "../api/scan";
import type { Line, LineResult, Review, Session, Setup } from "../api/types";
import { useAutoscan, type ScanPhase } from "../autoscan/useAutoscan";
import { cropToGuide, toJpeg } from "../camera/crop";
import { useCamera } from "../camera/useCamera";
import CardPicker from "../components/CardPicker";
import CameraSelect from "../components/CameraSelect";
import Kbd from "../components/Kbd";
import LastCardToast, { lineMeta, type Toast } from "../components/LastCardToast";
import { useShortcuts } from "../hooks/useShortcuts";
import { useGame } from "../game";
import { Button } from "@/components/ui/button";
import { APP_MAIN, EMPTY, EYEBROW, SCAN_WARN, SUB, THUMB } from "@/lib/styles";
import { cn } from "@/lib/utils";

const route = getRouteApi("/$game/scan/$uuid/");

/** The card-shaped frame over the video; its border shows the autoscan phase (data-phase). */
const GUIDE = [
  "relative flex aspect-[63/88] w-[min(88cqw,calc(78cqh*63/88))] items-center justify-center rounded-xl",
  "border-2 border-[rgba(236,232,223,.7)] shadow-[0_0_0_100vmax_rgba(10,10,13,.55)] transition-[border-color,box-shadow] duration-150",
  "data-[phase=next]:border-dashed data-[phase=next]:border-muted-foreground",
  "data-[phase=steadying]:border-primary data-[phase=steadying]:shadow-[0_0_0_4px_var(--color-brand-bg),0_0_0_100vmax_rgba(10,10,13,.55)]",
  "data-[phase=busy]:border-dashed data-[phase=busy]:border-primary",
  "data-[phase=paused]:border-dashed data-[phase=paused]:border-muted-foreground",
].join(" ");

const HELP: Record<ScanPhase, string> = {
  armed: "Frame the whole card",
  next: "Put the next card",
  steadying: "Hold still…",
  busy: "Recognising…",
  paused: "Frame the whole card",
};

const SHORTCUTS: [key: string, action: string][] = [
  ["F", "foil last card"],
  ["⌫", "undo last card"],
  ["/", "search by name"],
  ["P", "pause autoscan"],
];

function addedState(line: Line) {
  return `Added · ${line.quantity} ${line.quantity === 1 ? "copy" : "copies"}`;
}

type Picker = { line: Line | null } | null;

type CameraProps = {
  session: Session;
  setup: Setup;
  count: number;
  setCount: (n: number) => void;
  toast: Toast | null;
  setToast: (t: Toast | null) => void;
  picker: Picker;
  setPicker: (p: Picker) => void;
  /** Set to the autoscan's retake, for the confirm panel's Retake photo. */
  retakeRef: { current: () => void };
  /** The side panel's content while the picker is open (it replaces the session). */
  pickerPanel: ReactNode;
};

/** The camera page: the computer's webcam, with the session (last card, cards so far) or the picker beside it. */
function Camera({ session, count, setCount, toast, setToast, picker, setPicker, retakeRef, pickerPanel }: CameraProps) {
  const { videoRef, error, devices, current, select } = useCamera();
  const guideRef = useRef<HTMLDivElement | null>(null);
  const [capturing, setCapturing] = useState(false);
  const [stopped, setStopped] = useState(false);
  const busy = useRef(false);
  /** An upload that failed for lack of network: the next shot resends it (same photo, same id) instead. */
  const failed = useRef<{ frame: Blob; captureId: string } | null>(null);
  const doneRef = useRef<(noCard: boolean) => void>(() => {});
  const debug = route.useSearch().debug === "1";
  const lines = useSessionLines(session.uuid, [count, toast, picker]);

  const shoot = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    let noCard = false;
    setCapturing(true);
    try {
      let shot = failed.current;
      if (!shot) {
        const video = videoRef.current;
        const guide = guideRef.current;
        const frame = await toJpeg(video && guide ? cropToGuide(video, guide) : document.createElement("canvas"));
        shot = { frame, captureId: crypto.randomUUID() };
      }
      failed.current = shot;
      const r = await capture(session.uuid, shot.frame, shot.captureId);
      failed.current = null;
      setCount(r.count);
      if (r.result === "confirm" && r.line) {
        setToast(null);
        setPicker({ line: r.line });
      } else if (r.result === "added" || r.result === "handled") {
        setToast({ state: r.message, line: r.line });
      } else {
        noCard = r.result === "no_card";
        setToast({ state: r.message, line: null, error: noCard });
      }
    } catch (err) {
      if (isNetworkError(err) && failed.current) {
        setToast({ state: "No connection — retry to send the same photo", line: null, error: true, retry: true });
        return;
      }
      failed.current = null;
      if (err instanceof ApiError) setToast({ state: err.message, line: null, error: true, helpUrl: err.helpUrl });
      else setToast({ state: (err as Error).message, line: null, error: true });
    } finally {
      busy.current = false;
      setCapturing(false);
      doneRef.current(noCard);
    }
  }, [session.uuid, setCount, setToast, setPicker, videoRef]);

  const auto = useAutoscan({ videoRef, guideRef, paused: picker !== null || stopped, onCapture: shoot, debug });
  doneRef.current = auto.done;
  retakeRef.current = auto.retake;

  async function onFoil() {
    const line = toast?.line;
    if (!toast || !line?.printing) return;
    try {
      const r = await updateLine(line.uuid, { foil: !line.foil });
      setCount(r.count);
      setToast({ ...toast, line: r.line });
    } catch (err) {
      setToast({ state: (err as Error).message, line: null, error: true });
    }
  }

  async function onUndo() {
    const line = toast?.line;
    if (!line?.printing) return;
    try {
      const r = await undoLine(line.uuid);
      setCount(r.count);
      setToast(r.line ? { state: "Removed one copy", line: r.line } : { state: "Removed", line: null });
    } catch (err) {
      setToast({ state: (err as Error).message, line: null, error: true });
    }
  }

  const search = () => !capturing && setPicker({ line: null });
  useShortcuts({ f: onFoil, Backspace: onUndo, "/": search, p: () => setStopped((s) => !s) }, picker === null);

  const review = { to: "/$game/scan/$uuid/review", params: { game: session.game, uuid: session.uuid } } as const;
  const help = picker
    ? `Autoscan paused — ${picker.line ? "confirm" : "add"} the card on the right`
    : stopped
      ? "Autoscan paused — press P to resume"
      : HELP[auto.phase];
  return (
    <main data-theme="dark" className="flex h-dvh flex-col overscroll-none bg-[#0A0A0D] text-foreground max-[899px]:h-auto max-[899px]:min-h-dvh">
      <header className="flex flex-none flex-wrap items-center gap-2.5 border-b border-side-line px-4 py-3">
        <PlainLink className="flex size-9 flex-none items-center justify-center rounded-md bg-card text-foreground hover:text-foreground" {...review} aria-label="Close and review">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
            <path d="M6 6l12 12M18 6L6 18" />
          </svg>
        </PlainLink>
        <span className="min-w-0 truncate text-[15px] font-semibold">
          {session.expansion ? `${session.expansion.code.toUpperCase()} · ${session.expansion.name}` : "All expansions"}
        </span>
        <span className="rounded-sm border border-line px-1.5 py-0.5 font-mono text-xs text-muted-foreground">
          {[session.default_condition, session.default_language].filter(Boolean).join(" · ")}
        </span>
        <span className="flex-1" />
        {devices.length > 1 && <CameraSelect devices={devices} current={current} onSelect={select} className="min-h-9" />}
        <Button asChild variant="primary" size="sm" className="font-semibold">
          <PlainLink {...review}>
            Review <span className="font-mono" data-testid="count">{count}</span> →
          </PlainLink>
        </Button>
      </header>

      <div className="flex min-h-0 flex-1 max-[899px]:flex-col">
        <section aria-label="Camera" className="flex min-w-0 flex-1 flex-col">
          {/* size containment: the guide is as large as the stage allows, leaving room below for the help line */}
          <div className="relative flex min-h-0 flex-1 flex-col items-center justify-center gap-3.5 overflow-hidden bg-[#15181D] @container-size max-[899px]:h-[62vh] max-[899px]:flex-none">
            <video ref={videoRef} className="absolute inset-0 h-full w-full object-cover" playsInline muted autoPlay />
            <div ref={guideRef} className={GUIDE} data-phase={picker || stopped ? "paused" : auto.phase} />
            <p className="relative m-0 px-4 text-center text-[15px] font-medium text-text-2">{error ?? help}</p>
            {picker === null && (
              <button type="button" aria-pressed={!stopped} aria-keyshortcuts="P" onClick={() => setStopped((s) => !s)}
                className="absolute top-4 left-4 flex cursor-pointer items-center gap-1.5 rounded-full border-0 bg-black/75 px-3 py-1.5 text-xs text-foreground">
                <span aria-hidden="true" className={cn("size-2 rounded-full", stopped ? "bg-warn" : "bg-ok")} />
                Autoscan
                <span className="text-muted-foreground">{stopped ? "paused" : "on"}</span>
              </button>
            )}
            {debug && auto.metrics && (
              <pre className="absolute top-14 left-2 m-0 rounded-lg bg-black/65 p-2 font-mono text-xs leading-[1.4] text-white" data-testid="debug">
                {`${auto.phase}\nedges ${auto.metrics.edges.toFixed(3)} ${auto.metrics.present ? "card" : "empty"}\n` +
                  `sharp ${auto.metrics.sharpness.toFixed(2)} ${auto.metrics.sharp ? "ok" : "blur"} ` +
                  `(${auto.metrics.sharpRange.map((x) => x.toFixed(2)).join("–")})\n` +
                  `motion ${auto.metrics.motion.toFixed(1)} ${auto.metrics.still ? "still" : "moving"} ` +
                  `(${auto.metrics.motionRange.map((x) => x.toFixed(1)).join("–")})\n` +
                  `change ${auto.metrics.change.toFixed(1)} bg ${auto.metrics.fromBackground.toFixed(1)}`}
              </pre>
            )}
          </div>
          <ul aria-label="Keyboard shortcuts" className="m-0 flex flex-none list-none flex-wrap gap-x-5 gap-y-1.5 border-t border-side-line px-5 py-3 text-xs text-muted-foreground max-[899px]:hidden">
            {SHORTCUTS.map(([key, action]) => (
              <li key={key}><Kbd className="text-foreground">{key}</Kbd> {action}</li>
            ))}
          </ul>
        </section>

        <aside
          aria-label="Session"
          className={cn(
            "flex w-[400px] flex-none flex-col border-l border-side-line bg-card max-[1099px]:w-[340px] max-[899px]:w-full max-[899px]:border-t max-[899px]:border-l-0",
            picker && "w-[520px] max-[1099px]:w-[420px]",
          )}
        >
          {picker ? (
            pickerPanel
          ) : (
            <>
              <div className="p-4">
                <LastCardToast toast={toast} onFoil={onFoil} onUndo={onUndo} onRetry={auto.manual} />
                {!toast && <p className="m-0 rounded-xl border border-dashed border-line p-4 text-center text-[13px] text-muted-foreground">The cards you scan show up here.</p>}
              </div>
              <SessionLines lines={lines} onConfirm={(l) => setPicker({ line: l })} />
              <div className="flex-none border-t border-side-line px-4 py-3">
                <Button type="button" className="w-full" disabled={capturing} onClick={search} aria-keyshortcuts="/">
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
                    <circle cx="11" cy="11" r="7" />
                    <path d="M20 20l-3.5-3.5" />
                  </svg>
                  Search by name <Kbd>/</Kbd>
                </Button>
              </div>
            </>
          )}
        </aside>
      </div>
    </main>
  );
}

/** The session's review (cards so far), reloaded whenever one of `deps` changes; null until loaded or if it fails. */
function useSessionLines(uuid: string, deps: unknown[]) {
  const [review, setReview] = useState<Review | null>(null);
  useEffect(() => {
    let stale = false;
    getReview(uuid)
      .then((r) => !stale && setReview(r))
      .catch(() => {});
    return () => {
      stale = true;
    };
  }, [uuid, ...deps]);
  return review;
}

/** The cards of the session so far: the ones to confirm first, then the others with their copies. */
function SessionLines({ lines, onConfirm }: { lines: Review | null; onConfirm: (line: Line) => void }) {
  if (!lines) return <div className="flex-1" />;
  return (
    <section aria-labelledby="session-lines" className="flex min-h-0 flex-1 flex-col max-[899px]:max-h-[50vh]">
      <div className="flex items-baseline justify-between px-4 pb-2">
        <h2 id="session-lines" className={cn(EYEBROW, "m-0 font-normal")}>This session</h2>
        <span className="text-xs text-muted-foreground">
          <span className="font-mono text-foreground">{lines.copies}</span> {lines.copies === 1 ? "card" : "cards"} ·{" "}
          <span className="font-mono text-foreground">{lines.unique}</span> unique
        </span>
      </div>
      <ul className="m-0 flex min-h-0 flex-1 list-none flex-col gap-0.5 overflow-y-auto px-2 pb-2">
        {lines.pending.map((l) => (
          <li key={l.uuid} className="flex items-center gap-3 rounded-lg border border-warn-line bg-warn-bg p-2">
            {l.frame_url ? <img className={cn(THUMB, "h-12 w-[34px] border-warn")} src={l.frame_url} alt="" /> : <span className={cn(THUMB, "h-12 w-[34px]")} aria-hidden="true" />}
            <span className="flex min-w-0 flex-1 flex-col gap-0.5">
              <span className="text-sm font-semibold text-warn">Unconfirmed card</span>
              <span className={SUB}>{l.candidates.length} {l.candidates.length === 1 ? "candidate" : "candidates"}</span>
            </span>
            <Button type="button" size="sm" variant="ghost" className="border-warn-line text-warn" onClick={() => onConfirm(l)}>Confirm</Button>
          </li>
        ))}
        {lines.lines.map((l) => (
          <li key={`${l.uuid}-${l.condition}-${l.language}-${l.foil}`} className="flex items-center gap-3 rounded-lg p-2">
            {l.printing?.image_url ? <img className={cn(THUMB, "h-12 w-[34px]")} src={l.printing.image_url} alt="" loading="lazy" /> : <span className={cn(THUMB, "h-12 w-[34px]")} aria-hidden="true" />}
            <span className="flex min-w-0 flex-1 flex-col gap-0.5">
              <span className="truncate text-sm">{l.printing?.name}</span>
              <span className={cn(SUB, "font-mono")}>{lineMeta(l)}</span>
            </span>
            <span className="font-mono text-[13px]" aria-label={`${l.quantity} ${l.quantity === 1 ? "copy" : "copies"}`}>×{l.quantity}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

export default function CameraScreen() {
  const { uuid } = route.useParams();
  const game = useGame();
  const { debug } = route.useSearch();
  const navigate = useNavigate();
  const [session, setSession] = useState<Session | null>(null);
  const [setup, setSetup] = useState<Setup | null>(null);
  const [count, setCount] = useState(0);
  const [toast, setToast] = useState<Toast | null>(null);
  const [picker, setPicker] = useState<Picker>(null);
  const [error, setError] = useState("");
  const retakeRef = useRef<() => void>(() => {});

  useEffect(() => {
    // The session first: it holds the game (the URL's may be wrong), then the setup of that game.
    getSession(uuid)
      .then(async ({ session: s }) => {
        if (s.status === "saved") return void navigate({ to: "/$game/inventory", params: { game: s.game }, replace: true });
        if (s.game !== game) return void navigate({ to: "/$game/scan/$uuid", params: { game: s.game, uuid }, search: { debug }, replace: true });
        const st = await getSetup(s.game);
        setSession(s);
        setSetup(st);
        setCount(s.count);
        if (s.last_line) setToast({ state: "Last added", line: s.last_line });
      })
      .catch((e: Error) => setError(e.message));
  }, [uuid, game, debug, navigate]);

  function pickerDone(r: LineResult) {
    setCount(r.count);
    if (r.line) setToast({ state: addedState(r.line), line: r.line });
    setPicker(null);
  }

  /** Retake photo: the uncertain line is discarded and the card still in the box is shot again. */
  async function retake(line: Line) {
    try {
      const r = await undoLine(line.uuid);
      setCount(r.count);
      setToast(null);
      retakeRef.current();
    } catch (err) {
      setToast({ state: (err as Error).message, line: null, error: true });
    }
    setPicker(null);
  }

  /** Discard: the uncertain line is removed and scanning goes on. */
  async function discard(line: Line) {
    try {
      const r = await updateLine(line.uuid, { quantity: 0 });
      setCount(r.count);
      setToast({ state: "Removed", line: null });
    } catch (err) {
      setToast({ state: (err as Error).message, line: null, error: true });
    }
    setPicker(null);
  }

  if (error) return <main className={APP_MAIN}><p className={SCAN_WARN} role="alert">{error}</p></main>;
  if (!session || !setup) return <main className={APP_MAIN}><p className={EMPTY}>Loading…</p></main>;

  const pickerPanel = picker && (
    <CardPicker
      key={picker.line?.uuid ?? "search"}
      variant="panel"
      sessionUuid={session.uuid}
      line={picker.line}
      setup={setup}
      defaultSet={session.expansion?.code}
      onDone={pickerDone}
      onClose={() => setPicker(null)}
      onRetake={picker.line ? () => retake(picker.line as Line) : undefined}
      onDiscard={picker.line ? () => discard(picker.line as Line) : undefined}
    />
  );
  return (
    <Camera session={session} setup={setup} count={count} setCount={setCount} toast={toast} setToast={setToast}
      picker={picker} setPicker={setPicker} retakeRef={retakeRef} pickerPanel={pickerPanel} />
  );
}
