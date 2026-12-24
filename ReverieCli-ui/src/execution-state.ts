import { normalizeProjectRoot } from "./drafts";
import type { StructuredDraft } from "./drafts";

export interface QueuedMessage extends StructuredDraft { id: string; projectRoot: string; sessionId: string;assistantId?:'aio'; createdAt: number; configuration?: Record<string, unknown>; configurationRevision?: number }
export function ownerKey(root: string, sessionId: string,assistantId?:'aio'): string { return `${assistantId==='aio'?'assistant:aio':normalizeProjectRoot(root)}:${sessionId}`; }
// A successful turn can outlive a failed queue write. Keep only its ID,
// including across reloads when storage still accepts a small separate write.
const completedHeads = new Map<string, string>();
const completionKey = (key: string) => "reverie.queue.completed.v1:" + key;
export function rememberCompletedHead(key: string, messageId: string) {
  completedHeads.set(key, messageId);
  try { localStorage.setItem(completionKey(key), messageId); } catch { /* In-memory guard remains active. */ }
}
// An unreadable queue must not turn into an empty array that the next write
// can silently replace. The owner pauses dispatch and retains the original bytes.
export function loadQueue(root: string, id: string, assistantId?: 'aio'): QueuedMessage[] {
  const key = ownerKey(root, id, assistantId);
  const queue: QueuedMessage[] = JSON.parse(localStorage.getItem("reverie.queue.v1:" + key) ?? "[]");
  const ids = new Set<string>();
  if (!Array.isArray(queue)) throw new Error("Invalid message queue.");
  for (const item of queue) {
    if (!item || typeof item.id !== "string" || !item.id || ids.has(item.id)
        || item.sessionId !== id || item.assistantId !== assistantId || typeof item.projectRoot !== "string"
        || !item.projectRoot || ownerKey(item.projectRoot, item.sessionId, item.assistantId) !== key
        || typeof item.text !== "string" || !Array.isArray(item.attachments)
        || item.attachments.some(file => !file || typeof file.name !== "string" || typeof file.relativePath !== "string")) {
      throw new Error("Invalid queued message.");
    }
    ids.add(item.id);
  }
  const completed = completedHeads.get(key) ?? localStorage.getItem(completionKey(key));
  return completed ? queue.filter(item => item.id !== completed) : queue;
}
export function saveQueue(root: string, id: string, queue: QueuedMessage[],assistantId?:'aio'): string {
  const key = ownerKey(root, id, assistantId);
  try { localStorage.setItem("reverie.queue.v1:" + key, JSON.stringify(queue)); }
  catch (error) { return error instanceof Error ? error.message : String(error); }
  completedHeads.delete(key);
  try { localStorage.removeItem(completionKey(key)); } catch { /* The updated queue no longer contains that ID. */ }
  return "";
}
