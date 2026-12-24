import type { TerminalRecord } from "../electron/session-workspace";

export type MarkdownCommandLanguage = "bash" | "sh" | "powershell" | "cmd" | "python" | "javascript";
export interface MarkdownCommandOwner { projectRoot: string; sessionId: string; assistantId?: "aio" }
export interface MarkdownCommandRequest extends MarkdownCommandOwner {
  requestId: string;
  language: MarkdownCommandLanguage;
  code: string;
}
export interface MarkdownCommandResult extends MarkdownCommandOwner {
  requestId: string;
  status: "submitted";
  language: MarkdownCommandLanguage;
  reused: boolean;
  terminal: TerminalRecord & Pick<MarkdownCommandRequest, "requestId" | "language">;
}
export interface MarkdownCommandNotStarted extends MarkdownCommandOwner {
  requestId: string;
  status: "not-started";
  language: MarkdownCommandLanguage;
  error: string;
}
export class MarkdownCommandNotStartedError extends Error {
  constructor(message: string) { super(message); this.name = "MarkdownCommandNotStartedError"; }
}
export interface MarkdownTerminalSelection { owner: MarkdownCommandOwner; terminal: TerminalRecord }

const languages: Record<string, MarkdownCommandLanguage> = {
  bash: "bash", sh: "sh", powershell: "powershell", pwsh: "powershell",
  cmd: "cmd", bat: "cmd", batch: "cmd", python: "python", py: "python",
  javascript: "javascript", js: "javascript",
};
export const commandLanguage = (label: string): MarkdownCommandLanguage | undefined =>
  Object.hasOwn(languages, label.toLowerCase()) ? languages[label.toLowerCase()] : undefined;
const projectKey = (value: string) => /^(?:[a-z]:[\\/]|\\\\)/i.test(value)
  ? value.replace(/\\/g, "/").replace(/^\/\/\?\/(?=[a-z]:\/)/i, "").replace(/\/+$/, "").toLowerCase() : value;
export const sameCommandProject = (left: string, right: string) => projectKey(left) === projectKey(right);
export const sameCommandOwner = (left: MarkdownCommandOwner, right: MarkdownCommandOwner) =>
  sameCommandProject(left.projectRoot, right.projectRoot) && left.sessionId === right.sessionId && left.assistantId === right.assistantId;

export function replyCommandOwner(session: { id: string; metadata: Record<string, unknown> } | null, viewed: MarkdownCommandOwner | null): MarkdownCommandOwner | undefined {
  const root = session?.metadata.workspace_path;
  const assistantId = session?.metadata.assistant_id;
  if (assistantId != null && assistantId !== "aio") return;
  if (!session?.id || typeof root !== "string" || !root || !viewed) return;
  const owner: MarkdownCommandOwner = { projectRoot: root, sessionId: session.id,
    ...(session.metadata.assistant_id === "aio" ? { assistantId: "aio" as const } : {}),
  };
  // Keep the selected workspace path for IPC even when native metadata uses a drive prefix.
  return sameCommandOwner(owner, viewed) ? { ...owner, projectRoot: viewed.projectRoot } : undefined;
}

export async function submitMarkdownCommand(request: MarkdownCommandRequest): Promise<MarkdownCommandResult> {
  const response = await window.reverie.workbench("terminal-run-block", { ...request }) as unknown;
  if (response && typeof response === "object" && "status" in response && response.status === "not-started") {
    const failure = response as MarkdownCommandNotStarted;
    if (failure.requestId === request.requestId && failure.language === request.language
      && typeof failure.error === "string" && sameCommandOwner(request, failure)) {
      throw new MarkdownCommandNotStartedError(failure.error);
    }
  }
  const result = response as MarkdownCommandResult;
  if (!result || result.status !== "submitted" || result.requestId !== request.requestId
    || result.language !== request.language || typeof result.reused !== "boolean"
    || !sameCommandOwner(request, result) || !result.terminal?.id
    || result.terminal.requestId !== request.requestId || result.terminal.language !== request.language
    || !sameCommandOwner(request, result.terminal)) {
    throw new Error("命令提交结果与回复归属不一致，请核对终端。");
  }
  return result;
}

export function showMarkdownTerminal(owner: MarkdownCommandOwner, terminal?: TerminalRecord) {
  window.dispatchEvent(new CustomEvent("reverie:workbench", { detail: {
    tab: "session", sessionTab: "terminal", commandOwner: owner,
    ...(terminal ? { terminalSelection: { owner, terminal } satisfies MarkdownTerminalSelection } : {}),
  } }));
}
