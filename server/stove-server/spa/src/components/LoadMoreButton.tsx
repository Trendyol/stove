import { Icon } from "./Icon";

export function LoadMoreButton({
  label,
  loadingLabel,
  busy,
  onClick,
}: {
  label: string;
  loadingLabel: string;
  busy: boolean;
  onClick: () => void;
}) {
  return (
    <button
      className="stove-load-more stove-focus-ring"
      type="button"
      disabled={busy}
      onClick={onClick}
    >
      <Icon name="chevron" className="stove-load-caret" />
      {busy ? loadingLabel : label}
    </button>
  );
}
