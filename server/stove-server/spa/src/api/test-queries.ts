import type { TestSummary } from "./types";

export interface TestListFilter {
  outcome?: "all" | "pass" | "fail";
  search?: string;
}
export interface TestListRequest extends TestListFilter {
  cursor?: string;
  limit?: number;
}

export interface TestBrowserState {
  outcome: "all" | "pass" | "fail";
  search: string;
  onOutcomeChange: (outcome: "all" | "pass" | "fail") => void;
  onSearchChange: (search: string) => void;
  hasMore: boolean;
  loading: boolean;
  error: Error | null;
  hasPrevious: boolean;
  nextPage: () => void;
  previousPage: () => void;
  retry: () => void;
  total: number;
  summary: TestSummary | undefined;
}
