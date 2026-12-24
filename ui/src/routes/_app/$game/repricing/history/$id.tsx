import { createFileRoute, notFound } from "@tanstack/react-router";
import NotFoundPage from "@/pages/NotFoundPage";
import { RepricingRunPage } from "@/pages/RepricingHistoryPage";
import { repricingRunSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/$game/repricing/history/$id")({
  // The run's id is a number: anything else is no run. Not found shows here, inside the layout.
  params: {
    parse: ({ id }: { id: string }) => {
      if (!/^\d+$/.test(id) || Number(id) < 1) throw notFound();
      return { id: Number(id) };
    },
    stringify: ({ id }: { id: number }) => ({ id: String(id) }),
  },
  notFoundComponent: () => <NotFoundPage />,
  validateSearch: repricingRunSearch,
  search: { middlewares: [onlySchemaKeys(repricingRunSearch)] },
  component: RepricingRunPage,
});
