import { useQuery } from "@tanstack/react-query";
import { dashboardQueries } from "./api/dashboard-queries";
import { AgentConnectionProvider } from "./components/agent-connection/AgentConnectionProvider";
import { ErrorNotice } from "./components/ErrorNotice";
import { useAppData } from "./hooks/useAppData";
import { DashboardWorkspace } from "./layout/DashboardWorkspace";
import { Header } from "./layout/Header";
import { LinkedWorkspace } from "./layout/LinkedWorkspace";
import { AdminPage } from "./pages/AdminPage";
import { appPath, navigateLink, useLocation } from "./utils/location";

export default function App() {
  return (
    <AgentConnectionProvider>
      <AppContent />
    </AgentConnectionProvider>
  );
}

function AppContent() {
  const location = useLocation();
  if (location.kind === "evidence") return <LinkedWorkspace location={location.value} />;
  if (location.kind === "invalid")
    return (
      <main className="stove-empty-state m-4" role="alert">
        This evidence link is invalid. <a href={appPath("/")}>Open dashboard</a>
      </main>
    );
  return location.kind === "admin" ? <AdminApp /> : <DashboardApp />;
}
function AdminApp() {
  const apps = useQuery(dashboardQueries.apps());
  return (
    <div className="stove-app-shell flex h-screen flex-col font-sans text-[var(--stove-text)]">
      <Header
        activeRoute="admin"
        versionMismatchSummary={null}
        onNavigateAdmin={(event) => navigateLink(event, "/admin")}
      />
      <AdminPage apps={apps.data ?? []} onNavigateDashboard={(event) => navigateLink(event, "/")} />
    </div>
  );
}
function DashboardApp() {
  const {
    error,
    loading,
    retry,
    apps,
    topFilter,
    activeApp,
    latestRun,
    runs,
    metadataOptions,
    runPickerFeedback,
    hasOlderRuns,
    loadingOlderRuns,
    loadOlderRuns,
    selectedRunId,
    metadataFilter,
    scopedMetadata,
    tests,
    testBrowser,
    selectedTest,
    mismatchedApps,
    versionMismatchSummary,
    selectApp,
    selectRun,
    filterRunsByMetadata,
    selectTest,
  } = useAppData();
  const runScope = latestRun?.status === "RUNNING" ? "running" : "complete";

  return (
    <div className="stove-app-shell flex h-screen flex-col font-sans text-[var(--stove-text)]">
      <Header
        activeRoute="dashboard"
        refreshScope={latestRun ? runScope : "discover"}
        versionMismatchSummary={versionMismatchSummary}
        onNavigateAdmin={(event) => navigateLink(event, "/admin")}
      />
      {error && (
        <ErrorNotice onRetry={() => void retry()}>
          Could not load dashboard data: {error.message}
        </ErrorNotice>
      )}
      {loading && !error && <div role="status">Loading dashboard…</div>}
      <DashboardWorkspace
        topFilter={topFilter}
        apps={apps}
        activeApp={activeApp}
        mismatchedApps={mismatchedApps}
        runs={runs}
        metadataOptions={metadataOptions}
        runPickerFeedback={runPickerFeedback}
        hasOlderRuns={hasOlderRuns}
        loadingOlderRuns={loadingOlderRuns}
        onLoadOlderRuns={loadOlderRuns}
        selectedRunId={selectedRunId}
        metadataFilter={metadataFilter}
        scopedMetadata={scopedMetadata}
        latestRun={latestRun}
        tests={tests}
        testBrowser={testBrowser}
        selectedTest={selectedTest}
        onSelectApp={selectApp}
        onSelectRun={selectRun}
        onMetadataFilterChange={filterRunsByMetadata}
        onSelectTest={selectTest}
      />
    </div>
  );
}
