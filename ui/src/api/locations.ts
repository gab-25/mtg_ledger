// /api/locations/: the storage locations of the stock (boxes, binders, shelves) and how full they are.
import type { Done } from "./account";
import { request } from "./client";

export type Location = {
  /** null for a code used by items that has no Location row yet (it can't be edited nor deleted). */
  id: number | null;
  code: string;
  /** Slots (copies) the location holds, null when not set. */
  capacity: number | null;
  /** Copies stored there (sum of the quantities of the items with this location). */
  used: number;
  /** capacity − used, null without a capacity. */
  free: number | null;
  note: string;
};

export type LocationFields = { code: string; capacity: number | null; note: string };

/** The locations, filtered and ordered by the page's column params (none: all of them by code). */
export function getLocations(params?: URLSearchParams) {
  const query = params?.toString();
  return request<{ results: Location[] }>("GET", `locations/${query ? `?${query}` : ""}`);
}
export const createLocation = (data: LocationFields) => request<Done & Partial<Location>>("POST", "locations/", data);
export const updateLocation = (pk: number, data: Partial<LocationFields>) =>
  request<Done & Partial<Location>>("PATCH", `locations/${pk}/`, data);
export const deleteLocation = (pk: number) => request<Done>("DELETE", `locations/${pk}/`);
/** The location with the most free slots that fits `copies`, null when none does. */
export const suggestLocation = (copies: number) =>
  request<{ code: string | null }>("GET", `locations/suggest/?${new URLSearchParams({ copies: String(copies) })}`);
