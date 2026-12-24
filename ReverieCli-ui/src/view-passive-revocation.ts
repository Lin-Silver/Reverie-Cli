
/** Passive, in-memory state owned by the existing top-renderer project presentation.
 * No callbacks here can send a request or grant interaction capability. */
export type PassiveStamp = { bridgeIncarnation: string; generation: number };
type Cutoff = { bridgeIncarnation: string; closedThrough: number };
type Entry = { stamp: PassiveStamp | null; pending: object | null; closedWhilePending: Cutoff | null; blocked: boolean };
const MAX_OWNERS = 512;
const MAX_LINEAGES = 16;

export class PassiveViewRevocation {
  private entries = new Map<string, Entry>();
  private floors = new Map<string, number>();
  private listeners = new Map<string, Set<() => void>>();
  private knownLineage: string | null = null;
  private saturated = false;
  private badLineageCount = false;

  private entry(key: string, explicit = false): Entry | undefined {
    const known = this.entries.get(key);
    if (known) return known;
    if (this.entries.size >= MAX_OWNERS) this.saturated = true;
    if (this.saturated && !explicit) return undefined;
    if (this.entries.size >= MAX_OWNERS) {
      // Never evict the registry of a mounted panel or an unsettled read.
      const dormant = [...this.entries].find(([owner, value]) => !this.listeners.has(owner) && !value.pending);
      if (!dormant) return undefined;
      this.entries.delete(dormant[0]);
    }
    const created: Entry = { stamp: null, pending: null, closedWhilePending: null, blocked: false };
    this.entries.set(key, created);
    return created;
  }

  blocked(key: string): boolean { return this.entries.get(key)?.blocked ?? this.saturated; }
  requiresManualRead(key: string): boolean { return this.blocked(key) || this.badLineageCount || !!this.entries.get(key)?.closedWhilePending; }
  watch(key: string, callback: () => void): () => void {
    const listeners = this.listeners.get(key) ?? new Set<() => void>();
    this.listeners.set(key, listeners);
    listeners.add(callback);
    return () => {
      listeners.delete(callback);
      if (!listeners.size) this.listeners.delete(key);
    };
  }
  permitUserRead(key: string): boolean {
    const entry = this.entry(key, true);
    if (!entry || this.badLineageCount) return false;
    entry.blocked = false;
    entry.closedWhilePending = null;
    entry.pending = null;
    return true;
  }
  beginRead(key: string): object | null {
    const entry = this.entry(key);
    if (!entry || entry.blocked || entry.closedWhilePending || this.badLineageCount) return null;
    entry.pending = {};
    entry.closedWhilePending = null;
    return entry.pending;
  }
  expired(stamp: PassiveStamp | null): boolean {
    return !!stamp && (this.badLineageCount || stamp.generation <= (this.floors.get(stamp.bridgeIncarnation) ?? 0));
  }

  settle(key: string, ticket: object, stamp: PassiveStamp | null, rejected: boolean): boolean {
    const entry = this.entries.get(key);
    const expired = this.expired(stamp);
    if (!entry || entry.pending !== ticket) return expired;
    entry.pending = null;
    const noticed = entry.closedWhilePending;
    entry.closedWhilePending = null;
    if (expired || (noticed && (rejected || !stamp))) {
      this.withdraw(key, entry);
      return true;
    }
    if (!rejected && stamp && !entry.blocked) {
      this.knownLineage ??= stamp.bridgeIncarnation;
      entry.stamp = stamp;
    }
    return entry.blocked;
  }

  /** Consumed solely from the preexisting top-window preload onEvent path. */
  acceptMainNotice(raw: Record<string, unknown>): void {
    const { type, bridgeIncarnation, closedThrough, reason } = raw;
    if (type !== "desktop.view-bridge-closed"
        || (reason !== "closed" && reason !== "exited" && reason !== "restarted")
        || typeof bridgeIncarnation !== "string" || !bridgeIncarnation || bridgeIncarnation.length > 128
        || typeof closedThrough !== "number" || !Number.isSafeInteger(closedThrough) || closedThrough <= 0
        || Object.keys(raw).length !== 4 || closedThrough <= (this.floors.get(bridgeIncarnation) ?? 0)) return;
    if (!this.floors.has(bridgeIncarnation) && this.floors.size >= MAX_LINEAGES) {
      this.badLineageCount = true;
      for (const [key, entry] of this.entries) this.withdraw(key, entry);
      return;
    }
    this.floors.set(bridgeIncarnation, closedThrough);
    for (const [key, entry] of this.entries) {
      const stamp = entry.stamp;
      if (entry.pending && (!stamp ? !this.knownLineage || this.knownLineage === bridgeIncarnation
        : stamp.bridgeIncarnation === bridgeIncarnation && stamp.generation <= closedThrough)) {
        entry.closedWhilePending = { bridgeIncarnation, closedThrough };
      }
      if (stamp?.bridgeIncarnation === bridgeIncarnation && stamp.generation <= closedThrough) this.withdraw(key, entry);
    }
  }
  private withdraw(key: string, entry: Entry) {
    if (entry.blocked) return;
    entry.blocked = true;
    entry.stamp = null;
    for (const cb of this.listeners.get(key) ?? []) cb();
  }
}

