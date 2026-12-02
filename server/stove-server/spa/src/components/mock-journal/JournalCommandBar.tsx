import { formatDuration } from "../../utils/format";
import { LedgerCommandBar } from "../LedgerCommandBar";
import { LedgerSearch } from "../LedgerSearch";
import type { JournalStats } from "./model";

interface JournalCommandBarProps {
  stats: JournalStats;
  ambientCount: number;
  includeAmbient: boolean;
  search: string;
  onIncludeAmbientChange: (include: boolean) => void;
  onSearchChange: (search: string) => void;
  onJumpToIssue: () => void;
}

export function JournalCommandBar({
  stats,
  ambientCount,
  includeAmbient,
  search,
  onIncludeAmbientChange,
  onSearchChange,
  onJumpToIssue,
}: JournalCommandBarProps) {
  return (
    <LedgerCommandBar
      total={stats.all}
      unit="exchanges"
      issueCount={stats.issues}
      className="mock-command-bar"
      summary={
        <>
          <span>{stats.matchRate.kind === "rate" ? `${stats.matchRate.value}%` : "—"} matched</span>
          {stats.slowest.kind === "duration" && (
            <span>{formatDuration(stats.slowest.milliseconds)} slowest</span>
          )}
        </>
      }
      onJumpToIssue={onJumpToIssue}
    >
      {ambientCount > 0 && (
        <label className="ambient-toggle">
          <input
            className="stove-switch"
            type="checkbox"
            checked={includeAmbient}
            onChange={(event) => onIncludeAmbientChange(event.target.checked)}
          />
          Include ambient
          <strong>{ambientCount}</strong>
        </label>
      )}
      <LedgerSearch
        label="Search mock exchanges"
        placeholder="Search exchanges"
        value={search}
        onChange={onSearchChange}
      />
    </LedgerCommandBar>
  );
}
