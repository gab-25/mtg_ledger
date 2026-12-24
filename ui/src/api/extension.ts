// /api/extension/ (session side): pairing the CardLedger browser extension and its tokens.
import { request } from "./client";

/** A one-time code to type in the extension; it expires after a few minutes. */
export type Pairing = { code: string; expires_at: string };

/** A paired extension (one per browser/device); the raw token is only ever shown to the extension. */
export type ExtensionToken = {
  id: number;
  name: string;
  created_at: string;
  last_used_at: string | null;
  revoked: boolean;
};

export const pairExtension = () => request<Pairing>("POST", "extension/pair/");
/** The paired extensions, newest first (a bare list or a `{results}` page from the API: always a list here). */
export async function getExtensionTokens(): Promise<ExtensionToken[]> {
  const data = await request<ExtensionToken[] | { results: ExtensionToken[] }>("GET", "extension/tokens/");
  return Array.isArray(data) ? data : data.results;
}
export const revokeExtensionToken = (id: number) => request<void>("DELETE", `extension/tokens/${id}/`);
