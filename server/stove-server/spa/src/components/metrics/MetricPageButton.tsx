export const METRIC_PAGE_SIZE = 100;
export function MetricPageButton({
  unit,
  remaining,
  onClick,
}: {
  unit: "metrics" | "series";
  remaining: number;
  onClick: () => void;
}) {
  if (remaining <= 0) return null;
  return (
    <button type="button" className="profile-button" onClick={onClick}>
      Show more {unit} ({remaining} remaining)
    </button>
  );
}
