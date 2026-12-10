import type { ProfileSeries } from "../../api/types";
import { formatProfileValue, frameKey, profileLabel, shortMethod } from "../../utils/profiles";

type Survival = NonNullable<ProfileSeries["survival"]>;

/** What a surviving recording still shows at each allocation site, next to everything allocated there. */
export function SurvivingAllocations({ survival }: { survival: Survival }) {
  const what = survival.unit === "bytes" ? "bytes" : "objects";
  return (
    <div className="profile-hotspots">
      <div className="profile-explorer-heading">
        <div>
          <h2>
            Surviving allocations <span className="profile-count">{survival.sites.length}</span>
          </h2>
          <p>
            What the latest {profileLabel(survival.surviving_metric).toLowerCase()} recording still
            shows at each allocation site, next to all {what} allocated there in these recordings. A
            high surviving share points to retention; a low share with large totals points to
            short-lived allocations.
          </p>
        </div>
      </div>
      {survival.sites.length === 0 ? (
        <p className="profile-no-matches">No allocation site in this scope has surviving values.</p>
      ) : (
        <div className="profile-table profile-memory-table">
          <table>
            <thead>
              <tr>
                <th scope="col">Allocation site</th>
                <th scope="col">Surviving</th>
                <th scope="col">Allocated</th>
                <th scope="col">Surviving share</th>
              </tr>
            </thead>
            <tbody>
              {survival.sites.map((site) => (
                <tr key={frameKey(site.frame)}>
                  <td>
                    <code>{shortMethod(site.frame.name)}</code>
                    <small className="profile-source">{site.frame.name}</small>
                  </td>
                  <td>{formatProfileValue(site.surviving_value, survival.unit)}</td>
                  <td>{formatProfileValue(site.allocated_value, survival.unit)}</td>
                  <td>
                    {site.surviving_percent == null
                      ? "Not allocated in this window"
                      : `${site.surviving_percent.toFixed(1)}%`}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
