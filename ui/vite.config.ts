/// <reference types="vitest/config" />
import tailwindcss from "@tailwindcss/vite";
import { tanstackRouter } from "@tanstack/router-plugin/vite";
import react from "@vitejs/plugin-react";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig, loadEnv } from "vite";
import { PROXY_PATTERN } from "./proxy";

// The app's single version lives in the Cargo workspace ([workspace.package]); the UI shows the same one.
function appVersion(): string {
  const cargo = readFileSync(new URL("../Cargo.toml", import.meta.url), "utf8");
  const version = /\[workspace\.package\][^[]*?^version\s*=\s*"([^"]+)"/m.exec(cargo)?.[1];
  if (!version) throw new Error("no [workspace.package] version in Cargo.toml");
  return version;
}

// The build is served by the app's own server (same origin as /api/). In development Vite serves every page and
// forwards /api, /media and /launch to the app's local server.
export default defineConfig(({ mode }) => {
  const env = { ...loadEnv(mode, process.cwd(), ""), ...process.env };
  return {
    base: "/",
    // The app's version, shown in the sidebar beside the API's.
    define: { __UI_VERSION__: JSON.stringify(appVersion()) },
    plugins: [tanstackRouter({ target: "react", autoCodeSplitting: !process.env.VITEST }), react(), tailwindcss()],
    resolve: { alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) } },
    server: {
      port: Number(env.VITE_PORT || 5173),
      strictPort: true,
      // The app's local server; every other URL is a page of this app.
      proxy: { [PROXY_PATTERN]: { target: "http://127.0.0.1:8765" } },
    },
    test: {
      environment: "jsdom",
      globals: true,
      setupFiles: ["src/test/setup.ts"],
      // Page tests type into whole forms; under a parallel run the 5 s default is too tight.
      testTimeout: 15000,
    },
  };
});
