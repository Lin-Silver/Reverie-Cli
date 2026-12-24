import { isDeepStrictEqual } from "node:util";
import path from "node:path";
import { samePath as sameWorkspacePath } from "./workspace-lifecycle";

// SQLite stores native canonical Windows paths; desktop journals use the selected paths.
const samePath = (left: string, right: string) =>
  sameWorkspacePath(path.toNamespacedPath(left), path.toNamespacedPath(right));

type JsonRecord = Record<string, unknown>;
type HostResume = { run: JsonRecord; review?: JsonRecord; abandoned?: JsonRecord[] };

export function acceptancePrompt(acceptance: unknown): string {
  return 'Verify this task against its acceptance conditions: '+String(acceptance)+'. Inspect the actual artifacts in the execution directory and tool evidence. For exact text, encoding or line-ending conditions, read the complete file with native file_ops read and inspect its byte size with file_ops info; line-numbered search snippets and creation acknowledgements are insufficient. Report unmet conditions. Return only a JSON object {"passed":true|false,"evidence":"specific observed evidence"}.';
}

export function hostResumeContract(runs: JsonRecord[], owner: JsonRecord): HostResume | undefined {
  const latest = runs.find(run => (run.request as JsonRecord)?._native_started === true);
  if (!latest) return undefined;
  const saved = latest.request as JsonRecord;
  if (saved.hostManaged !== false || typeof latest.id !== "string" || !latest.id.endsWith("-review")) return { run: latest };
  const parentId = latest.id.slice(0, -"-review".length);
  const parent = runs.find(run => run.id === parentId);
  const original = parent?.request as JsonRecord | undefined;
  if (!original?.hostManaged && !saved.acceptance) return { run: latest };
  const owned = (run: JsonRecord, request: JsonRecord) =>
    run.session_id === owner.sessionId && request.sessionId === owner.sessionId
    && request.assistantId === owner.assistantId
    && typeof request.projectRoot === "string" && typeof owner.projectRoot === "string"
    && samePath(request.projectRoot, owner.projectRoot);
  const executionMatches = (run: JsonRecord, request: JsonRecord) => {
    const execution = run.execution_root;
    // Recovery wrappers persist the retained root on the run before their native child starts.
    const reviewWrapper = run === parent && request._native_started !== true && request.hostManaged === true
      && request.prompt === undefined && request.message === undefined
      && typeof request.acceptanceResumeFrom === "string" && !!request.acceptanceResumeFrom
      && request.acceptanceResumeFrom === saved.acceptanceResumeFrom;
    const requested = request.executionRoot ?? (reviewWrapper ? saved.executionRoot : owner.projectRoot);
    return typeof execution === "string" && !!execution && typeof requested === "string" && !!requested && samePath(execution, requested);
  };
  const parentRecoverable = parent && original && (["interrupted", "verifying"].includes(String(parent.state))
    || parent.state === "running" && original._native_started !== true && original.prompt === undefined && original.message === undefined);
  if (!parent || !original || original.hostManaged !== true || !parentRecoverable
    || latest.state !== "interrupted" || original.runId !== parent.id || saved.runId !== latest.id
    || !owned(parent, original) || !owned(latest, saved)
    || !["prompt", "review"].includes(String(original.runType)) || saved.runType !== "review"
    || saved.promptAlreadySaved !== false || typeof original.acceptance !== "string" || !original.acceptance
    || saved.acceptance !== original.acceptance || saved.prompt !== acceptancePrompt(original.acceptance)
    || !parent.configuration || !isDeepStrictEqual(parent.configuration, original.configuration)
    || !isDeepStrictEqual(latest.configuration, saved.configuration)
    || !isDeepStrictEqual(latest.configuration, parent.configuration)
    || !executionMatches(parent, original) || !executionMatches(latest, saved)
    || !samePath(String(parent.execution_root), String(latest.execution_root))) {
    throw new Error("The interrupted acceptance review has no matching original host contract.");
  }
  const retainedRoot = String(parent.execution_root);
  const knownRoot = (value: unknown) => typeof value === "string" && !!value && (samePath(value, retainedRoot) || samePath(value, String(owner.projectRoot)));
  const abandoned = runs.slice(0, runs.indexOf(latest)).filter(run => {
    const request = run.request as JsonRecord | undefined;
    if (!request || owner.assistantId !== "aio") return false;
    const expected = { ...owner, configuration: parent.configuration, acceptance: original.acceptance, runType: original.runType,
      freshSession: false, runId: run.id, hostManaged: true, acceptanceResumeFrom: latest.id };
    const prepared: JsonRecord = { ...request, projectRoot: owner.projectRoot };
    delete prepared.executionRoot;
    return ["queued", "running", "paused"].includes(String(run.state)) && owned(run, request)
      && isDeepStrictEqual(prepared, expected) && isDeepStrictEqual(run.configuration, parent.configuration)
      && knownRoot(run.execution_root) && (request.executionRoot === undefined || knownRoot(request.executionRoot));
  });
  return { run: parent, review: latest, abandoned };
}
