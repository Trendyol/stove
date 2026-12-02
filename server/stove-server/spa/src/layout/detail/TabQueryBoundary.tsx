import type { ReactNode } from "react";
import { ErrorNotice } from "../../components/ErrorNotice";
import type { DashboardListQuery } from "../../hooks/useDashboardListQuery";

export function TabQueryBoundary({
  queries,
  loading,
  failure,
  children,
}: {
  queries: readonly DashboardListQuery<unknown>[];
  loading: string;
  failure: string;
  children: ReactNode;
}) {
  if (queries.some((query) => query.kind === "loading"))
    return <LoadingMessage>{loading}</LoadingMessage>;
  const error = queries.find((query) => query.kind === "error");
  if (!error) return children;
  return (
    <ErrorNotice
      className="m-4 rounded-xl border border-red-500/30 bg-red-500/10 p-4 text-sm text-[var(--stove-red)]"
      onRetry={error.retry}
    >
      {error.error.message || failure}
    </ErrorNotice>
  );
}

export function LoadingMessage({ children }: { children: ReactNode }) {
  return (
    <div role="status" className="stove-empty-state m-4">
      {children}
    </div>
  );
}
