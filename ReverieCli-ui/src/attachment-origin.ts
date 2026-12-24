/** Read-only descriptions of a returned attachment. No filesystem or policy decisions. */
type ReportedOrigin = { kind?: unknown; status?: unknown; version?: unknown; error?: unknown };

function reportedReady(item: ReportedOrigin): boolean {
  return item.status === "ready" && (item.error == null || item.error === "");
}

export function attachmentOriginLabel(item: ReportedOrigin): string {
  if (item.kind === "reference") return "工作区引用";
  if (item.kind === "copy") return reportedReady(item) ? "附件副本" : "副本未确认";
  return "附件类型未确认";
}

export function attachmentOriginHint(item: ReportedOrigin | null | undefined, previewError = false): string {
  if (item?.kind === "reference") return reportedReady(item) && !previewError ? "发送时读取当前文件" : "工作区引用";
  if (item?.kind !== "copy") return "附件类型未确认";
  return !previewError && reportedReady(item) && typeof item.version === "string" && item.version.trim() !== ""
    ? "已记录导入版本" : "导入版本未确认";
}
