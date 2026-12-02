import type { ReactNode } from "react";

export function LedgerCommandBar({
  total,
  unit,
  issueCount,
  onJumpToIssue,
  summary,
  className,
  children,
}: {
  total: number;
  unit: string;
  issueCount: number;
  onJumpToIssue: () => void;
  summary?: ReactNode;
  className?: string;
  children: ReactNode;
}) {
  return (
    <header className={className ? `ledger-command-bar ${className}` : "ledger-command-bar"}>
      <div className="ledger-command-summary">
        <strong>{total}</strong> {unit}
        {issueCount > 0 && (
          <span className="is-issue">
            <i>!</i>
            {issueCount} {issueCount === 1 ? "needs" : "need"} attention
          </span>
        )}
        {summary}
      </div>
      <div className="ledger-command-actions">
        {issueCount > 0 && (
          <button type="button" className="ledger-jump-button" onClick={onJumpToIssue}>
            <span />
            Jump to first issue
          </button>
        )}
        {children}
      </div>
    </header>
  );
}
