import { useQuery } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { Navigate } from "@tanstack/react-router";
import { fieldErrors, useAction } from "../actions";
import type { Msg } from "../api/types";
import { exportUrl, getImportColumns, importCsv } from "../api/collection";
import { Errors } from "../components/Field";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { CODE, EMPTY, HINT, NOTE } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { useGame } from "../game";
import { useDialogParam } from "../hooks/useDialogParam";
import { intcomma, pluralize } from "../format";
import { failureOf } from "./ListingDialog";
import { DIALOG_FOOT } from "./RepriceDialog";

/** The old page `/<game>/cards/import`: the import is now a dialog over the inventory. */
export default function ImportPage() {
  const game = useGame();
  return <Navigate to="/$game/inventory" params={{ game }} search={{ import: 1 }} replace />;
}

/** The dialog's query param: `?import=1` (useDialogParam takes any name whose value is a number). */
export const IMPORT_PARAM = "import" as const;

/** How the import's columns read in the mapping (the server matches the header names case-insensitively). */
const FIELD_LABELS: Record<string, string> = {
  name: "Card name", set: "Set", condition: "Condition", language: "Language", foil: "Foil", quantity: "Quantity",
  number: "Collector #", variant: "Variant", cost: "Cost", location: "Location",
};
const REQUIRED = ["set"];

/** The rows of a CSV text (RFC 4180: quoted fields may hold commas, quotes as "" and line breaks). */
export function parseCsv(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = "";
  let quoted = false;
  const src = text.replace(/^﻿/, "");
  for (let i = 0; i < src.length; i++) {
    const c = src[i];
    if (quoted) {
      if (c === '"' && src[i + 1] === '"') { field += '"'; i++; }
      else if (c === '"') quoted = false;
      else field += c;
    } else if (c === '"') quoted = true;
    else if (c === ",") { row.push(field); field = ""; }
    else if (c === "\n" || c === "\r") {
      if (c === "\r" && src[i + 1] === "\n") i++;
      row.push(field); rows.push(row); row = []; field = "";
    } else field += c;
  }
  if (field !== "" || row.length) { row.push(field); rows.push(row); }
  return rows;
}

export type Preview = {
  /** The header's columns, each with the import field it feeds ("" = ignored) and the first row's value. */
  columns: { name: string; field: string; sample: string }[];
  /** Rows with a set and a number or a name (the server skips the others). */
  rows: number;
  /** Required fields with no column. */
  missing: string[];
};

/** What the server will read from the file: the header matched to its columns, the rows it will import. */
export function previewCsv(text: string, accepted: string[]): Preview {
  const [header = [], ...data] = parseCsv(text);
  const keys = header.map((h) => h.trim().toLowerCase());
  const columns = header.map((name, i) => ({
    name: name.trim(), field: accepted.includes(keys[i]) ? keys[i] : "", sample: (data[0]?.[i] ?? "").trim(),
  }));
  const cell = (r: string[], key: string) => {
    const at = keys.indexOf(key);
    return at < 0 ? "" : (r[at] ?? "").trim();
  };
  const rows = data.filter((r) => cell(r, "set") !== "" && (cell(r, "number") !== "" || cell(r, "name") !== "")).length;
  return { columns, rows, missing: REQUIRED.filter((f) => !keys.includes(f)) };
}

const readText = (file: File) =>
  typeof file.text === "function"
    ? file.text()
    : new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result));
      reader.onerror = () => reject(reader.error);
      reader.readAsText(file);
    });

/** `?import=1` (ModalImportCsv): choose a CSV, check how its columns are read, import it. */
export function ImportDialog() {
  const { pk, close } = useDialogParam(IMPORT_PARAM);
  return (
    <Dialog open={pk !== null} onOpenChange={(open) => !open && close()}>
      {pk !== null && (
        <DialogContent title="Import stock from CSV" className="w-[min(760px,calc(100vw-48px))]">
          <ImportSteps close={close} />
        </DialogContent>
      )}
    </Dialog>
  );
}

type Step = 1 | 2 | 3;
const STEPS: [Step, string][] = [[1, "File"], [2, "Match columns"], [3, "Import"]];

function Steps({ current }: { current: Step }) {
  return (
    <ol aria-label="Steps" className="m-0 flex list-none flex-wrap gap-2 p-0 text-[12.5px]">
      {STEPS.map(([n, label]) => (
        <li key={n} aria-current={n === current ? "step" : undefined} data-state={n < current ? "done" : n === current ? "current" : undefined}
          className={cn(
            "rounded-full px-3 py-1.5",
            n === current ? "bg-foreground font-semibold text-background" : n < current ? "bg-ok-bg text-ok" : "bg-muted text-muted-foreground",
          )}>
          {n} · {label}
        </li>
      ))}
    </ol>
  );
}

function ImportSteps({ close }: { close: () => void }) {
  const game = useGame();
  const columns = useQuery({ queryKey: ["import-columns"], queryFn: getImportColumns });
  const [file, setFile] = useState<File | null>(null);
  const [preview, setPreview] = useState<Preview | null>(null);
  const [readError, setReadError] = useState("");
  const [done, setDone] = useState<Msg[] | null>(null);
  const upload = useAction(() => importCsv(game, file), { navigates: true });
  const step: Step = done ? 3 : preview ? 2 : 1;

  if (!columns.data) {
    return <p className={cn(EMPTY, "py-6")}>{columns.error ? columns.error.message : "Loading…"}</p>;
  }
  const accepted = columns.data.columns;

  async function next(e: FormEvent) {
    e.preventDefault();
    if (!file) return;
    try {
      setPreview(previewCsv(await readText(file), accepted));
      setReadError("");
    } catch {
      setReadError("The file could not be read.");
    }
  }

  function back() {
    setPreview(null);
    upload.reset();
  }

  function run() {
    upload.mutate(undefined, { onSuccess: (result) => setDone(result.messages) });
  }

  const cols = (
    <>
      {accepted.map((c, i) => (
        <span key={c}><code className={CODE}>{c}</code>{i < accepted.length - 1 && ", "}</span>
      ))}
    </>
  );

  return (
    <div className="flex flex-col gap-4">
      <Steps current={step} />

      {step === 1 && (
        <form className="flex flex-col gap-4" onSubmit={next}>
          <p className={cn(HINT, "m-0")}>
            Columns: {cols}. Only <code className={CODE}>set</code> is required.
            Rows matching a card, condition, language and foil you have update its quantity; the others are added. The
            same format is produced by <a href={exportUrl(game)}>Export CSV</a>.
          </p>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="id_file">CSV file</Label>
            <Input type="file" name="file" id="id_file" accept=".csv,text/csv" required
              onChange={(e) => { setFile(e.target.files?.[0] ?? null); setReadError(""); }} />
            <Errors errors={readError ? [readError] : undefined} />
          </div>
          <div className={DIALOG_FOOT}>
            <span className="flex-1 text-[12.5px] text-muted-foreground">Step 1 of 3</span>
            <Button type="button" onClick={close}>Cancel</Button>
            <Button type="submit" variant="primary" disabled={!file}>Match columns</Button>
          </div>
        </form>
      )}

      {step === 2 && preview && file && (
        <>
          <div className="flex items-center gap-3 rounded-lg border border-line px-3.5 py-3">
            <span aria-hidden="true" className="flex size-9 flex-none items-center justify-center rounded-lg bg-ok-bg font-mono text-[11px] font-semibold text-ok">CSV</span>
            <span className="flex min-w-0 flex-1 flex-col">
              <span className="truncate text-sm font-medium">{file.name}</span>
              <span className="text-[12.5px] text-muted-foreground">
                {intcomma(preview.rows)} {pluralize(preview.rows, "row", "rows")} · {fileSize(file.size)}
              </span>
            </span>
            <Button type="button" variant="ghost" size="sm" className="text-brand" onClick={back}>Replace file</Button>
          </div>
          <div className="overflow-hidden rounded-lg border border-line">
            <Table framed={false} aria-label="Columns" className="text-[13px]">
              <TableHeader>
                <TableRow>
                  <TableHead scope="col">Column in your file</TableHead>
                  <TableHead scope="col">CardLedger field</TableHead>
                  <TableHead scope="col">Sample</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {preview.columns.map((c, i) => (
                  <TableRow key={`${i}-${c.name}`}>
                    <TableCell className="font-mono">{c.name || "—"}</TableCell>
                    <TableCell data-state={c.field ? "matched" : "ignored"} className={c.field ? "font-medium" : "text-muted-foreground"}>
                      {c.field ? FIELD_LABELS[c.field] ?? c.field : "Ignored"}
                    </TableCell>
                    <TableCell className="text-muted-foreground">{c.sample}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </div>
          {preview.missing.length > 0 && (
            <p role="alert" className={cn(NOTE, "m-0")}>
              <b>Missing required {pluralize(preview.missing.length, "column", "columns")}:</b>{" "}
              {preview.missing.join(", ")}. Rename the header in your file and choose it again.
            </p>
          )}
          <Errors errors={failureOf(upload.error) ?? fieldErrors(upload.error, "file")} />
          <div className={DIALOG_FOOT}>
            <span className="flex-1 text-[12.5px] text-muted-foreground">
              Step 2 of 3 · {intcomma(preview.rows)} {pluralize(preview.rows, "row", "rows")} ready
            </span>
            <Button type="button" onClick={back}>Back</Button>
            <Button type="button" variant="primary" disabled={upload.isPending || preview.missing.length > 0 || preview.rows === 0} onClick={run}>
              Import {intcomma(preview.rows)} {pluralize(preview.rows, "row", "rows")}
            </Button>
          </div>
        </>
      )}

      {step === 3 && done && (
        <>
          {done.some((m) => m.level !== "warning") && (
            <div role="status" className="flex flex-col gap-1 rounded-lg bg-ok-bg px-3.5 py-3 text-sm text-ok">
              {done.filter((m) => m.level !== "warning").map((m) => <span key={m.text}>{m.text}</span>)}
            </div>
          )}
          {done.some((m) => m.level === "warning") && (
            <div role="alert" className={cn(NOTE, "flex flex-col gap-1")}>
              {done.filter((m) => m.level === "warning").map((m) => <span key={m.text}>{m.text}</span>)}
            </div>
          )}
          <div className={DIALOG_FOOT}>
            <span className="flex-1 text-[12.5px] text-muted-foreground">Step 3 of 3</span>
            <Button type="button" variant="primary" onClick={close}>Done</Button>
          </div>
        </>
      )}
    </div>
  );
}

function fileSize(bytes: number) {
  return bytes < 1024 ? `${bytes} B` : `${intcomma(Math.round(bytes / 1024))} KB`;
}
