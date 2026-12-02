import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useState } from "react";
import { api } from "../../api/client";
import type { Test } from "../../api/types";
import type { ProfileCorrelation } from "../../hooks/useDrillDownNavigation";
import type { PackageFilter } from "../../utils/package-focus";
import {
  formatProfileValue,
  type ProfileSeriesIdentity,
  profileLabel,
  profileOrder,
  profileSeriesKey,
} from "../../utils/profiles";
import { Icon } from "../Icon";
import { SelectField } from "../SelectField";
import { ProfileDetail } from "./ProfileDetail";

export interface ProfileScope {
  correlation?: ProfileCorrelation;
  onClearCorrelation?: () => void;
}

export function RunProfile({
  packageControl,
  filter: { prefixes, exclude },
  runId,
  tests,
  live = false,
  correlation,
  onClearCorrelation,
  enabled = true,
  fixedSeries,
}: ProfileScope & {
  runId: string;
  filter: PackageFilter;
  packageControl: ReactNode;
  tests?: Test[];
  live?: boolean;
  enabled?: boolean;
  fixedSeries?: ProfileSeriesIdentity;
}) {
  const [service, setService] = useState("");
  const [seriesId, setSeriesId] = useState("");
  const [testId, setTestId] = useState("");
  const testWindow = !correlation && tests?.find((t) => t.id === testId);
  const parameters = new URLSearchParams();
  if (prefixes.length)
    parameters.set(exclude ? "exclude_package_prefixes" : "package_prefixes", prefixes.join(","));
  if (fixedSeries) {
    parameters.set("service", fixedSeries.service);
    parameters.set("metric", fixedSeries.metric);
  }
  if (correlation) {
    parameters.set("trace_id", correlation.traceId);
    if (correlation.spanId) parameters.set("span_id", correlation.spanId);
  }
  if (testWindow) {
    parameters.set("from_ms", String(Date.parse(testWindow.started_at)));
    if (testWindow.ended_at) parameters.set("until_ms", String(Date.parse(testWindow.ended_at)));
  }
  const query = useQuery({
    queryKey: ["profiles", runId, parameters.toString()],
    queryFn: ({ signal }) => api.profiles(runId, parameters, signal),
    enabled,
    refetchInterval: enabled && live ? 5000 : false,
  });
  const series = query.data?.series ?? [];
  const services = [...new Set(series.map((s) => s.service))].sort();
  const activeService = services.includes(service) ? service : (services[0] ?? "");
  const fixedKey = fixedSeries && profileSeriesKey(fixedSeries);
  const available = series
    .filter((s) => (fixedKey ? profileSeriesKey(s) === fixedKey : s.service === activeService))
    .sort((a, b) => profileOrder(a) - profileOrder(b) || a.metric.localeCompare(b.metric));
  const selected = available.find((s) => profileSeriesKey(s) === seriesId) ?? available[0];
  let emptyTitle = "No profiles received yet";
  if (fixedSeries) emptyTitle = "This profile series is no longer available";
  else if (correlation) emptyTitle = "No correlated samples found";
  else if (testWindow) emptyTitle = "No recordings overlap this test";
  return (
    <>
      <div className="profile-controls">
        {!fixedSeries && services.length > 1 && (
          <SelectField
            label="Service"
            value={activeService}
            options={services.map((s) => ({ value: s, label: s }))}
            onChange={(value) => {
              setService(value);
              setSeriesId("");
            }}
          />
        )}
        {selected && (
          <SelectField
            label="Profile type"
            value={profileSeriesKey(selected)}
            options={available.map((s) => ({
              value: profileSeriesKey(s),
              label: `${profileLabel(s.metric)} · ${formatProfileValue(s.total, s.unit)}`,
            }))}
            onChange={setSeriesId}
          />
        )}
        {packageControl}
        {correlation && (
          <div>
            <strong>
              {correlation.spanId ? "Span" : "Trace"}: {correlation.name}
            </strong>
            <button
              type="button"
              className="profile-button"
              onClick={() => {
                setTestId("");
                onClearCorrelation?.();
              }}
            >
              Show entire run
            </button>
          </div>
        )}
        {!correlation && tests && (
          <SelectField
            label="Recording window"
            value={testId}
            options={[
              { value: "", label: "Entire run" },
              ...tests.map((t) => ({ value: t.id, label: t.test_name })),
            ]}
            onChange={setTestId}
          />
        )}
        <div className="profile-refresh">
          <button
            type="button"
            className="profile-button"
            disabled={query.isFetching}
            onClick={() => void query.refetch()}
          >
            <Icon name="activity" /> Refresh
          </button>
          {live && <span>Updates every 5s</span>}
        </div>
      </div>
      {correlation && (
        <p className="profile-scope-note">
          Showing samples tagged with this {correlation.spanId ? "local root span" : "trace"}. Short
          operations may have no samples; asynchronous work may not carry correlation context.
        </p>
      )}
      {testWindow && (
        <p className="profile-scope-note">
          Showing recordings that overlap this test, including other threads and background work.
        </p>
      )}
      {query.isError && (
        <div className="profile-notice is-error" role="alert">
          {query.error.message}
        </div>
      )}
      {query.data?.truncated && (
        <div className="profile-notice" role="status">
          Only the newest recordings fit this view. Select a narrower recording window for more
          detail.
        </div>
      )}
      {query.isPending && (
        <div className="profile-empty" role="status">
          <Icon name="activity" />
          <h2>Loading profiling evidence</h2>
          <p>Preparing call stacks and method statistics…</p>
        </div>
      )}
      {!query.isPending && !query.isError && !selected && (
        <div className="profile-empty">
          <Icon name="activity" />
          <h2>{emptyTitle}</h2>
          {correlation && (
            <p>
              The recording may not include samples for this operation, or trace correlation was not
              enabled. Refresh after the next upload, or select Show entire run to explore all
              profiling evidence.
            </p>
          )}
          {!correlation && testWindow && (
            <>
              <p>Try the entire run to explore all available profiling evidence.</p>
              <button type="button" className="profile-button" onClick={() => setTestId("")}>
                Show entire run
              </button>
            </>
          )}
          {fixedSeries && <p>Go back and refresh run history to see the remaining evidence.</p>}
          {!fixedSeries && !correlation && !testWindow && (
            <>
              <p>
                {live
                  ? "Profiles appear after the first upload or when the run finishes. This page updates automatically."
                  : "Profiling must be enabled before the test run starts. Enable it in your test project, then run the tests again."}
              </p>
              <details>
                <summary>Profiling setup</summary>
                <p>JVM applications running inside the test process:</p>
                <pre>
                  {
                    "stove {\n  profiling {\n    enabled.set(true)\n    allocations.set(true)\n  }\n}"
                  }
                </pre>
                <p>
                  Run JVM tests through Gradle with the Stove dashboard integration. For Go, start
                  stove-profiler in the application and map the dashboard’s external profiling
                  configuration into its environment. Check application output for upload errors.
                </p>
              </details>
            </>
          )}
        </div>
      )}
      {selected && (
        <ProfileDetail
          key={`${profileSeriesKey(selected)}:${testId}:${prefixes.join(",")}`}
          series={selected}
          scoped={prefixes.length > 0}
        />
      )}
      {query.data && (
        <details className="profile-interpretation">
          <summary>About sampled evidence</summary>
          <p>{query.data.interpretation}</p>
        </details>
      )}
    </>
  );
}
