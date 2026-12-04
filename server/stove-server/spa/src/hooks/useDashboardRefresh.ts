import { type Query, type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";

import { isRecord } from "../api/validation";

export const refreshSeconds = [0, 1, 2, 5, 10] as const;
type Seconds = (typeof refreshSeconds)[number];
export type RefreshScope = "discover" | "running" | "complete";
const preference = "stove-refresh-seconds";

function savedSeconds(): Seconds {
  try {
    const saved = localStorage.getItem(preference);
    return refreshSeconds.find((s) => String(s) === saved) ?? 5;
  } catch {
    return 5;
  }
}

async function readActive(client: QueryClient, queries: Query[]) {
  if (!queries.length) return;
  // An initial request may predate the run/test completion we just observed.
  const pending = queries.filter((q) => q.state.fetchStatus === "fetching");
  if (pending.length) await Promise.allSettled(pending.map((q) => q.promise));
  await client.refetchQueries(
    { type: "active", predicate: (q) => queries.includes(q) },
    { cancelRefetch: false },
  );
}

export function refreshCatalog(client: QueryClient) {
  return client.refetchQueries(
    { type: "active", predicate: (q) => q.meta?.refresh === "catalog" },
    { cancelRefetch: false },
  );
}

export function useDashboardRefresh(scope: RefreshScope) {
  const client = useQueryClient();
  const [seconds, setSeconds] = useState(savedSeconds);
  const [refreshing, setRefreshing] = useState(false);
  const busy = useRef(false);
  const refresh = useCallback(
    async (manual: boolean) => {
      if (busy.current || (!manual && document.visibilityState === "hidden")) return;
      busy.current = true;
      setRefreshing(true);
      try {
        // Capture the current view before status changes so finished tests get their final evidence.
        const active = client.getQueryCache().findAll({ type: "active" });
        const run = active.filter((q) => q.meta?.refresh === "run");
        const tests = active.filter(
          (q) =>
            q.meta?.refresh === "tests" ||
            (q.meta?.refresh === "test" &&
              (manual || !isRecord(q.state.data) || q.state.data.status === "RUNNING")),
        );
        const evidence = active.filter(
          (q) => q.meta?.refresh === "evidence" || (manual && q.meta?.refresh === "manual"),
        );
        const onFinish = active.filter((q) => q.meta?.refresh === "onFinish");
        if (scope === "discover") await refreshCatalog(client);
        await readActive(client, run);
        await readActive(client, tests);
        const finished = run.some(
          (q) => isRecord(q.state.data) && q.state.data.status !== "RUNNING",
        );
        await readActive(client, manual || finished ? [...evidence, ...onFinish] : evidence);
      } finally {
        busy.current = false;
        setRefreshing(false);
      }
    },
    [client, scope],
  );

  useEffect(() => {
    if (!seconds || scope === "complete") return;
    const timer = window.setInterval(() => void refresh(false), seconds * 1000);
    return () => window.clearInterval(timer);
  }, [seconds, scope, refresh]);

  return {
    seconds,
    refreshing,
    refreshNow: () => void refresh(true),
    setSeconds(value: Seconds) {
      setSeconds(value);
      try {
        localStorage.setItem(preference, String(value));
      } catch {
        /* Optional preference. */
      }
    },
  };
}
