// Builds the page agents into dist/ as self-contained IIFEs that install window.__cardledgerAgent (Cardmarket) / window.__cardledgerCtAgent (CardTrader).
import { fileURLToPath } from "node:url";
import { build } from "vite";

const root = fileURLToPath(new URL("..", import.meta.url));
const src = `${root}src`;
const outDir = `${root}dist`;

const agents = {
  "cardmarket-agent": `${src}/markets/cardmarket/agent.ts`,
  "cardtrader-agent": `${src}/markets/cardtrader/agent.ts`,
};
let first = true;
for (const [name, entry] of Object.entries(agents)) {
  await build({
    configFile: false,
    logLevel: "warn",
    build: {
      outDir,
      emptyOutDir: first,
      target: "es2022",
      lib: { entry, name: name.replace(/-/g, "_"), formats: ["iife"], fileName: () => `${name}.js` },
    },
  });
  first = false;
}
console.log("Built market agents into dist/");
