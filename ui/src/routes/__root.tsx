import { createRootRoute, Outlet } from "@tanstack/react-router";
import Layout from "@/layout/Layout";
import { NotificationsProvider } from "@/notifications";
import NotFoundPage from "@/pages/NotFoundPage";
import ScrollToTop from "@/ScrollToTop";

// Served by cardledger_core for every page URL; the app routes on the client. The pages with the sidebar are under
// the `_app` layout. Scan: /scan start, /scan/<uuid> camera, /scan/<uuid>/review review (no sidebar). The print views
// (/orders/print, /orders/pick-list) have no layout.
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
