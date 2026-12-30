import { createFileRoute, Navigate } from "@tanstack/react-router";

export const Route = createFileRoute("/")({ component: HomeRedirect });

/** `/`: the Overview. */
function HomeRedirect() {
  return <Navigate replace to="/overview" />;
}
