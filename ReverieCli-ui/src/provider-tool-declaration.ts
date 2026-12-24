/** UI copy for the catalog claim; effective tool routing is neither inferred nor changed here. */
export function nvidiaToolCallingLabel(effective: boolean, declaration: unknown): string {
  if (declaration === null
    || typeof declaration !== "object"
    || !("source" in declaration)
    || declaration.source !== "provider_catalog"
    || !("supported" in declaration)
    || typeof declaration.supported !== "boolean") {
    return "工具：目录未声明";
  }
  if (!declaration.supported) return "工具：供应方声明不支持";
  return effective === true ? "工具：供应方声明支持" : "工具：供应方声明支持（当前不可用）";
}
