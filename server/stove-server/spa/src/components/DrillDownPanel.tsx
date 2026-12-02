import { useLayoutEffect, useRef, useState } from "react";
import type { HeapTrendSeries, ProfileTrendSeries, Run, Test } from "../api/types";
import type { MetadataFilter } from "../utils/metadata-filter";
import { type ProfileSeriesIdentity, profileLabel } from "../utils/profiles";
import { ApplicationMetricsPanel, useApplicationMetrics } from "./ApplicationMetricsPanel";
import { HeapTrendsPanel } from "./heap/HeapTrendsPanel";
import { RunHeapPanel } from "./heap/RunHeapPanel";
import { Icon } from "./Icon";
import { PackageFocus, usePackageFocus } from "./PackageFocus";
import { ProfileTrendsPanel } from "./ProfileTrendsPanel";
import { type ProfileEvidence, ProfileNavigation } from "./profiles/ProfileNavigation";
import { type ProfileScope, RunProfile } from "./profiles/RunProfile";

export type ProfileView =
  | { kind: "run" | "history" }
  | { kind: "memory-inspection"; run: HeapTrendSeries["runs"][number] }
  | { kind: "inspection"; run: ProfileTrendSeries["runs"][number]; series: ProfileSeriesIdentity };

export function DrillDownPanel({
  appName,
  liveConnected = true,
  run,
  view,
  onViewChange,
  onClose,
  metadata = {},
  tests,
  ...scope
}: ProfileScope & {
  appName: string;
  liveConnected?: boolean;
  run?: Run;
  tests: Test[];
  view: ProfileView;
  onViewChange: (view: ProfileView) => void;
  onClose: () => void;
  metadata?: MetadataFilter | null;
}) {
  const focus = usePackageFocus(appName);
  const packageControl = <PackageFocus settings={focus.settings} apply={focus.apply} />;
  const heading = useRef<HTMLHeadingElement>(null);
  const returnTo = useRef<HTMLButtonElement>(null);
  const inspection = view.kind === "inspection" ? view : undefined;
  const memoryInspection = view.kind === "memory-inspection" ? view.run : undefined;
  const historicalRun = inspection?.run ?? memoryInspection;
  const [selectedEvidence, setEvidence] = useState<ProfileEvidence>("profiles");
  const metrics = useApplicationMetrics(!historicalRun ? run?.id : undefined);
  const evidence = selectedEvidence === "metrics" && !metrics.data ? "profiles" : selectedEvidence;
  let title = "Drill Down";
  if (inspection) title = "Historical run profile";
  if (memoryInspection) title = "Historical run memory";
  const live = run?.status === "RUNNING";
  const showRunProfiles = view.kind === "run" && evidence === "profiles";
  const showRunMemory = view.kind === "run" && evidence === "memory";
  const showProfileHistory = view.kind === "history" && evidence === "profiles";
  const showMemoryHistory = view.kind === "history" && evidence === "memory";
  useLayoutEffect(() => {
    heading.current?.focus();
  }, []);
  useLayoutEffect(() => {
    if (view.kind === "inspection" || view.kind === "memory-inspection") {
      heading.current?.focus();
      return;
    }
    const trigger = returnTo.current;
    returnTo.current = null;
    if (view.kind !== "history" || !trigger) return;
    const focusTarget = trigger.isConnected ? trigger : heading.current;
    focusTarget?.focus();
  }, [view.kind]);
  return (
    <section className="test-detail profiles-panel" aria-label="Drill Down">
      <header className="profiles-header">
        <div>
          <h1 ref={heading} tabIndex={-1}>
            {title}
            {view.kind === "run" && (
              <span className="profile-status" data-live={live}>
                {live ? "Collecting" : "Run complete"}
              </span>
            )}
          </h1>
          {historicalRun ? (
            <p>
              {inspection &&
                `${inspection.series.service} · ${profileLabel(inspection.series.metric)} (${inspection.series.unit}) · `}
              <time dateTime={historicalRun.started_at}>
                {new Date(historicalRun.started_at).toLocaleString()}
              </time>
              <small className="profile-source">
                {historicalRun.run_id} · {historicalRun.status.toLowerCase()}
              </small>
            </p>
          ) : (
            <p className="profile-context">
              {appName}
              {view.kind === "run" && run && (
                <>
                  {" "}
                  ·{" "}
                  <time dateTime={run.started_at}>{new Date(run.started_at).toLocaleString()}</time>
                </>
              )}
            </p>
          )}
        </div>
        <button
          type="button"
          className="profile-button"
          onClick={historicalRun ? () => onViewChange({ kind: "history" }) : onClose}
        >
          <Icon name="chevron" className="profile-back-chevron" />
          {historicalRun ? "Back to run history" : "Back to tests"}
        </button>
      </header>
      {run && (view.kind === "run" || view.kind === "history") && (
        <ProfileNavigation
          scope={view.kind}
          evidence={evidence}
          showMetrics={view.kind === "run" && !!metrics.data}
          onScopeChange={(kind) => onViewChange({ kind })}
          onEvidenceChange={setEvidence}
        />
      )}
      <div hidden={!showRunProfiles}>
        {run && (
          <RunProfile
            packageControl={showRunProfiles && packageControl}
            filter={focus.filter}
            key={run.id}
            runId={run.id}
            live={live}
            tests={tests}
            {...scope}
            enabled={showRunProfiles}
          />
        )}
      </div>
      <div hidden={!showProfileHistory}>
        <ProfileTrendsPanel
          appName={appName}
          metadata={metadata}
          enabled={showProfileHistory}
          onInspect={(run, series, trigger) => {
            returnTo.current = trigger;
            onViewChange({ kind: "inspection", run, series });
          }}
        />
      </div>
      {view.kind === "run" && evidence === "metrics" && metrics.data && run && (
        <ApplicationMetricsPanel key={run.id} capture={metrics.data} runId={run.id} />
      )}
      {(showRunMemory || memoryInspection) && (
        <div className="profile-controls">{packageControl}</div>
      )}
      {showRunMemory && run && (
        <RunHeapPanel filter={focus.filter} key={run.id} runId={run.id} live={live} />
      )}
      <div hidden={!showMemoryHistory}>
        <HeapTrendsPanel
          appName={appName}
          liveConnected={liveConnected}
          metadata={metadata}
          enabled={showMemoryHistory}
          onInspect={(run, trigger) => {
            returnTo.current = trigger;
            onViewChange({ kind: "memory-inspection", run });
          }}
        />
      </div>
      {inspection && (
        <RunProfile
          packageControl={packageControl}
          filter={focus.filter}
          runId={inspection.run.run_id}
          fixedSeries={inspection.series}
        />
      )}
      {memoryInspection && <RunHeapPanel filter={focus.filter} runId={memoryInspection.run_id} />}
    </section>
  );
}
