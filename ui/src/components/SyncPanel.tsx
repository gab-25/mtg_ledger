import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Alert } from "@/components/ui/alert";
import { getSyncRun, startSyncRun, type RunSummary, type SyncPhase, type SyncStatus } from "../api/syncRun";
import { dateTime, pluralize } from "../format";
import { useNotify } from "../notifications";

const PHASE: Record<SyncPhase, string> = {
  prices: "Reading market prices…",
  plan: "Planning the changes…",
  apply: "Applying the changes…",
  report: "Saving the report…",
};

const plural = (n: number, word: string) => `${n} ${word}${pluralize(n)}`;

/** What the sync waits for, shown while it is stopped on the user. */
export const NEEDS_USER_TEXT = "Fix the CardTrader token in Settings, then press Sync again.";

/** What the run read, one fact each. */
export function readLines(run: RunSummary): string[] {
  return [
    run.prices
      ? `Market prices: ${run.prices.read} read, ${run.prices.saved} saved, ${run.prices.repriced} repriced` +
        (run.prices.unresolved ? `, ${run.prices.unresolved} not found (see Listings)` : "")
      : null,
    run.lookups && (run.lookups.found || run.lookups.missing)
      ? `Product ids: ${run.lookups.known} known, ${run.lookups.found} looked up` +
        (run.lookups.missing ? `, ${run.lookups.missing} not found` : "")
      : null,
    run.stock !== null ? `${plural(run.stock, "listing")} read` : null,
    run.orders !== null ? `${plural(run.orders, "order")} read` : null,
    run.response?.orders_new ? `${plural(run.response.orders_new, "new order")} in Ledger` : null,
    run.response?.conflicts ? plural(run.response.conflicts, "conflict") : null,
  ].filter((l): l is string => l !== null);
}

function Summary({ run, hideError = false }: { run: RunSummary; hideError?: boolean }) {
  const problems = [hideError ? null : run.error, run.reportError ? `Report not delivered: ${run.reportError}` : null].filter((l): l is string => Boolean(l));
  return (
    <div className="flex flex-col gap-2" data-slot="sync-summary">
      <div className="flex flex-wrap items-center gap-2 text-[13px]">
        <Badge variant={run.ok ? "ok" : "danger"}>{run.ok ? "Last sync OK" : "Last sync failed"}</Badge>
        <span className="text-muted-foreground">
          {run.published}/{run.changes} changes applied · {dateTime(run.finished_at)}
          {run.handle ? ` · ${run.handle}` : ""}
        </span>
      </div>
      {readLines(run).length > 0 && (
        <ul className="m-0 flex list-none flex-col gap-0.5 p-0 text-[13px] text-muted-foreground">
          {readLines(run).map((l) => <li key={l}>{l}</li>)}
        </ul>
      )}
      {(problems.length > 0 || run.failures.length > 0) && (
        <Alert variant="error">
          {problems.map((p) => <p key={p} className="m-0">{p}</p>)}
          {run.failures.length > 0 && (
            <ul className="m-0 pl-4">
              {run.failures.map((f) => <li key={f.listing_id}>Listing {f.listing_id}: {f.error ?? "failed"}</li>)}
            </ul>
          )}
        </Alert>
      )}
    </div>
  );
}

function Body({ status }: { status: SyncStatus }) {
  if (status.state === "running") {
    return (
      <p className="m-0 text-[13px] text-muted-foreground" role="status">
        {status.needs_user ? NEEDS_USER_TEXT : status.phase ? PHASE[status.phase] : "Syncing…"}
      </p>
    );
  }
  if (status.state === "failed") {
    const text = status.error ?? status.summary?.error ?? "The sync failed.";
    return (
      <div className="flex flex-col gap-3">
        <Alert variant="error">{status.needs_user ? `${text} ${NEEDS_USER_TEXT}` : text}</Alert>
        {status.summary && <Summary run={status.summary} hideError />}
      </div>
    );
  }
  if (status.summary) return <Summary run={status.summary} />;
  return <p className="m-0 text-[13px] text-muted-foreground">No sync yet since the app started.</p>;
}

/** The Sync button and its job: phase while it runs, the run's summary when it ends. */
export default function SyncPanel() {
  const queryClient = useQueryClient();
  const notify = useNotify();
  const run = useQuery({
    queryKey: ["sync-run"],
    queryFn: getSyncRun,
    refetchInterval: (q) => (q.state.data?.state === "running" ? 1000 : false),
  });
  const start = useMutation({
    mutationFn: startSyncRun,
    onSuccess: (data) => queryClient.setQueryData(["sync-run"], data),
    onError: (err) => notify([{ level: "error", text: err.message }]),
  });

  const status = run.data;
  const state = status?.state;
  // The end of a job this page saw running (not one already finished when the page opened).
  const wasRunning = useRef(false);
  useEffect(() => {
    if (state === "running") {
      wasRunning.current = true;
    } else if (wasRunning.current) {
      wasRunning.current = false;
      for (const key of ["sync", "me", "listings", "listing", "collection", "item", "overview", "counts"])
        void queryClient.invalidateQueries({ queryKey: [key] });
    }
  }, [state, queryClient]);

  const running = state === "running";
  return (
    <div className="flex flex-col gap-3" data-slot="sync-panel">
      <div className="flex flex-wrap items-center gap-2.5">
        <Button type="button" variant="primary" disabled={running || start.isPending} onClick={() => start.mutate()}>
          {running ? "Syncing…" : "Sync"}
        </Button>
      </div>
      {run.error && !status && <Alert variant="error">{run.error.message}</Alert>}
      {status && <Body status={status} />}
      {status?.started_at && running && (
        <span className="text-xs text-muted-foreground">Started {dateTime(status.started_at)}</span>
      )}
    </div>
  );
}
