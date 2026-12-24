import { joinList, parseList, parseOrdering } from "./params";

describe("ordering", () => {
  it("parses the key and the direction", () => {
    expect(parseOrdering("price")).toEqual({ key: "price", desc: false });
    expect(parseOrdering("-price")).toEqual({ key: "price", desc: true });
    expect(parseOrdering(undefined)).toBeNull();
    expect(parseOrdering("-")).toBeNull();
  });
});

describe("lists", () => {
  it("splits and joins", () => {
    expect(parseList("a,,b")).toEqual(["a", "b"]);
    expect(parseList(undefined)).toEqual([]);
    expect(joinList(["a", "b"])).toBe("a,b");
    expect(joinList([])).toBeUndefined();
  });
});
