import { useNavigate, useRouter, useSearch } from "@tanstack/react-router";
import { useCommittedLocation } from "@/router/location";

export type DialogParam = "edit" | "sell" | "import" | "rule" | "purchase";

/** Where the dialog was opened from inside the app: closing it goes Back instead of adding an entry. */
export const DIALOG_STATE = { dialog: true } as const;

/** The dialogs that also open a form for a new item (`?rule=new`). */
type NewDialog = "rule" | "purchase";
export type DialogPk<N extends DialogParam> = N extends NewDialog ? number | "new" | null : number | null;

/** A pk in the query: a number from a route's schema, or digits on a route without one; "new" only where it is allowed. */
function pkOf(value: unknown, allowNew: boolean): number | "new" | null {
  if (allowNew && value === "new") return "new";
  if (typeof value === "number") return Number.isInteger(value) && value > 0 ? value : null;
  if (typeof value === "string" && /^\d+$/.test(value)) return Number(value);
  return null;
}

/**
 * A dialog kept in the page's query string (`?edit=<pk>`, `?sell=<pk>`): Back closes it, a reload reopens it.
 * Links that open it keep every other param (filters, page):
 * `<Link to="." search={dialog.open(pk)} state={DIALOG_STATE} resetScroll={false}>`.
 */
export function useDialogParam<N extends DialogParam>(name: N) {
  const value = useSearch({ strict: false, select: (search) => (search as Record<string, unknown>)[name] });
  const pk = pkOf(value, name === "rule" || name === "purchase") as DialogPk<N>;
  // The page on screen was opened as a dialog from the app (not pending: a navigation may be under way).
  const opened = useCommittedLocation((l) => l.state.dialog === true);
  const router = useRouter();
  const navigate = useNavigate();

  return {
    pk,
    /** The search that opens the dialog of `itemPk` over the current one. */
    open(itemPk: Exclude<DialogPk<N>, null>) {
      return <T extends object>(prev: T): T => ({ ...prev, [name]: itemPk });
    },
    close() {
      if (opened) router.history.back();
      else {
        void navigate({ to: ".", search: (prev) => ({ ...prev, [name]: undefined }), replace: true, resetScroll: false });
      }
    },
  };
}
