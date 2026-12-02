import { useState } from "react";
import type { HeapTrendSeries } from "../../api/types";
import { HistoryRunLabel } from "../HistoryComparison";
import { SelectField } from "../SelectField";
import { bytes, change } from "./format";

export function DominatorHistory({ runs }: { runs: HeapTrendSeries["runs"] }) {
  const classes = [...new Set(runs.flatMap((r) => Object.keys(r.largest_retainers ?? {})))].sort();
  const [choice, setChoice] = useState("");
  if (!classes.length) return null;
  const name = classes.includes(choice) ? choice : classes[0];
  const retained = (run: HeapTrendSeries["runs"][number]) =>
    typeof run.largest_retainers?.[name] === "number" ? run.largest_retainers[name] : null;
  const baseline = retained(runs[0]);
  return (
    <section aria-label="Heap dominator history">
      <h3>Heap dominators across runs</h3>
      <p>
        Compare the largest reported object of the same class at shutdown. Objects in separate runs
        have separate identities.
      </p>
      <div className="profile-trend-scope">
        <SelectField
          label="Dominator class"
          value={name}
          options={classes.map((value) => ({ value, label: value }))}
          onChange={setChoice}
        />
      </div>
      <div className="profile-table profile-history-table">
        <table>
          <thead>
            <tr>
              <th>Run (oldest first)</th>
              <th>Retained size</th>
              <th>Change from baseline run</th>
            </tr>
          </thead>
          <tbody>
            {runs.map((run) => {
              const value = retained(run);
              const missing = run.largest_retainers
                ? "Outside reported objects"
                : "No dominator evidence";
              return (
                <tr key={run.run_id}>
                  <th scope="row">
                    <HistoryRunLabel run={run} />
                  </th>
                  <td>{value == null ? missing : bytes(value)}</td>
                  <td>{value == null || baseline == null ? "—" : change(value - baseline)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}
