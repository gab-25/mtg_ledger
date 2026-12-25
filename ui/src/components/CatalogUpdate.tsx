import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import { Button } from "@/components/ui/button";
import { getCatalogUpdate, startCatalogUpdate, type JobStatus } from "../api/catalogUpdate";
import { dateLong } from "../format";
import { useNotify, type Msg } from "../notifications";

const MB = 1_000_000;
const mb = (bytes: number) => Math.round(bytes / MB);

/** What the button says while the job runs. */
export function progressLabel(s: JobStatus): string {
  switch (s.phase) {
    case "download":
      return s.total ? `Downloading cards… ${mb(s.done)} / ${mb(s.total)} MB` : `Downloading cards… ${mb(s.done)} MB`;
    case "cardtrader":
      return "Matching CardTrader…";
    case "import":
      return "Importing…";
    case "images":
      return s.total ? `Downloading card images… ${s.done} / ${s.total}` : "Downloading card images…";
    case "index":
      return s.total ? `Building the scan index… ${s.done} / ${s.total}` : "Building the scan index…";
    default:
      return "Updating catalog…";
  }
}

/** The finished job as notifications: its report lines, or its error. */
function outcome(s: JobStatus): Msg[] {
  if (s.state === "failed") return [{ level: "error", text: s.error ?? "The catalog update failed." }];
  return s.report.map((line) =>
    line.startsWith("WARNING:")
      ? { level: "warning", text: line.slice("WARNING:".length).trim() }
      : { level: "success", text: line },
  );
}

/** "Update catalog": starts the download/import job, shows its progress and, when it ends, its report. */
export default function CatalogUpdate() {
  const queryClient = useQueryClient();
  const notify = useNotify();
  const status = useQuery({
    queryKey: ["catalog-update"],
    queryFn: getCatalogUpdate,
    refetchInterval: (q) => (q.state.data?.state === "running" ? 1000 : false),
  });
  const start = useMutation({
    mutationFn: startCatalogUpdate,
    onSuccess: (s) => queryClient.setQueryData(["catalog-update"], s),
    onError: (err) => notify([{ level: "error", text: err.message }]),
  });

  // The end of a job this page saw running (not one already finished when the page opened).
  const wasRunning = useRef(false);
  // The catalog is complete once the import is over: images and index take hours, so it is refreshed then.
  const importShown = useRef(false);
  const state = status.data?.state;
  const phase = status.data?.phase;
  useEffect(() => {
    if (!status.data) return;
    if (state === "running") {
      wasRunning.current = true;
      if ((phase === "images" || phase === "index") && !importShown.current) {
        importShown.current = true;
        void queryClient.invalidateQueries({ queryKey: ["catalog"] });
      }
    } else if (wasRunning.current) {
      wasRunning.current = false;
      importShown.current = false;
      void queryClient.invalidateQueries({ queryKey: ["catalog"] });
      notify(outcome(status.data));
    }
  }, [state, phase, status.data, queryClient, notify]);

  const running = state === "running";
  const finished = status.data?.last_updated_at ?? null;
  return (
    <div className="flex items-center gap-3">
      {!running && finished && <span className="text-[12.5px] text-muted-foreground">Last updated {dateLong(finished)}</span>}
      <Button type="button" className="min-h-[38px] text-[13px]" disabled={running || start.isPending}
        onClick={() => start.mutate()}>
        {running && status.data ? progressLabel(status.data) : "Update catalog"}
      </Button>
    </div>
  );
}
