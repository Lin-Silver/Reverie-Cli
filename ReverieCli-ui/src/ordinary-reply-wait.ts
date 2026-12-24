import type { LiveTurn } from "./types";

// Local display provenance only. Object spread retains this symbol property on
// live UI snapshots; JSON, transcript records and native request fields do not.
const receipt = Symbol("composer-reply-wait");
type MarkedTurn = LiveTurn & { [receipt]?: Readonly<{root:string; sessionId:string}> };
export function newComposerWaitReceipt(root: string, sessionId: string) { return { [receipt]: {root, sessionId} }; }

type WaitingRuntime = {
  running: boolean; live: LiveTurn | null; operation?: string; hostOwned?: boolean;
  stopRequested?: boolean; approval?: unknown; question?: unknown;
};
function waitingForText(turn: LiveTurn) {
  const request = (event: Record<string, unknown>) =>
    (event.event ?? event.type) === "model_request" && !event.tool_name;
  return Boolean(turn.userText) && !turn.resumed && !turn.stopped && !turn.error
    && !turn.attachments?.length && !turn.assistantText && !turn.reasoningText
    && turn.events.every(request) && (turn.segments ?? []).every(
      segment => segment.kind === "activity" && segment.events.every(request));
}

export function showComposerReplyWait(runtime: WaitingRuntime | undefined, shown: LiveTurn | null, root: string, sessionId: string): boolean {
  if (!runtime?.running || runtime.operation !== "prompt" || runtime.hostOwned || runtime.stopRequested
    || runtime.approval || runtime.question || !runtime.live || !shown) return false;
  const key = (shown as MarkedTurn)[receipt];
  return !!key && key === (runtime.live as MarkedTurn)[receipt] && key.root === root && key.sessionId === sessionId
    && !runtime.live.stopped && !runtime.live.error && waitingForText(shown);
}
