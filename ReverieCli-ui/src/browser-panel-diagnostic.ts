type ActionFailure = Readonly<{ operation: string; message: string }>;

export function formatBrowserActionFailure(
  selectedError: ActionFailure | undefined,
  failedLabel: string,
  reloadLabel: string,
): string {
  if (!selectedError) return "";
  // A recorded rejection remains a rejection even without host detail.
  // Keep every nonempty host message verbatim for the existing error display.
  const detail = selectedError.message.trim() ? selectedError.message : "";
  if (selectedError.operation === "reload") {
    return reloadLabel + " · " + failedLabel + (detail ? ": " + detail : "");
  }
  return detail || failedLabel;
}


export function formatBrowserPlacementFailure(
  message: string | null, shownActionMessage: string | undefined, noDetail: string,
): string {
  if (message === null) return "";
  // A rejected display request is evidence of a failure even without host detail.
  if (!message.trim()) return noDetail;
  return message === shownActionMessage ? "" : message;
}
