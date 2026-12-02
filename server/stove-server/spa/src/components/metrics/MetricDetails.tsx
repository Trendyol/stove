import { useState } from "react";
import type { MetricFamily, MetricSeries } from "../../utils/application-metrics";
import { appPath, evidencePath } from "../../utils/location";
import { METRIC_PAGE_SIZE, MetricPageButton } from "./MetricPageButton";

export function MetricDetails({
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
  const [limit, setLimit] = useState(METRIC_PAGE_SIZE);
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
      <MetricPageButton
        unit="series"
        remaining={series.length - limit}
        onClick={() => setLimit(limit + METRIC_PAGE_SIZE)}
      />
    </>
  );
}
