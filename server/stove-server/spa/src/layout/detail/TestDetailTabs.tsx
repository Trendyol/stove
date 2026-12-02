import { lazy, Suspense, useEffect, useMemo } from "react";
import { type DashboardQuery, dashboardQueries } from "../../api/dashboard-queries";
import type { Entry } from "../../api/types";
import { EvidenceWorkbench } from "../../components/EvidenceWorkbench";
import { FocusedEvidenceView } from "../../components/FocusedEvidenceView";
import { MockJournal } from "../../components/MockJournal";
import { SnapshotCards } from "../../components/SnapshotCards";
import { SpanTree } from "../../components/SpanTree";
import { useFocusedEvidenceState } from "../../hooks/FocusedEvidenceProvider";
import { useDashboardListQuery } from "../../hooks/useDashboardListQuery";
import { useEvidenceNavigation } from "../../hooks/useEvidenceNavigation";
import { partitionSnapshotsByDetail } from "../../utils/snapshot-state";
import type { Tab } from "./TabBar";
import { LoadingMessage, TabQueryBoundary } from "./TabQueryBoundary";

const FlowTab = lazy(() =>
  import("../../components/FlowTab").then((module) => ({ default: module.FlowTab })),
);

export interface TabSummary {
  count: number;
  attention?: boolean;
}

interface TestDetailTabProps {
  tab: Tab;
  runId: string;
  testId: string;
  testRunning: boolean;
  liveConnected: boolean;
  onOpenTrace: (traceId: string) => void;
  traceId?: string;
  onClearTrace: () => void;
  onSummary: (tab: Tab, summary: TabSummary) => void;
}

interface TestQueryScope {
  runId: string;
  testId: string;
  liveConnected: boolean;
  pollWhileDisconnected: boolean;
}

export function TestDetailTab({
  tab,
  runId,
  testId,
  testRunning,
  liveConnected,
  onOpenTrace,
  traceId,
  onClearTrace,
  onSummary,
}: TestDetailTabProps) {
  const navigation = useEvidenceNavigation();
  const focus = useFocusedEvidenceState();
  const scope = {
    runId,
    testId,
    liveConnected,
    pollWhileDisconnected: testRunning,
  };

  if (navigation?.focus && focus && (!navigation.full || focus.error || focus.isPending))
    return <FocusedEvidenceView query={focus} runId={runId} testId={testId} />;

  switch (tab) {
    case "timeline":
      return (
        <EvidenceTab
          citedEntry={focus?.data?.target.kind === "entry" ? focus.data.target.value : undefined}
          scope={scope}
          onOpenTrace={onOpenTrace}
          onSummary={onSummary}
        />
      );
    case "mocks":
      return <MocksTab scope={scope} onOpenTrace={onOpenTrace} onSummary={onSummary} />;
    case "trace":
      return (
        <TraceTab
          key={traceId ?? "all"}
          scope={scope}
          traceId={traceId}
          onClearTrace={onClearTrace}
          onSummary={onSummary}
        />
      );
    case "snapshots":
      return <SnapshotsTab scope={scope} onSummary={onSummary} />;
    case "flow":
      return <FlowView scope={scope} onOpenTrace={onOpenTrace} />;
  }
}

function EvidenceTab({
  citedEntry,
  scope,
  onOpenTrace,
  onSummary,
}: {
  citedEntry?: Entry;
  scope: TestQueryScope;
  onOpenTrace: (traceId: string) => void;
  onSummary: TestDetailTabProps["onSummary"];
}) {
  const query = useTestTabQuery(scope, dashboardQueries.entries);
  const entries = query.data;
  useTabSummary("timeline", entries.length, false, onSummary);

  return (
    <TabQueryBoundary
      queries={[query]}
      loading="Loading evidence…"
      failure="Failed to load entries"
    >
      <EvidenceWorkbench
        key={scope.testId}
        entries={
          citedEntry && !entries.some((entry) => entry.id === citedEntry.id)
            ? [...entries, citedEntry].sort(
                (a, b) => a.timestamp.localeCompare(b.timestamp) || a.id - b.id,
              )
            : entries
        }
        onOpenTrace={onOpenTrace}
      />
    </TabQueryBoundary>
  );
}

function MocksTab({
  scope,
  onOpenTrace,
  onSummary,
}: {
  scope: TestQueryScope;
  onOpenTrace: (traceId: string) => void;
  onSummary: TestDetailTabProps["onSummary"];
}) {
  const interactions = useTestTabQuery(scope, dashboardQueries.testMockInteractions);
  const warnings = useTestTabQuery(scope, dashboardQueries.testMockWarnings);
  const ambientInteractions = useTestTabQuery(scope, dashboardQueries.ambientMockInteractions);
  const ambientWarnings = useTestTabQuery(scope, dashboardQueries.ambientMockWarnings);
  const queries = [interactions, warnings, ambientInteractions, ambientWarnings] as const;
  const count = queries.reduce((total, query) => total + query.data.length, 0);
  const warningCount = warnings.data.length + ambientWarnings.data.length;
  useTabSummary("mocks", count, warningCount > 0, onSummary);

  return (
    <TabQueryBoundary
      queries={queries}
      loading="Loading mock journal…"
      failure="Failed to load mock journal"
    >
      <MockJournal
        key={scope.testId}
        interactions={interactions.data}
        warnings={warnings.data}
        ambientInteractions={ambientInteractions.data}
        ambientWarnings={ambientWarnings.data}
        onOpenTrace={onOpenTrace}
      />
    </TabQueryBoundary>
  );
}

function TraceTab({
  scope,
  traceId,
  onClearTrace,
  onSummary,
}: {
  scope: TestQueryScope;
  traceId?: string;
  onClearTrace: () => void;
  onSummary: TestDetailTabProps["onSummary"];
}) {
  const query = useTestTabQuery(scope, dashboardQueries.spans);
  const spans = query.data;
  useTabSummary("trace", spans.length, false, onSummary);
  return (
    <TabQueryBoundary queries={[query]} loading="Loading traces…" failure="Failed to load traces">
      {traceId && (
        <div className="evidence-scope-note" role="status">
          Related trace · <code>{traceId}</code>{" "}
          <button type="button" onClick={onClearTrace}>
            Show all traces
          </button>
        </div>
      )}
      {traceId && !spans.some((span) => span.trace_id === traceId) ? (
        <div className="stove-empty-state m-4" role="status">
          No spans were recorded for this trace.
        </div>
      ) : (
        <SpanTree
          spans={traceId ? spans.filter((span) => span.trace_id === traceId) : spans}
          traceId={traceId}
        />
      )}
    </TabQueryBoundary>
  );
}

function SnapshotsTab({
  scope,
  onSummary,
}: {
  scope: TestQueryScope;
  onSummary: TestDetailTabProps["onSummary"];
}) {
  const query = useTestTabQuery(scope, dashboardQueries.snapshots);
  const { detailedSnapshots, hiddenCount } = useMemo(
    () => partitionSnapshotsByDetail(query.data),
    [query.data],
  );
  useTabSummary("snapshots", detailedSnapshots.length, false, onSummary);

  return (
    <TabQueryBoundary
      queries={[query]}
      loading="Loading snapshots…"
      failure="Failed to load snapshots"
    >
      <SnapshotCards snapshots={query.data} hiddenCount={hiddenCount} />
    </TabQueryBoundary>
  );
}

function FlowView({
  scope,
  onOpenTrace,
}: {
  scope: TestQueryScope;
  onOpenTrace: (traceId: string) => void;
}) {
  const entries = useTestTabQuery(scope, dashboardQueries.entries);
  const spans = useTestTabQuery(scope, dashboardQueries.spans);
  const snapshots = useTestTabQuery(scope, dashboardQueries.snapshots);
  const { detailedSnapshots } = useMemo(
    () => partitionSnapshotsByDetail(snapshots.data),
    [snapshots.data],
  );
  const queries = [entries, spans, snapshots] as const;
  return (
    <TabQueryBoundary
      queries={queries}
      loading="Assembling flow…"
      failure="Failed to assemble flow"
    >
      <Suspense fallback={<LoadingMessage>Assembling flow…</LoadingMessage>}>
        <FlowTab
          entries={entries.data}
          spans={spans.data}
          snapshots={detailedSnapshots}
          onOpenTraceTab={onOpenTrace}
        />
      </Suspense>
    </TabQueryBoundary>
  );
}

function useTestTabQuery<T>(
  { runId, testId, ...polling }: TestQueryScope,
  queryFor: (runId: string, testId: string) => DashboardQuery<T>,
) {
  return useDashboardListQuery({ query: queryFor(runId, testId), ...polling });
}

function useTabSummary(
  tab: Tab,
  count: number,
  attention: boolean,
  onSummary: TestDetailTabProps["onSummary"],
) {
  useEffect(() => {
    onSummary(tab, attention ? { count, attention } : { count });
  }, [attention, count, onSummary, tab]);
}
