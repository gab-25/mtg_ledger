import { getMe } from "./account";
import { getCategories, searchCatalog } from "./catalog";
import { exportUrl, getCollection, importCsv } from "./collection";
import { getListings } from "./sale";

function stub() {
  const fetch = vi.fn().mockImplementation(() =>
    Promise.resolve(new Response("{}", { status: 200, headers: { "Content-Type": "application/json" } })));
  vi.stubGlobal("fetch", fetch);
  document.cookie = "csrftoken=tok";
  return fetch;
}
const urlOf = (fetch: ReturnType<typeof vi.fn>) => fetch.mock.calls.at(-1)![0];

describe("game API calls", () => {
  it("getCollection puts game first", async () => {
    const fetch = stub();
    await getCollection("pokemon", new URLSearchParams("q=pika"));
    expect(urlOf(fetch)).toBe("/api/collection/?game=pokemon&q=pika");
    await getCollection("pokemon", new URLSearchParams());
    expect(urlOf(fetch)).toBe("/api/collection/?game=pokemon");
  });
  it("exportUrl", () => {
    expect(exportUrl("pokemon")).toBe("/api/collection/export/?game=pokemon");
  });
  it("importCsv posts with the game", async () => {
    const fetch = stub();
    await importCsv("pokemon", null);
    expect(urlOf(fetch)).toBe("/api/collection/import/?game=pokemon");
    expect(fetch.mock.calls.at(-1)![1].method).toBe("POST");
  });
  it("searchCatalog and getCategories", async () => {
    const fetch = stub();
    await searchCatalog("pokemon", new URLSearchParams("q=a"));
    expect(urlOf(fetch)).toBe("/api/catalog/?game=pokemon&q=a");
    await getCategories("pokemon");
    expect(urlOf(fetch)).toBe("/api/catalog/categories/?game=pokemon");
  });
  it("getListings", async () => {
    const fetch = stub();
    await getListings("pokemon", new URLSearchParams());
    expect(urlOf(fetch)).toBe("/api/listings/?game=pokemon");
    await getListings("pokemon", new URLSearchParams("status=sold"));
    expect(urlOf(fetch)).toBe("/api/listings/?game=pokemon&status=sold");
  });
  it("getMe with and without a game", async () => {
    const fetch = stub();
    await getMe("pokemon");
    expect(urlOf(fetch)).toBe("/api/me/?game=pokemon");
    await getMe();
    expect(urlOf(fetch)).toBe("/api/me/");
  });
});
