import { Button } from "@/components/ui/button";
import { PlainLink } from "@/router/PlainLink";

/**
 * The pager of the paginated tables: Previous, "n / N", Next (hidden with a single page). Its links are the page on
 * screen with another `page` (the route's search middlewares keep the URL canonical); `search` gives the whole query
 * of a page where it isn't the current one with another number.
 */
export default function Pager({ page, numPages, search }: { page: number; numPages: number; search?: (page: number) => Record<string, unknown> }) {
  if (numPages <= 1) return null;
  const to = (n: number) => (prev: Record<string, unknown>) => (search ? search(n) : { ...prev, page: n });
  return (
    <nav className="flex gap-2" aria-label="Pagination">
      {page > 1 && (
        <Button asChild size="sm">
          <PlainLink to="." search={to(page - 1)}>Previous</PlainLink>
        </Button>
      )}
      <Button asChild size="sm" variant="ghost">
        <span aria-current="page">
          {page} / {numPages}
        </span>
      </Button>
      {page < numPages && (
        <Button asChild size="sm">
          <PlainLink to="." search={to(page + 1)}>Next</PlainLink>
        </Button>
      )}
    </nav>
  );
}
