import { createFileRoute } from "@tanstack/react-router";
import Layout from "@/layout/Layout";
import NotFoundPage from "@/pages/NotFoundPage";

/** One layout for every page with the sidebar: moving between them never remounts it. */
export const Route = createFileRoute("/_app")({
  component: Layout,
  notFoundComponent: () => <NotFoundPage />,
});
