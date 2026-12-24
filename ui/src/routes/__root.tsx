import { createRootRoute, Outlet } from "@tanstack/react-router";
import Layout from "@/layout/Layout";
import { NotificationsProvider } from "@/notifications";
import NotFoundPage from "@/pages/NotFoundPage";
import ScrollToTop from "@/ScrollToTop";

// Served by cardledger_core for every page URL; the app routes on the client. Every page is under the game chosen in
// the layout, /<game>/…, also the ones whose content is the same for every game (orders, shipments, repricing,
// purchases, locations, sync, account). Scan: /<game>/scan start, /<game>/scan/<uuid> camera,
// /<game>/scan/<uuid>/review review (no sidebar). Login and the print views have no game.
export const Route = createRootRoute({
  component: Root,
  notFoundComponent: () => (
    <Layout>
      <NotFoundPage />
    </Layout>
  ),
});

function Root() {
  return (
    <NotificationsProvider>
      <ScrollToTop />
      <Outlet />
    </NotificationsProvider>
  );
}
