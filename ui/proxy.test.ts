import { describe, expect, it } from "vitest";
import { PROXY_PATTERN } from "./proxy";

describe("PROXY_PATTERN", () => {
  const re = new RegExp(PROXY_PATTERN);
  it.each(["/launch?ticket=abc", "/launch", "/api/me/", "/api", "/media/purchases/a.pdf"])("proxies %s", (url) => {
    expect(re.test(url)).toBe(true);
  });
  it.each(["/launcher", "/catalog"])("serves %s from Vite", (url) => {
    expect(re.test(url)).toBe(false);
  });
});
