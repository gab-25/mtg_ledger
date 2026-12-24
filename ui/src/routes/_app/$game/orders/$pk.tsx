import { createFileRoute, notFound } from "@tanstack/react-router";
import OrderDetailPage from "@/pages/OrderDetailPage";
import NotFoundPage from "@/pages/NotFoundPage";

export const Route = createFileRoute("/_app/$game/orders/$pk")({
  // The order's pk is a number: anything else is no order. Not found shows here, inside the layout.
  params: {
    parse: ({ pk }: { pk: string }) => {
      if (!/^\d+$/.test(pk) || Number(pk) < 1) throw notFound();
      return { pk: Number(pk) };
    },
    stringify: ({ pk }: { pk: number }) => ({ pk: String(pk) }),
  },
  notFoundComponent: () => <NotFoundPage />,
  component: OrderDetailPage,
});
