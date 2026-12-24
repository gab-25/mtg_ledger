import type { Session } from "../api/types";

/** "DMR · NM": the session's expansion (or all of them) and its default condition. */
export function sessionLabel(session: Session) {
  return `${session.expansion ? session.expansion.code.toUpperCase() : "All expansions"} · ${session.default_condition}`;
}
