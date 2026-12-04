import type { TestBrowserState } from "../api/test-queries";
import { LoadMoreButton } from "./LoadMoreButton";

export function TestListPagination({
  hasMore,
  loading,
  error,
  retry,
  loadMore,
}: Pick<TestBrowserState, "hasMore" | "loading" | "error" | "retry" | "loadMore">) {
  if (!hasMore && !error) return null;
  return (
    <>
      {error && <p role="alert">Could not load tests.</p>}
      <LoadMoreButton
        label={error ? "Retry tests" : "Load more tests"}
        loadingLabel="Loading tests…"
        busy={loading}
        onClick={error ? retry : loadMore}
      />
    </>
  );
}
