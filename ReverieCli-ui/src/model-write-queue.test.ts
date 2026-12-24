import { describe, expect, it, vi } from "vitest";
import { ModelWriteQueue } from "./model-write-queue";

function deferred<T>() {
  let resolve!: (value: T) => void, reject!: (reason: Error) => void;
  const promise = new Promise<T>((ok, fail) => { resolve=ok; reject=fail; });
  return { promise, resolve, reject };
}

describe("ModelWriteQueue", () => {
  it("keeps writes for one conversation in click order and other conversations independent", async () => {
    const q=new ModelWriteQueue(), first=deferred<string>(), last=deferred<string>();
    const writeA=vi.fn(()=>first.promise), writeB=vi.fn(()=>last.promise);
    const a=q.run("one",writeA), b=q.run("one",writeB);
    expect(q.has("one")).toBe(true);
    expect(writeB).not.toHaveBeenCalled();
    expect(await q.run("other",async()=>"other")).toBe("other");
    first.resolve("old");
    expect(await a).toBe("old");
    await vi.waitFor(()=>expect(writeB).toHaveBeenCalledOnce());
    expect(q.has("one")).toBe(true);
    last.resolve("new");
    expect(await b).toBe("new");
    expect(q.has("one")).toBe(false);
  });

  it("does not strand the newer settings write after an older failure", async () => {
    const q=new ModelWriteQueue(), first=deferred<void>();
    const a=q.run("one",()=>first.promise), b=q.run("one",async()=>"new");
    const err=expect(a).rejects.toThrow("unavailable");
    first.reject(new Error("unavailable"));
    await err;
    expect(await b).toBe("new");
    expect(q.has("one")).toBe(false);
  });
});
