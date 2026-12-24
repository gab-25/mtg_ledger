// Cloudflare (in front of both markets) may answer a request with its "confirm you're human" check instead of the
// page: then the run stops (every later request would get the same), and the market tab is left in front for the
// user to complete the check.
//
// VERIFIED (2026-12-04, cardmarket.com): a challenged request answers 403, `cf-mitigated: challenge`, and the HTML of
// the check ("Just a moment..."). It happened to a bulk listing post after ~30 paced page reads in a minute; from then
// on every post of the session was challenged, while page reads still answered 200.

/** Did Cloudflare answer this request with its check? */
export function isCloudflareChallenge(resp: Response): boolean {
  return resp.headers.get("cf-mitigated")?.toLowerCase() === "challenge";
}

/** The run's error when the market's site is challenged ("confirm you're human": session.ts keeps the tab in front). */
export const challengedMessage = (site: string) =>
  `${site} asks you to confirm you're human: complete the check in the ${site} tab, then sync again.`;

/** Is this error the one of a challenged request (the run must stop, not go on with the next change)? */
export function isChallengedError(exc: unknown): boolean {
  return exc instanceof Error && /confirm you're human/.test(exc.message);
}
