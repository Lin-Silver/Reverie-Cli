import { mkdtemp, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { assertCoreResponse } from "./core-actions";

export type SessionExportRequest = {
  projectRoot: string;
  sessionId: string;
  assistantId?: "aio";
  format: "markdown" | "json";
};
export type SessionExportResult = { directory: string; files: string[]; messageCount: number; revision: number };

export async function saveSessionExport(
  request: SessionExportRequest,
  chooseDirectory: () => Promise<string | null>,
  load: (owner: SessionExportRequest) => Promise<unknown>,
): Promise<SessionExportResult | null> {
  if (!request || typeof request.projectRoot !== "string" || !request.projectRoot ||
      typeof request.sessionId !== "string" || !request.sessionId ||
      !["markdown", "json"].includes(request.format) ||
      (request.assistantId !== undefined && request.assistantId !== "aio")) {
    throw new Error("A session export requires a project, conversation, valid assistant and format.");
  }
  const owner: SessionExportRequest = {
    projectRoot: request.projectRoot, sessionId: request.sessionId, format: request.format,
    ...(request.assistantId === "aio" ? { assistantId: "aio" as const } : {}),
  };
  const destination = await chooseDirectory();
  if (!destination) return null;
  const snapshot = assertCoreResponse("exportSession", await load(owner));
  if (!Array.isArray(snapshot.companions) || !Number.isSafeInteger(snapshot.message_count) ||
      Number(snapshot.message_count) < 0 || !Number.isSafeInteger(snapshot.revision) || Number(snapshot.revision) < 0) {
    throw new Error("Invalid session export metadata.");
  }
  const names = new Set<string>();
  const files = [{ filename: snapshot.filename, content: snapshot.content }, ...snapshot.companions].map(file => {
    const filename: unknown = file?.filename;
    if (typeof filename !== "string" || !filename || filename === "." || filename === ".." ||
        /[<>:"/\\|?*\x00-\x1f]|[. ]$/.test(filename) || /^(con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/i.test(filename)) {
      throw new Error("Invalid session export filename.");
    }
    if (names.has(filename.toLowerCase())) throw new Error("Duplicate session export filename.");
    names.add(filename.toLowerCase());
    if (typeof file.content !== "string") throw new Error("Invalid session export content.");
    return { filename, content: file.content as string };
  });
  const directory = await mkdtemp(path.join(destination, "reverie-export-"));
  try {
    for (const file of files) await writeFile(path.join(directory, file.filename), file.content, { encoding: "utf8", flag: "wx", mode: 0o600 });
  } catch (error) {
    try { await rm(directory, { recursive: true, force: true }); }
    catch (cleanupError) { throw new Error(`Export failed: ${String(error)}. Incomplete bundle remains at ${directory}: ${String(cleanupError)}`); }
    throw error;
  }
  return { directory, files: files.map(file => file.filename), messageCount: Number(snapshot.message_count), revision: Number(snapshot.revision) };
}
