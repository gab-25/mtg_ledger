import { useQuery } from "@tanstack/react-query";
import { getMe } from "../api/account";

/** The user, with the sidebar's counters, on every page. */
export function useMe() {
  return useQuery({ queryKey: ["me"], queryFn: () => getMe() });
}
