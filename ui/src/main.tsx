import { QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { makeQueryClient } from "./queryClient";
import { installStaleChunkReload } from "./reloadOnStaleChunk";
import { createAppRouter } from "./router";
import { initTheme } from "./theme";
import "./styles/globals.css";

initTheme();
installStaleChunkReload();
const queryClient = makeQueryClient();
const router = createAppRouter();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  </StrictMode>,
);
