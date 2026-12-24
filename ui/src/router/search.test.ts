import { parseSearch, stringifySearch, toParams, withFilter } from "@/router/search";

describe("search serialization", () => {
  it("parses with or without ?", () => {
    expect(parseSearch("?view=stale&q=bolt")).toEqual({ view: "stale", q: "bolt" });
    expect(parseSearch("")).toEqual({});
    expect(parseSearch("location=12")).toEqual({ location: "12" });
  });

  it("last repeated key wins", () => {
    expect(parseSearch("?a=1&a=2")).toEqual({ a: "2" });
  });

  it("encodes special characters", () => {
    expect(stringifySearch({ q: "a&b c+d", page: 2 })).toBe("?q=a%26b+c%2Bd&page=2");
  });

  it("keeps commas literal", () => {
    expect(stringifySearch({ ids: "5,7" })).toBe("?ids=5,7");
  });

  it("skips empty values", () => {
    expect(stringifySearch({ a: undefined, b: null, c: "" })).toBe("");
  });

  it("round-trips", () => {
    const x = { q: "a&b c+d", set: "2XM" };
    expect(parseSearch(stringifySearch(x))).toEqual(x);
  });

  it("toParams skips empty values", () => {
    expect(toParams({ q: "x", lot: undefined }).toString()).toBe("q=x");
  });

  it("withFilter drops page", () => {
    expect(withFilter<{ view?: string; page?: number; q?: string }>({ view: "stale" })({ view: "all", page: 3, q: "x" })).toEqual({
      view: "stale",
      q: "x",
    });
  });
});
