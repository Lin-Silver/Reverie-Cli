import path from "node:path";
import { randomUUID } from "node:crypto";

export interface ViewInstance {
  projectRoot: string; sessionId: string; viewId: string; revision: number;
  /** Canonical kernel-owned store identity, not the selected interaction workspace. */
  storageScope?: string;
  bindingToken?: string;
}
type ReadRequest = Readonly<{viewId:string; sessionId?:string; revision?:number; projectHint?:string}>;
export type ViewReadTicket = Readonly<{request:ReadRequest; sequence:number; generation:number}>;
type ReadGroup = {
  pending:Map<ViewReadTicket,{claimed?:ViewInstance}>;
  hints:Map<string,number>;
  authoritative:Map<string,number>;
};

function normalizedRoot(value: string): string {
  const root = path.resolve(value);
  return process.platform === "win32" ? root.toLowerCase() : root;
}
const hintedSlot = (root: string, session: string) => JSON.stringify([normalizedRoot(root), session]);

/** Host-owned leases. Frame-supplied identity can only match, never replace, a binding. */
export class ViewInstances {
  constructor(private readonly onRevoke?: (interactionId: string) => void) {}

  private entries = new Map<string, ViewInstance>();
  // Floors are needed only while a request for this view can still complete late.
  private reads = new Map<string, ReadGroup>();
  private readSequence = 0;
  generation = 0;
  private selectedSession = "";

  reserveRead(request: ReadRequest): ViewReadTicket {
    const ticket = Object.freeze({ request:Object.freeze({...request}), sequence:++this.readSequence, generation:this.generation });
    const group:ReadGroup = this.reads.get(request.viewId) ??
      {pending:new Map(), hints:new Map(), authoritative:new Map()};
    this.reads.set(request.viewId, group);
    group.pending.set(ticket, {});
    if (request.projectHint && request.sessionId) {
      group.hints.set(hintedSlot(request.projectHint, request.sessionId), ticket.sequence);
    }
    return ticket;
  }

  private static slot({projectRoot, storageScope, sessionId, viewId}: ViewInstance): string {
    return JSON.stringify([normalizedRoot(storageScope ?? projectRoot), sessionId, viewId]);
  }

  isCurrentRead(ticket: ViewReadTicket): boolean {
    if (this.generation !== ticket.generation) return false;
    const group = this.reads.get(ticket.request.viewId);
    const pending = group?.pending.get(ticket);
    if (!group || !pending) return false;
    const session = pending.claimed?.sessionId ?? ticket.request.sessionId;
    if (session && ticket.request.projectHint &&
      (group.hints.get(hintedSlot(ticket.request.projectHint, session)) ?? 0) > ticket.sequence) return false;
    return !pending.claimed || (group.authoritative.get(ViewInstances.slot(pending.claimed)) ?? 0) <= ticket.sequence;
  }

  claimRead(ticket: ViewReadTicket, owner: ViewInstance): void {
    if (!this.isCurrentRead(ticket)) throw new Error("View resolution expired or was superseded.");
    const {viewId, sessionId, revision, projectHint} = ticket.request;
    if (owner.viewId !== viewId || (sessionId !== undefined && owner.sessionId !== sessionId)
        || (revision !== undefined && owner.revision !== revision)) {
      throw new Error("Resolved view does not match the reserved owner and revision.");
    }
    const group = this.reads.get(viewId)!;
    const pending = group.pending.get(ticket)!;
    const slot = ViewInstances.slot(owner);
    const hint = projectHint ? hintedSlot(projectHint, owner.sessionId) : undefined;
    if (pending.claimed || (group.authoritative.get(slot) ?? 0) > ticket.sequence ||
        (hint !== undefined && (group.hints.get(hint) ?? 0) > ticket.sequence)) {
      throw new Error("View resolution expired or was superseded.");
    }
    pending.claimed = {...owner};
    group.authoritative.set(slot, ticket.sequence);
    if (hint !== undefined) group.hints.set(hint, ticket.sequence);
  }

  commitRead(ticket: ViewReadTicket, ref: ViewInstance): string {
    if (!this.isCurrentRead(ticket)) throw new Error("View resolution expired or was superseded.");
    const claimed = this.reads.get(ticket.request.viewId)?.pending.get(ticket)?.claimed;
    if (!claimed || ViewInstances.slot(claimed) !== ViewInstances.slot(ref) ||
        normalizedRoot(claimed.projectRoot) !== normalizedRoot(ref.projectRoot) || claimed.revision !== ref.revision) {
      throw new Error("Resolved view does not match the reserved owner and revision.");
    }
    const lease = this.register(ref);
    this.finishRead(ticket);
    return lease;
  }

  finishRead(ticket: ViewReadTicket): void {
    const key = ticket.request.viewId;
    const group = this.reads.get(key);
    if (group?.pending.delete(ticket) && !group.pending.size) this.reads.delete(key);
  }

  bindingForSlot(ref: ViewInstance): string | undefined {
    const key = ViewInstances.slot(ref);
    return [...this.entries.values()].find(value => ViewInstances.slot(value) === key)?.bindingToken;
  }

  ownsBinding(id: string, token: string): boolean {
    return this.entries.get(id)?.bindingToken === token;
  }

  selectSession(sessionId: string): boolean {
    if (this.selectedSession === sessionId) return false;
    this.clear(); this.selectedSession = sessionId;
    return true;
  }

  register(ref: ViewInstance): string {
    if (!this.selectedSession) this.selectedSession = ref.sessionId;
    const key = ViewInstances.slot(ref);
    for (const [id, entry] of this.entries) if (ViewInstances.slot(entry) === key) this.revoke(id);
    const id = randomUUID();
    this.entries.set(id, { ...ref });
    return id;
  }

  require(payload: Record<string, unknown>): ViewInstance {
    const ref = this.entries.get(String(payload.interactionId || ""));
    if (!ref || payload.sessionId !== ref.sessionId || payload.viewId !== ref.viewId || payload.revision !== ref.revision) {
      throw new Error("View instance expired or belongs to another session/revision. Reload the view.");
    }
    return ref;
  }

  revoke(id: string): ViewInstance | undefined {
    const ref = this.entries.get(id);
    if (this.entries.delete(id)) this.onRevoke?.(id);
    return ref;
  }

  clear(): void {
    for (const id of this.entries.keys()) this.revoke(id);
    this.reads.clear();
    this.selectedSession = "";
    this.generation += 1;
  }
}
