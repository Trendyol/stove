import { skipToken, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api } from "../api/client";
import type { ProfileTrendSeries } from "../api/types";
import type { MetadataFilter } from "../utils/metadata-filter";
import {
  formatProfileValue,
  type ProfileSeriesIdentity,
  profileLabel,
  profileSeriesKey,
  shortMethod,
} from "../utils/profiles";
import { HistoryComparison, HistoryRunLabel } from "./HistoryComparison";
import { Icon } from "./Icon";
import { SelectField } from "./SelectField";

const percent = (value: number) => `${value.toFixed(1)}%`;

type InspectProfile = (
  run: ProfileTrendSeries["runs"][number],
  series: ProfileSeriesIdentity,
  trigger: HTMLButtonElement,
) => void;

export function ProfileTrendsPanel({
  appName,
  metadata,
  enabled,
  onInspect,
}: {
  appName: string;
  metadata: MetadataFilter | null;
  enabled: boolean;
  onInspect: InspectProfile;
}) {
  const client = useQueryClient();
  const [seriesId, setSeriesId] = useState("");
  const queryKey = ["profile-trends", appName, metadata];
  const query = useQuery({
    meta: { refresh: "manual" },
    queryKey,
    queryFn:
      metadata === null ? skipToken : ({ signal }) => api.profileTrends(appName, metadata, signal),
    enabled: enabled && metadata !== null,
  });
  const report = query.data;
  const selected =
    report?.series.find((s) => profileSeriesKey(s) === seriesId) ?? report?.series[0];
  return (
    <section className="profile-hotspots" aria-label="Run history">
      <div className="profile-explorer-heading">
        <div>
          <h2>Recurring hotspots</h2>
          <p>Compare runs of {appName} that match the dashboard filters.</p>
        </div>
        {metadata !== null && (
          <button
            type="button"
            className="profile-button"
            disabled={query.isFetching}
            onClick={() => void client.invalidateQueries({ queryKey })}
          >
            <Icon name="activity" /> Refresh history
          </button>
        )}
      </div>
      <div className="profile-trend-body">
        {metadata === null ? (
          <p>No runs match the current filters.</p>
        ) : (
          query.isPending && <p role="status">Loading run history…</p>
        )}
        {query.isError && (
          <div className="profile-notice is-error" role="alert">
            {query.error.message}
          </div>
        )}
        {report?.truncated && (
          <div className="profile-notice" role="status">
            Some profiling evidence exceeded the history limits.
          </div>
        )}
        {report && !selected && (
          <p>
            {report.runs_considered === 0
              ? "No runs match the current filters."
              : `No usable profiles were found in the recent runs. A profile needs at least ${report.min_sample_records} sample records.`}
          </p>
        )}
        {report && selected && metadata !== null && (
          <>
            <div className="profile-trend-scope">
              <SelectField
                label="Service and profile metric"
                value={profileSeriesKey(selected)}
                options={report.series.map((s) => ({
                  value: profileSeriesKey(s),
                  label: `${s.service} · ${profileLabel(s.metric)} (${s.metric}, ${s.unit})`,
                }))}
                onChange={setSeriesId}
              />
              <p>
                {selected.runs.length} of {report.runs_considered} recent runs have usable samples
                for this metric.
              </p>
            </div>
            <HistoryComparison
              key={profileSeriesKey(selected)}
              series={selected}
              seriesKey={profileSeriesKey}
              enabled={enabled}
              queryKey={queryKey}
              load={(ids, signal) => api.profileTrends(appName, metadata, signal, ids, selected)}
            >
              {(selected) => (
                <>
                  {selected.runs.length < 2 ? (
                    <>
                      <p>At least two runs with usable profiles are needed for a trend.</p>
                      <ProfileHistoryTable series={selected} onInspect={onInspect} />
                    </>
                  ) : (
                    <>
                      <p>
                        <strong>
                          Profile total: {formatProfileValue(selected.runs[0].total, selected.unit)}{" "}
                          →{" "}
                          {formatProfileValue(
                            selected.runs[selected.runs.length - 1].total,
                            selected.unit,
                          )}
                        </strong>
                      </p>
                      {!selected.bottlenecks.length && (
                        <>
                          <p>No recurring hotspots in these runs.</p>
                          <ProfileHistoryTable series={selected} onInspect={onInspect} />
                        </>
                      )}
                      <p className="profile-trend-rule">
                        A method is a hotspot at {report.hotspot_threshold_percent}% or more of
                        sampled work, excluding its callees. To recur, it must be hot in at least
                        two runs and at least half of the usable runs.
                      </p>
                      {selected.bottlenecks.map((signal) => (
                        <TrendHotspot
                          key={JSON.stringify([signal.method, signal.file])}
                          signal={signal}
                          series={selected}
                          onInspect={onInspect}
                        />
                      ))}
                      <p className="profile-trend-rule">
                        Compare runs with similar workloads and recording settings before treating a
                        shift in share as a regression.
                      </p>
                    </>
                  )}
                </>
              )}
            </HistoryComparison>
          </>
        )}
      </div>
    </section>
  );
}

function TrendHotspot({
  signal,
  series,
  onInspect,
}: {
  signal: ProfileTrendSeries["bottlenecks"][number];
  series: ProfileTrendSeries;
  onInspect: InspectProfile;
}) {
  const { runs, metric } = series;
  const shares = signal.self_percent_by_run;
  const basis =
    metric.endsWith(":cpu") || metric === "go:samples" ? "sampled CPU" : "the profile total";
  const points = shares
    .map((share, i, shares) => `${2 + (96 * i) / (shares.length - 1)},${26 - share * 0.24}`)
    .join(" ");
  return (
    <details className="profile-trend-item">
      <summary>
        <span className="profile-trend-method" title={signal.method}>
          <strong>{shortMethod(signal.method)}</strong>
          <small>{signal.method}</small>
        </span>
        <span>
          <strong>
            {percent(shares[0])} → {percent(shares[shares.length - 1])} of {basis}
          </strong>
          <small>
            Hot in {signal.hot_runs} of {runs.length} runs · Median self share{" "}
            {percent(signal.median_self_percent)}
          </small>
        </span>
        <svg className="profile-trend-chart" aria-hidden="true" viewBox="0 0 100 28">
          <polyline fill="none" stroke="currentColor" strokeWidth="2" points={points} />
        </svg>
        <Icon name="chevron" className="profile-trend-chevron" />
      </summary>
      {signal.file && <p className="profile-trend-file">{signal.file}</p>}
      <ProfileHistoryTable series={series} onInspect={onInspect} shares={shares} />
    </details>
  );
}

function ProfileHistoryTable({
  series,
  onInspect,
  shares,
}: {
  series: ProfileTrendSeries;
  onInspect: InspectProfile;
  shares?: number[];
}) {
  const { runs, unit } = series;
  return (
    <div className="profile-table profile-history-table">
      <table>
        <thead>
          <tr>
            <th scope="col">Run (oldest first)</th>
            <th scope="col">Profile total</th>
            {shares && <th scope="col">Self share</th>}
          </tr>
        </thead>
        <tbody>
          {runs.map((run, index) => (
            <tr key={run.run_id}>
              <th scope="row">
                <HistoryRunLabel run={run} />
                <button
                  type="button"
                  className="profile-button"
                  aria-label={`Inspect profile for run ${run.run_id}`}
                  onClick={(event) => onInspect(run, series, event.currentTarget)}
                >
                  Inspect profile
                </button>
              </th>
              <td>{formatProfileValue(run.total, unit)}</td>
              {shares && <td>{percent(shares[index])}</td>}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
