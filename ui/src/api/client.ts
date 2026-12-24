// fetch wrapper for cardledger_core's JSON API under /api/: same-origin session, Django CSRF, JSON errors.

const PREFIX = "/api/";

export class ApiError extends Error {
  status: number;
  code: string;
  helpUrl?: string;
  /** A validation error's messages by field (DRF's body, non_field_errors included). */
  fields?: Record<string, string[]>;

  constructor(message: string, status: number, code: string, helpUrl?: string, fields?: Record<string, string[]>) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.helpUrl = helpUrl;
    this.fields = fields;
  }
}

export function csrfToken(): string {
  const match = document.cookie.match(/(?:^|;\s*)csrftoken=([^;]+)/);
  return match ? decodeURIComponent(match[1]) : "";
}

/** Django sets the csrftoken cookie with index.html; without it (e.g. under the Vite dev server) ask for it once. */
async function ensureCsrfCookie() {
  if (!csrfToken()) await fetch(PREFIX + "auth/csrf/", { credentials: "same-origin" });
}

/** `game=<slug>` first, then the page's own query. */
export function gameQuery(game: string, params?: URLSearchParams): string {
  const query = new URLSearchParams({ game });
  params?.forEach((value, key) => query.append(key, value));
  return `?${query}`;
}

export async function request<T>(method: string, path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  const headers: Record<string, string> = { Accept: "application/json" };
  if (method !== "GET") {
    await ensureCsrfCookie();
    headers["X-CSRFToken"] = csrfToken();
  }
  let payload: BodyInit | undefined;
  if (body instanceof FormData) {
    payload = body;
  } else if (body !== undefined) {
    headers["Content-Type"] = "application/json";
    payload = JSON.stringify(body);
  }
  const resp = await fetch(PREFIX + path, { method, headers, body: payload, credentials: "same-origin", signal });
  if (resp.status === 204) return undefined as T;
  const data = await resp.json().catch(() => null);
  if (resp.ok) return data as T;
  return fail(resp, data);
}

type ErrorBody = Record<string, unknown> & { detail?: string; code?: string; help_url?: string };

/** The fields of a DRF validation error: {"field": ["message"], "non_field_errors": [...]}. */
function validationFields(data: ErrorBody): Record<string, string[]> {
  const fields: Record<string, string[]> = {};
  for (const [key, value] of Object.entries(data)) {
    if (Array.isArray(value)) fields[key] = value.filter((m): m is string => typeof m === "string");
  }
  return fields;
}

// cardledger_core answers errors in DRF's format: {"detail", "code", "help_url"?}, or field messages for validation.
function fail(resp: Response, data: ErrorBody | null): never {
  const fields = data && typeof data.detail !== "string" ? validationFields(data) : undefined;
  const validation = fields ? Object.values(fields).flat().join(" ") : "";
  const code = data?.code ?? (validation ? "invalid" : "server");
  if (resp.status === 409 && code === "closed") {
    window.location.assign("/");
  }
  const message = data?.detail || validation || `Something went wrong (${resp.status}) — try again`;
  throw new ApiError(message, resp.status, code, data?.help_url, validation ? fields : undefined);
}
