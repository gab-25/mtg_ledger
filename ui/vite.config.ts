/// <reference types="vitest/config" />
import tailwindcss from "@tailwindcss/vite";
import { tanstackRouter } from "@tanstack/router-plugin/vite";
import react from "@vitejs/plugin-react";
import { fileURLToPath } from "node:url";
import { defineConfig, loadEnv } from "vite";
import { PROXY_PATTERN } from "./proxy";
import pkg from "./package.json" with { type: "json" };

// The build is served by the app's own server (same origin as /api/). In development Vite serves every page and
// forwards /api, /media and /launch to the app's local server.
export default defineConfig(({ mode }) => {
  const env = { ...loadEnv(mode, process.cwd(), ""), ...process.env };
  return {
    base: "/",
    // The UI's own version, shown in the sidebar beside the API's.
    define: { __UI_VERSION__: JSON.stringify(pkg.version) },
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
