import { Layers } from "lucide-react";

export interface DiffStatBadgeProps {
  additions: number;
  deletions: number;
  unknown?: boolean;
  unknownLabel?: string;
  prefix?: string;
  compact?: boolean;
  className?: string;
  title?: string;
  ariaLabel?: string;
  onClick?: () => void;
}

export function DiffStatBadge({
  additions,
  deletions,
  unknown = false,
  unknownLabel = "—",
  prefix = "",
  compact = false,
  className = "",
  title,
  ariaLabel,
  onClick,
}: DiffStatBadgeProps) {
  const classes = [
    "diff-stat-badge",
    compact ? "compact" : "",
    onClick ? "interactive" : "",
    className,
  ]
    .filter(Boolean)
    .join(" ");

  const formattedAdditions = additions.toLocaleString("en-US", { useGrouping: false });
  const formattedDeletions = deletions.toLocaleString("en-US", { useGrouping: false });
  const computedLabel = ariaLabel ?? (unknown
    ? unknownLabel
    : `${prefix}+${formattedAdditions} −${formattedDeletions}`);

  const content = (
    <>
      <Layers className="diff-stat-icon" size={compact ? 12 : 14} aria-hidden="true" />
      {unknown ? (
        <span className="diff-stat-unknown">{unknownLabel}</span>
      ) : (
        <>
          {prefix && <span className="diff-stat-prefix">{prefix}</span>}
          <b className="diff-stat-add">+{formattedAdditions}</b>
          <i className="diff-stat-del">−{formattedDeletions}</i>
        </>
      )}
    </>
  );

  if (onClick) {
    return (
      <button
        type="button"
        className={classes}
        title={title}
        aria-label={computedLabel}
        onClick={onClick}
      >
        {content}
      </button>
    );
  }

  return (
    <span className={classes} title={title} aria-label={computedLabel}>
      {content}
    </span>
  );
}
