import type { RefreshScope } from "../api/dashboard-refresh";
import { Icon } from "../components/Icon";
import { refreshSeconds, useDashboardRefresh } from "../hooks/useDashboardRefresh";

export function RefreshControls({ scope }: { scope: RefreshScope }) {
  const { seconds, refreshing, refreshNow, setSeconds } = useDashboardRefresh(scope);
  return (
    <fieldset className="stove-refresh-controls" aria-label="Dashboard refresh">
      <button
        type="button"
        className="stove-topbar-link stove-focus-ring"
        aria-label="Refresh now"
        title="Refresh now"
        disabled={refreshing}
        onClick={refreshNow}
      >
        <Icon name="refresh" />
        <span>Refresh now</span>
      </button>
      <select
        className="stove-focus-ring"
        aria-label="Auto-refresh interval"
        title="Auto-refresh interval"
        value={seconds}
        onChange={(event) => {
          const value = refreshSeconds.find((s) => String(s) === event.target.value);
          if (value !== undefined) setSeconds(value);
        }}
      >
        {refreshSeconds.map((s) => (
          <option key={s} value={s}>
            {s ? `${s}s` : "Off"}
          </option>
        ))}
      </select>
    </fieldset>
  );
}
