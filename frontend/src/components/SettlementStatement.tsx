import React from "react";

export interface SettlementStatementProps {
  /** URL or handler that triggers the settlement statement download. */
  onDownload: () => void;
  /** Optional label override; defaults to a descriptive accessible name. */
  label?: string;
  disabled?: boolean;
}

/**
 * Renders the settlement statement download control as a native button so it
 * is reachable via Tab, shows a visible focus indicator, and activates with
 * both Enter and Space.
 */
export function SettlementStatement({
  onDownload,
  label = "Download settlement statement",
  disabled = false,
}: SettlementStatementProps): JSX.Element {
  return (
    <button
      type="button"
      onClick={onDownload}
      disabled={disabled}
      aria-label={label}
      className="settlement-statement-download focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2"
    >
      {label}
    </button>
  );
}

export default SettlementStatement;
