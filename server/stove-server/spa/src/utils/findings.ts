import type { Finding } from "../api/types";

interface Reading {
  title: string;
  /** Findings that ask the reader to check something before drawing a conclusion. */
  caution?: boolean;
}

/** Titles for the finding rules the server reports. An unknown rule keeps its evidence readable. */
const readings: Record<string, Reading> = {
  hotspot: { title: "Concentrated work" },
  surviving_allocation: { title: "Surviving allocations" },
  growth_holder: { title: "What keeps the growth alive" },
  recurring_growth_holder: { title: "What keeps the recurring growth alive" },
  limited_coverage: { title: "Limited coverage", caution: true },
  partial_capture: { title: "Partial capture", caution: true },
  growth_concentrated: { title: "Concentrated growth" },
  retention_unavailable: { title: "Retained objects not analyzed", caution: true },
  retention_failed: { title: "Retained-object analysis incomplete", caution: true },
  recurring_growth: { title: "Recurring growth" },
  outcome_correlated_growth: { title: "Larger growth in one outcome" },
  dominator_growth: { title: "Growing dominator" },
  mixed_workloads: { title: "Runs are not an identical workload", caution: true },
};

export function findingTitle(kind: string): string {
  return readings[kind]?.title ?? "Observation";
}

export function isCaution(kind: string): boolean {
  return readings[kind]?.caution === true;
}

export type { Finding };
