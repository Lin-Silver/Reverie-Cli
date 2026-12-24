/** Only reports the provenance already supplied by the desktop build manifest.
 * This does not verify the current source tree, native kernel, or running binary.
 */
export function formatDesktopBuildProvenance(value: unknown, language: string) {
  const build = value !== null && typeof value === "object" && !Array.isArray(value)
    ? value as Record<string, unknown> : {};
  const english = language === "en-US";
  const source = typeof build.source_sha === "string" && /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/i.test(build.source_sha)
    ? build.source_sha : english ? "Unknown" : "未知";
  const state = build.source_dirty === true
    ? english ? "Uncommitted changes recorded at build" : "构建时记录存在未提交修改"
    : build.source_dirty === false
      ? english ? "No uncommitted changes recorded at build" : "构建时记录无未提交修改"
      : english ? "Build-time source state unknown" : "构建时源码状态未知";
  return {label:english ? "Desktop build recorded source" : "界面构建记录的源码",source,state};
}