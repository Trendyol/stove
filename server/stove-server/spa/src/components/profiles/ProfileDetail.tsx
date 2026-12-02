import { useState } from "react";
import type { ProfileSeries } from "../../api/types";
import { formatProfileValue, frameKey, type ProfileFrame, shortMethod } from "../../utils/profiles";
import { Icon } from "../Icon";
import { ProfileFlameGraph } from "../ProfileFlameGraph";
import { SelectField } from "../SelectField";
import { ProfileStat } from "./ProfileStat";

export function ProfileDetail({ series, scoped }: { series: ProfileSeries; scoped: boolean }) {
  const [search, setSearch] = useState("");
  const [method, setMethod] = useState<ProfileFrame>();
  const [sort, setSort] = useState<"self" | "inclusive">("self");
  const needle = search.trim().toLowerCase();
  const hotspots = series.hotspots
    .filter((h) => `${h.frame.name} ${h.frame.file}`.toLowerCase().includes(needle))
    .sort((a, b) =>
      sort === "self" ? b.self_value - a.self_value : b.inclusive_value - a.inclusive_value,
    );
  const shown = series.stacks.reduce((total, s) => total + s.value, 0);
  const coverage = series.total > 0 ? Math.min(100, (shown / series.total) * 100) : 0;
  const duration = Math.max(0, series.until_ms - series.from_ms);
  return (
    <div className="profile-detail">
      <div className="profile-explorer">
        <div className="profile-explorer-heading">
          <div>
            <h2>Flame graph</h2>
            <p>
              {scoped
                ? "Showing stacks whose sampled leaf matches your code scope. Callers stay visible; percentages use the whole profile."
                : "Wider frames account for more sampled work. Select a frame to zoom."}
            </p>
          </div>
        </div>
        <div className="profile-search-row">
          <label className="profile-search">
            <Icon name="search" />
            <input
              type="search"
              aria-label="Search methods"
              placeholder="Find a method or source file…"
              value={search}
              onChange={(e) => {
                setSearch(e.target.value);
                setMethod(undefined);
              }}
            />
          </label>
          {(search || method) && (
            <button
              className="profile-button"
              type="button"
              onClick={() => {
                setSearch("");
                setMethod(undefined);
              }}
            >
              Clear selection
            </button>
          )}
        </div>
        {series.stacks.length > 0 ? (
          <ProfileFlameGraph series={series} search={search} selectedFrame={method} />
        ) : (
          <p className="profile-no-matches">No sampled leaves match this code scope.</p>
        )}
        {series.omitted_stack_value > 0 && (
          <p className="profile-graph-note">
            Showing {series.stacks.length} stacks covering {coverage.toFixed(1)}% of the total.{" "}
            {formatProfileValue(series.omitted_stack_value, series.unit)} in other stacks is not
            drawn; method totals below include it.
          </p>
        )}
      </div>
      <div className="profile-summary profile-recording">
        <ProfileStat
          label="Recording duration"
          value={formatProfileValue(duration * 1e6, "nanoseconds")}
        >
          {new Date(series.from_ms).toLocaleTimeString()} –{" "}
          {new Date(series.until_ms).toLocaleTimeString()}
        </ProfileStat>
        <ProfileStat label="Stack records" value={series.sample_records.toLocaleString()}>
          Aggregated samples · {series.sample_rates.join(", ")} Hz configured
        </ProfileStat>
        <ProfileStat
          label="Graph coverage"
          value={
            <>
              {coverage.toFixed(1)}
              <em>%</em>
            </>
          }
        >
          Of total sampled {series.unit === "nanoseconds" ? "time" : series.unit}
        </ProfileStat>
      </div>
      <div className="profile-hotspots">
        <div className="profile-explorer-heading">
          <div>
            <h2>
              Hottest methods <span className="profile-count">{hotspots.length}</span>
            </h2>
            <p>Select a method to highlight its occurrences in the graph.</p>
          </div>
          <SelectField
            label="Rank by"
            wrapperClassName="profile-sort"
            value={sort}
            options={[
              { value: "self", label: "Self cost" },
              { value: "inclusive", label: "Including callees" },
            ]}
            onChange={(value) => setSort(value as "self" | "inclusive")}
          />
        </div>
        <div className="profile-table">
          <table>
            <thead>
              <tr>
                <th>Method</th>
                <th title="Work in this method, excluding calls it makes">Self</th>
                <th title="Work in this method and its callees">Total</th>
                <th>Self share</th>
              </tr>
            </thead>
            <tbody>
              {hotspots.map((h) => (
                <tr
                  key={frameKey(h.frame)}
                  data-selected={method && frameKey(method) === frameKey(h.frame)}
                >
                  <td>
                    <button
                      className="profile-method"
                      type="button"
                      aria-pressed={!!method && frameKey(method) === frameKey(h.frame)}
                      onClick={() => setMethod(h.frame)}
                      title={h.frame.name}
                    >
                      <strong>{shortMethod(h.frame.name)}</strong>
                      <span>{h.frame.name}</span>
                    </button>
                    {h.frame.file && (
                      <small className="profile-source">
                        {h.frame.file}
                        {h.frame.line > 0 && `:${h.frame.line}`}
                      </small>
                    )}
                  </td>
                  <td>{formatProfileValue(h.self_value, series.unit)}</td>
                  <td>{formatProfileValue(h.inclusive_value, series.unit)}</td>
                  <td>
                    <div className="profile-share">
                      <span>{h.self_percent.toFixed(1)}%</span>
                      <div>
                        <i style={{ width: `${Math.max(0, Math.min(100, h.self_percent))}%` }} />
                      </div>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {!hotspots.length && (
          <p className="profile-no-matches">
            {search
              ? `No ranked methods match “${search}”. Search also highlights matching frames in the graph.`
              : "No ranked methods match this code scope."}
          </p>
        )}
      </div>
      {series.findings.length > 0 && (
        <div className="profile-insights">
          <h2>Reading this profile</h2>
          {series.findings.map((f, i) => (
            <article key={`${f.kind}:${i}`}>
              <Icon name={f.kind === "hotspot" ? "activity" : "warning"} />
              <div>
                <strong>{f.kind === "hotspot" ? "Concentrated work" : "Limited coverage"}</strong>
                <p>{f.evidence}</p>
                <p className="profile-muted">{f.suggestion}</p>
              </div>
            </article>
          ))}
        </div>
      )}
    </div>
  );
}
