import { skipToken, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api } from "../../api/client";
import { heapKeys } from "../../api/query-keys";
import type { HeapTrendReport, HeapTrendSeries } from "../../api/types";
import type { MetadataFilter } from "../../utils/metadata-filter";
import { HistoryComparison, HistoryRunLabel } from "../HistoryComparison";
import { SelectField } from "../SelectField";
import { DominatorHistory } from "./DominatorHistory";
import { bytes, change, heapSourceLabels } from "./format";

type HeapTrendRun = HeapTrendSeries["runs"][number];
type InspectHeapRun = (run: HeapTrendRun, trigger: HTMLButtonElement) => void;
const heapSeriesKey = (series: HeapTrendSeries) => `${series.source}:${series.runtime}`;

export function HeapTrendsPanel({
  appName,
  liveConnected,
  metadata,
  enabled,
  onInspect,
}: {
  appName: string;
  liveConnected: boolean;
  metadata: MetadataFilter | null;
  enabled: boolean;
  onInspect: InspectHeapRun;
}) {
  const [seriesKey, setSeriesKey] = useState("");
  const query = useQuery({
    queryKey: heapKeys.history(appName, metadata),
    queryFn:
      metadata === null ? skipToken : ({ signal }) => api.heapTrends(appName, metadata, signal),
    enabled: enabled && metadata !== null,
    refetchInterval: liveConnected ? false : 5000,
  });
  const report = query.data;
  const selected =
    report?.series.find((series) => heapSeriesKey(series) === seriesKey) ?? report?.series[0];
  return (
    <section className="profile-hotspots" aria-label="Memory history">
      <div className="profile-explorer-heading">
        <div>
          <h2>Recurring heap growth</h2>
          <p>Compare passing and failing runs of {appName} that match the dashboard filters.</p>
        </div>
      </div>
      <div className="profile-trend-body">
        {metadata === null && <p>No runs match the current filters.</p>}
        {metadata !== null && query.isPending && <p role="status">Loading memory history…</p>}
        {query.isError && (
          <p className="profile-notice is-error" role="alert">
            {query.error.message}
          </p>
        )}
        {report && !selected && <p>No completed runs with memory captures match these filters.</p>}
        {report && selected && metadata !== null && (
          <HeapTrendHistory
            appName={appName}
            metadata={metadata}
            enabled={enabled}
            report={report}
            selected={selected}
            onSelect={setSeriesKey}
            onInspect={onInspect}
          />
        )}
      </div>
    </section>
  );
}

function HeapTrendHistory({
  appName,
  metadata,
  enabled,
  report,
  selected,
  onSelect,
  onInspect,
}: {
  appName: string;
  metadata: MetadataFilter;
  enabled: boolean;
  report: HeapTrendReport;
  selected: HeapTrendSeries;
  onSelect: (key: string) => void;
  onInspect: InspectHeapRun;
}) {
  const sampled = selected.source === "go_pprof";
  const rowLabel = sampled ? "allocation site" : "class";
  return (
    <>
      {report.series.length > 1 && (
        <div className="profile-trend-scope">
          <SelectField
            label="Capture source and runtime"
            value={heapSeriesKey(selected)}
            options={report.series.map((s) => ({
              value: heapSeriesKey(s),
              label: `${heapSourceLabels[s.source]} · ${s.runtime}`,
            }))}
            onChange={onSelect}
          />
        </div>
      )}
      <p className="profile-trend-rule">
        {report.series.length === 1 &&
          `${heapSourceLabels[selected.source]} · ${selected.runtime}. `}
        {selected.runs.length} comparable {selected.runs.length === 1 ? "run" : "runs"}. Runs
        without captures are excluded.
        {report.more_runs &&
          ` Showing up to the latest ${report.run_limit} captures across sources.`}
      </p>
      <HistoryComparison
        key={heapSeriesKey(selected)}
        series={selected}
        seriesKey={heapSeriesKey}
        enabled={enabled}
        queryKey={heapKeys.history(appName, metadata)}
        load={(ids, signal) => api.heapTrends(appName, metadata, signal, ids)}
      >
        {({ runs, signals, signals_truncated }) => {
          const runCount = runs.length;
          return (
            <>
              {runCount >= 2 && (
                <p>
                  <strong>
                    Shutdown heap vs. baseline run:{" "}
                    {change(runs[runCount - 1].before_stop_bytes - runs[0].before_stop_bytes)}
                  </strong>
                </p>
              )}
              {runCount < 2 ? (
                <p>At least two comparable runs are needed for a trend.</p>
              ) : (
                <p>
                  {signals.length === 0 && `No recurring ${rowLabel} growth found. `}A signal needs
                  at least {bytes(report.min_growth_bytes)} of growth in two or more runs and in at
                  least half of this group.
                </p>
              )}
              {signals.map((signal) => (
                <details key={signal.class_name} className="profile-memory-details">
                  <summary>
                    <code>{signal.class_name}</code> · Grew in {signal.growing_runs} of {runCount}{" "}
                    runs
                  </summary>
                  <HeapHistoryTable runs={runs} deltas={signal.delta_bytes_by_run} />
                </details>
              ))}
              {signals_truncated && <p>Showing the strongest recurring signals.</p>}
              <HeapHistoryTable runs={runs} onInspect={onInspect} />
              <DominatorHistory runs={runs} />
            </>
          );
        }}
      </HistoryComparison>
      <p className="profile-trend-rule">
        {sampled && "Go heap changes are estimates from sampled allocations. "}
        {report.interpretation}
      </p>
    </>
  );
}

function HeapHistoryTable({
  runs,
  deltas,
  onInspect,
}: {
  runs: HeapTrendRun[];
  deltas?: (number | null)[];
  onInspect?: InspectHeapRun;
}) {
  const showCaptureTotals = deltas === undefined;
  return (
    <div className="profile-table profile-history-table profile-memory-table">
      <table>
        <thead>
          <tr>
            <th scope="col">Run (oldest first)</th>
            {showCaptureTotals && <th scope="col">Startup → Shutdown</th>}
            <th scope="col">{showCaptureTotals ? "Heap change" : "Reported change"}</th>
          </tr>
        </thead>
        <tbody>
          {runs.map((run, index) => {
            const delta = showCaptureTotals
              ? run.before_stop_bytes - run.baseline_bytes
              : deltas[index];
            return (
              <tr key={run.run_id}>
                <th scope="row">
                  <HistoryRunLabel run={run} />
                  {onInspect && (
                    <button
                      type="button"
                      className="profile-button"
                      aria-label={`Inspect memory for run ${run.run_id}`}
                      onClick={(event) => onInspect(run, event.currentTarget)}
                    >
                      Inspect memory
                    </button>
                  )}
                </th>
                {showCaptureTotals && (
                  <td>
                    {bytes(run.baseline_bytes)} → {bytes(run.before_stop_bytes)}
                  </td>
                )}
                <td>{delta == null ? "Not reported" : change(delta)}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
