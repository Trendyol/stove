import { useQuery } from "@tanstack/react-query";
import type { DashboardQuery } from "../api/dashboard-queries";

const EMPTY_LIST: never[] = [];

interface DashboardListQueryOptions<T> {
  query: DashboardQuery<T>;
  running: boolean;
}

export type DashboardListQuery<T> =
  | { kind: "loading"; data: T[] }
  | { kind: "error"; data: T[]; error: Error; retry: () => void }
  | { kind: "ready"; data: T[] };

export function useDashboardListQuery<T>({
  query: descriptor,
  running,
}: DashboardListQueryOptions<T>): DashboardListQuery<T> {
  // Snapshot lists contain full state bodies. Read them on open, manual refresh and run completion.
  const refresh = running && descriptor.queryKey[0] !== "snapshots" ? "evidence" : "onFinish";
  const query = useQuery<T[], Error>({ ...descriptor, meta: { refresh } });

  const data = query.data ?? EMPTY_LIST;
  if (query.isPending) return { kind: "loading", data };
  if (query.isError)
    return { kind: "error", data, error: query.error, retry: () => void query.refetch() };
  return { kind: "ready", data };
}
