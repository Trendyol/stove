import { skipToken, useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { api } from "../api/client";
import type { components } from "../api/generated/schema";
import { applicationMetricsKeys } from "../api/query-keys";
import {
  type MetricFamily,
  type MetricSeries,
  parseApplicationMetrics,
} from "../utils/application-metrics";
import { appPath, type EvidenceLocation, evidencePath } from "../utils/location";

const PAGE_SIZE = 100;
type MetricFocus = NonNullable<EvidenceLocation["metrics"]>;

export function useApplicationMetrics(runId?: string) {
  return useQuery({
    queryKey: applicationMetricsKeys.detail(runId),
    queryFn:
      runId === undefined ? skipToken : ({ signal }) => api.applicationMetrics(runId, signal),
  });
}

export function ApplicationMetricsPanel({
  capture,
  runId,
  focus,
}: {
  capture: components["schemas"]["MetricsCapture"];
  runId: string;
  focus?: MetricFocus;
}) {
  const scrape = capture.status === "captured" ? capture.scrape : null;
  const metrics = useMemo(
    () => (scrape === null ? null : parseApplicationMetrics(scrape)),
    [scrape],
  );

  return (
    <section className="application-metrics" aria-label="Application Metrics">
      <header>
        <h2>Application Metrics</h2>
        <p>
          {capture.status === "captured" ? "Captured before shutdown" : "Scrape failed"} ·{" "}
          <time dateTime={capture.captured_at}>
            {new Date(capture.captured_at).toLocaleString()}
          </time>
          {metrics && ` · ${metrics.families.length} families · ${metrics.seriesCount} series`}
        </p>
        {scrape !== null && (
          <button type="button" className="profile-button" onClick={() => downloadScrape(scrape)}>
            Download scrape
          </button>
        )}
      </header>
      {capture.status === "failed" && <p>{capture.error} Your test results are unchanged.</p>}
      {scrape !== null && !metrics && (
        <p>
          Stove couldn’t read this as Prometheus text. Download the scrape to see what the endpoint
          returned.
        </p>
      )}
      {metrics?.seriesCount === 0 && <p>The endpoint returned no metric samples.</p>}
      {metrics && metrics.families.length > 0 && (
        <MetricsBrowser families={metrics.families} runId={runId} focus={focus} />
      )}
    </section>
  );
}

function MetricsBrowser({
  families,
  runId,
  focus,
}: {
  families: MetricFamily[];
  runId: string;
  focus?: MetricFocus;
}) {
  const [search, setSearch] = useState("");
  const [type, setType] = useState("");
  const [limit, setLimit] = useState(PAGE_SIZE);
  const [expanded, setExpanded] = useState(focus);

  const needle = search.trim().toLowerCase();
  const types = [...new Set(families.map((family) => family.type))].sort();
  const matching = families.filter(
    (family) => (!type || family.type === type) && matchesSearch(family, needle),
  );
  const visible = matching.filter(
    (family, index) => index < limit || family.name === expanded?.name,
  );

  function toggleFamily(name: string, open: boolean) {
    setExpanded((current) => {
      if (open) return current?.name === name ? current : { name, labels: "" };
      return current?.name === name ? undefined : current;
    });
  }

  return (
    <>
      <div className="application-metrics-filters">
        <label>
          Search metrics
          <input
            type="search"
            value={search}
            onChange={(event) => {
              setSearch(event.target.value);
              setLimit(PAGE_SIZE);
            }}
            placeholder="Name, description, or label"
          />
        </label>
        <label>
          Metric type
          <select
            value={type}
            onChange={(event) => {
              setType(event.target.value);
              setLimit(PAGE_SIZE);
            }}
          >
            <option value="">All types</option>
            {types.map((value) => (
              <option key={value}>{value}</option>
            ))}
          </select>
        </label>
      </div>
      {!matching.length && <p>No metrics match your filters.</p>}
      {visible.map((family) => (
        <details
          key={family.name}
          open={expanded?.name === family.name}
          onToggle={(event) => toggleFamily(family.name, event.currentTarget.open)}
        >
          <summary>
            <strong>{family.name}</strong>{" "}
            <span>
              {family.type} · {family.series.length} series
            </span>
          </summary>
          {expanded?.name === family.name && (
            <MetricDetails
              family={family}
              runId={runId}
              labelFilter={expanded.labels}
              onLabelFilterChange={(labels) => setExpanded({ name: family.name, labels })}
            />
          )}
        </details>
      ))}
      {visible.length < matching.length && (
        <button
          type="button"
          className="profile-button"
          onClick={() => setLimit(limit + PAGE_SIZE)}
        >
          Show more metrics ({matching.length - visible.length} remaining)
        </button>
      )}
    </>
  );
}

function matchesSearch(family: MetricFamily, needle: string) {
  return (
    !needle ||
    family.name.toLowerCase().includes(needle) ||
    family.help.toLowerCase().includes(needle) ||
    family.series.some(({ labels }) => labels.toLowerCase().includes(needle))
  );
}

function MetricDetails({
  family,
  runId,
  labelFilter,
  onLabelFilterChange,
}: {
  family: MetricFamily;
  runId: string;
  labelFilter: string;
  onLabelFilterChange: (labels: string) => void;
}) {
  const [copyStatus, setCopyStatus] = useState("");
  const filter = labelFilter.trim();
  const series = family.series.filter(({ labels }) => labels.includes(filter));

  async function copy(text: string, message: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopyStatus(message);
    } catch {
      setCopyStatus("Couldn’t copy to the clipboard.");
    }
  }

  function copyMetricLink() {
    const params = new URLSearchParams({ metric: family.name, labels: labelFilter });
    const url = new URL(appPath(`${evidencePath(runId)}?${params}`), window.location.href);
    void copy(url.href, "Metric link copied.");
  }

  return (
    <div className="application-metrics-detail">
      {family.help && <p>{family.help}</p>}
      {family.type === "histogram" && (
        <p>
          Each bucket counts observations up to its upper bound (the <code>le</code> label).
        </p>
      )}
      <label>
        Filter series labels
        <input
          type="search"
          value={labelFilter}
          placeholder='status="500"'
          onChange={(event) => onLabelFilterChange(event.target.value)}
        />
      </label>
      <button type="button" className="profile-button" onClick={copyMetricLink}>
        Copy metric link
      </button>
      <p role="status">{copyStatus}</p>
      <SeriesTable series={series} onCopy={(line) => void copy(line, "Series copied.")} />
    </div>
  );
}

function SeriesTable({
  series,
  onCopy,
}: {
  series: MetricSeries[];
  onCopy: (line: string) => void;
}) {
  const [limit, setLimit] = useState(PAGE_SIZE);
  if (!series.length) return <p>No series match this label filter.</p>;
  return (
    <>
      <table>
        <thead>
          <tr>
            <th scope="col">Sample and labels</th>
            <th scope="col">Value</th>
            <th scope="col">Copy</th>
          </tr>
        </thead>
        <tbody>
          {series.slice(0, limit).map(({ name, labels, value }) => {
            const sample = name + labels;
            return (
              <tr key={sample}>
                <td>
                  <code>{sample}</code>
                </td>
                <td>
                  <code>{value}</code>
                </td>
                <td>
                  <button
                    type="button"
                    className="profile-button"
                    aria-label={`Copy ${sample}`}
                    onClick={() => onCopy(`${sample} ${value}`)}
                  >
                    Copy
                  </button>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {series.length > limit && (
        <button
          type="button"
          className="profile-button"
          onClick={() => setLimit(limit + PAGE_SIZE)}
        >
          Show more series ({series.length - limit} remaining)
        </button>
      )}
    </>
  );
}

function downloadScrape(scrape: string) {
  const url = URL.createObjectURL(new Blob([scrape], { type: "text/plain;charset=utf-8" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = "application-metrics.prom";
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
