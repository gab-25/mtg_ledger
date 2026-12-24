/** Flat search params: strings only, no JSON; commas stay literal (`?ids=5,7`). */

const skipped = (value: unknown) => value === undefined || value === null || value === "";

export function toParams(search: Record<string, unknown>): URLSearchParams {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(search)) {
    if (!skipped(value)) params.set(key, String(value));
  }
  return params;
}

export function parseSearch(searchStr: string): Record<string, string> {
  const result: Record<string, string> = {};
  for (const [key, value] of new URLSearchParams(searchStr)) result[key] = value;
  return result;
}

export function stringifySearch(search: Record<string, unknown>): string {
  const str = toParams(search).toString().replace(/%2C/gi, ",");
  return str ? `?${str}` : "";
}

/** Applies filter changes and drops `page` (a new filter starts from the first page). */
export function withFilter<T extends object>(changes: Partial<T>): (prev: T) => T {
  return (prev) => {
    const { page: _page, ...rest } = { ...prev, ...changes } as T & { page?: number };
    return rest as unknown as T;
  };
}

/**
 * A route's search middleware keeping only its schema's keys, in its order: TanStack's validation keeps the params it doesn't know
 * (`{ ...raw, ...validated }`), so without it `?zzz=1` stays in the URL and in every link built from it.
 */
export function onlySchemaKeys<T extends object>(schema: { shape: Record<string, unknown> }) {
  const keys = Object.keys(schema.shape);
  return ({ search, next }: { search: T; next: (search: T) => T }): T => {
    const result = next(search) as Record<string, unknown>;
    // In the schema's order, so every URL of a route has its params in the same one.
    return Object.fromEntries(keys.filter((key) => key in result).map((key) => [key, result[key]])) as T;
  };
}
