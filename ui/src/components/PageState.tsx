import { Alert } from "@/components/ui/alert";
import { ApiError } from "../api/client";
import NotFoundPage from "../pages/NotFoundPage";

/** What a page shows while its data loads or when loading failed. */
export default function PageState({ error, empty }: { error?: Error | null; empty?: string }) {
  if (empty && !error) return <p className="m-0 text-[13px] text-muted-foreground">{empty}</p>;
  if (!error) return null; // loading: the page appears when its data is there, as a server-rendered page did
  if (error instanceof ApiError && error.status === 404) return <NotFoundPage />;
  return (
    <Alert variant="error">{error.message}</Alert>
  );
}
