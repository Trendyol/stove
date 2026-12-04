import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";

import { type RefreshScope, type RefreshTrigger, refreshDashboard } from "../api/dashboard-refresh";

export const refreshSeconds = [0, 1, 2, 5, 10] as const;
type Seconds = (typeof refreshSeconds)[number];
const preference = "stove-refresh-seconds";

function savedSeconds(): Seconds {
  try {
    const saved = localStorage.getItem(preference);
    return refreshSeconds.find((s) => String(s) === saved) ?? 5;
  } catch {
    return 5;
  }
}

export function useDashboardRefresh(scope: RefreshScope) {
  const client = useQueryClient();
  const [seconds, setSeconds] = useState(savedSeconds);
  const [refreshing, setRefreshing] = useState(false);
  const busy = useRef(false);
  const refresh = useCallback(
    async (trigger: RefreshTrigger) => {
      if (busy.current || (trigger === "scheduled" && document.visibilityState === "hidden"))
        return;
      busy.current = true;
      setRefreshing(true);
      try {
        await refreshDashboard(client, scope, trigger);
      } finally {
        busy.current = false;
        setRefreshing(false);
      }
    },
    [client, scope],
  );

  useEffect(() => {
    if (!seconds) return;
    const timer = window.setInterval(() => void refresh("scheduled"), seconds * 1000);
    return () => window.clearInterval(timer);
  }, [seconds, refresh]);

  return {
    seconds,
    refreshing,
    refreshNow: () => void refresh("manual"),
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
