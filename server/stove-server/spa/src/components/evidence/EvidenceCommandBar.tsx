import { LedgerCommandBar } from "../LedgerCommandBar";
import { LedgerFilterButton } from "../LedgerFilterButton";
import { LedgerSearch } from "../LedgerSearch";
import type { EvidenceFilter } from "./model";

interface EvidenceCommandBarProps {
  total: number;
  issueCount: number;
  filter: EvidenceFilter;
  search: string;
  onFilterChange: (filter: EvidenceFilter) => void;
  onSearchChange: (search: string) => void;
  onJumpToIssue: () => void;
}

export function EvidenceCommandBar({
  total,
  issueCount,
  filter,
  search,
  onFilterChange,
  onSearchChange,
  onJumpToIssue,
}: EvidenceCommandBarProps) {
  return (
    <LedgerCommandBar
      total={total}
      unit="events"
      issueCount={issueCount}
      onJumpToIssue={onJumpToIssue}
    >
      <fieldset className="ledger-filter-group">
        <legend className="sr-only">Filter evidence</legend>
        <LedgerFilterButton
          active={filter === "all"}
          count={total}
          label="All"
          onClick={() => onFilterChange("all")}
        />
        <LedgerFilterButton
          active={filter === "issues"}
          count={issueCount}
          label="Needs attention"
          onClick={() => onFilterChange("issues")}
        />
      </fieldset>
      <LedgerSearch label="Search evidence" value={search} onChange={onSearchChange} />
    </LedgerCommandBar>
  );
}
