import { addToCollection } from "./collection";
import { getQuote } from "./repricing";
import { addManual, confirmLine } from "./scan";

function stub() {
  const fetch = vi.fn().mockImplementation(() =>
    Promise.resolve(new Response("{}", { status: 200, headers: { "Content-Type": "application/json" } })));
  vi.stubGlobal("fetch", fetch);
  document.cookie = "csrftoken=tok";
  return fetch;
}
const urlOf = (fetch: ReturnType<typeof vi.fn>) => fetch.mock.calls.at(-1)![0];
const bodyOf = (fetch: ReturnType<typeof vi.fn>) => JSON.parse(fetch.mock.calls.at(-1)![1].body);

const ID = "pokemon:sv1/2:25★";

describe("printing ids in API calls", () => {
  it("getQuote sends printing through the query string", async () => {
    const fetch = stub();
    await getQuote({ printing: ID, condition: "EX", foil: true });
    expect(urlOf(fetch)).toBe("/api/repricing/quote/?printing=pokemon%3Asv1%2F2%3A25%E2%98%85&condition=EX&foil=1");
  });
  it("addToCollection posts printing", async () => {
    const fetch = stub();
    await addToCollection({ printing: ID, quantity: "1" });
    expect(bodyOf(fetch)).toEqual({ printing: ID, quantity: "1" });
  });
  it("scan manual and confirm send printing_id", async () => {
    const fetch = stub();
    await addManual("s1", ID, "EN", false);
    expect(urlOf(fetch)).toBe("/api/scan/sessions/s1/manual/");
    expect(bodyOf(fetch)).toEqual({ printing_id: ID, language: "EN", foil: false });
    await confirmLine("l1", { printingId: ID, language: "IT", condition: "EX", foil: true });
    expect(urlOf(fetch)).toBe("/api/scan/lines/l1/confirm/");
    expect(bodyOf(fetch)).toEqual({ printing_id: ID, language: "IT", condition: "EX", foil: true });
  });
});
