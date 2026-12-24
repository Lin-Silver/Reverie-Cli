/** Prevent an earlier write from landing after a newer choice in the same conversation. */
export class ModelWriteQueue {
  private readonly tails = new Map<string, Promise<void>>();

  has(owner: string): boolean {
    return this.tails.has(owner);
  }

  async run<T>(owner: string, write: () => Promise<T>): Promise<T> {
    const prior = this.tails.get(owner) ?? Promise.resolve();
    const operation = prior.then(write);
    const tail = operation.then(() => undefined, () => undefined);
    this.tails.set(owner, tail);
    try {
      return await operation;
    } finally {
      if (this.tails.get(owner) === tail) this.tails.delete(owner);
    }
  }
}
