import type { TestBrowserState } from "../api/test-queries";

export function TestListPagination({
  hasMore,
  hasPrevious,
  loading,
  error,
  retry,
  nextPage,
  previousPage,
}: Pick<
  TestBrowserState,
  "hasMore" | "hasPrevious" | "loading" | "error" | "retry" | "nextPage" | "previousPage"
>) {
  if (!hasMore && !hasPrevious && !error) return null;
  return (
    <nav aria-label="Test pages">
      {error && (
        <p role="alert">
          Could not load tests.{" "}
          <button type="button" onClick={retry}>
            Retry tests
          </button>
        </p>
      )}
      {hasPrevious && (
        <button
          type="button"
          className="stove-load-more stove-focus-ring"
          disabled={loading}
          onClick={previousPage}
        >
          Previous tests
        </button>
      )}
      {hasMore && (
        <button
          type="button"
          className="stove-load-more stove-focus-ring"
          disabled={loading}
          onClick={nextPage}
        >
          Next tests
        </button>
      )}
    </nav>
  );
}
