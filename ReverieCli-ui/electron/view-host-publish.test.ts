
import { mkdir, mkdtemp, readdir, realpath, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, expect, it, vi } from "vitest";
import { ViewHost } from "./view-host";

vi.mock("node:fs/promises", { spy: true });
afterEach(() => vi.restoreAllMocks());

function gate<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(receiver => {resolve=receiver;});
  return {promise, resolve};
}
async function passiveDirs() {
  const root=await mkdtemp(path.join(tmpdir(),"passive-view-publish-"));
  const fixture = async (name: string) => {
    const dir=path.join(root,name);
    await mkdir(dir);
    await writeFile(path.join(dir,"index.html"),"<!doctype html><p>Local static fixture only.</p>");
    return realpath(dir);
  };
  return { root, old:await fixture("old"), new:await fixture("new"), separate:await fixture("separate") };
}

it("checks the captured owner and generation at publication without superseding an existing valid binding", async () => {
  const fixtures=await passiveDirs();
  const host=new ViewHost({root:fixtures.root});
  const arrived=gate<void>(), resume=gate<void>();
  const fsActual=await vi.importActual<typeof import("node:fs/promises")>("node:fs/promises");
  type ReadDir = typeof readdir;
  const wrapped = async (...args: Parameters<ReadDir>)=>{
    if (String(args[0]) === fixtures.old) { arrived.resolve(); await resume.promise; }
    return fsActual.readdir(...args);
  };
  vi.mocked(readdir).mockImplementation(wrapped as ReadDir);
  let selected={project:"owned-project",session:"owner-a",generation:1};
  const original={...selected};
  const note={viewId:"view-a",sessionId:"owner-a",revision:1};
  const oldGuard=vi.fn(()=>selected.project===original.project && selected.session===original.session && selected.generation===original.generation);
  const submitted=host.register({...note,directory:fixtures.old},oldGuard).catch(reason=>reason);
  await arrived.promise;
  expect(oldGuard).not.toHaveBeenCalled(); // the deliberately stalled read has not reached publication
  selected={...selected,generation:2};
  const available=await host.register({...note,directory:fixtures.new,revision:2},()=>selected.generation===2 && selected.session==="owner-a");
  const unrelated=await host.register({...note,directory:fixtures.separate,viewId:"view-other",sessionId:"owner-b"});
  resume.resolve();
  expect(await submitted).toEqual(expect.objectContaining({message:"View resolution expired before publication."}));
  expect(oldGuard).toHaveBeenCalledTimes(1);
  expect(host.bindings()).toEqual([available,unrelated]);
  expect(host.binding(available.token)).toBe(available);
  expect(host.binding(unrelated.token)).toBe(unrelated);
});



it("does not retain an already revoked owner root when the local directory check was delayed", async()=>{
  const fixtures=await passiveDirs();
  const host=new ViewHost({root:fixtures.separate});
  const stopped=gate<void>(), resume=gate<void>();
  const fsActual=await vi.importActual<typeof import("node:fs/promises")>("node:fs/promises");
  // A test-only delay on local metadata, never a new root permission source.
  const statMock=vi.mocked((await import("node:fs/promises")).stat);
  type Stat = typeof fsActual.stat;
  const wrapped=async(...args:Parameters<Stat>)=>{
    if(String(args[0])===fixtures.old){stopped.resolve();await resume.promise;}
    return fsActual.stat(...args);
  };
  statMock.mockImplementation(wrapped as Stat);
  let epoch=1;
  const generation=epoch;
  const owns=()=>generation===epoch;
  const old=host.allowRoot(fixtures.old,owns).catch(error=>error);
  await stopped.promise;
  epoch=2;
  resume.resolve();
  expect(await old).toEqual(expect.objectContaining({message:"View owner expired before retaining its root."}));
  await expect(host.register({viewId:"local-card",sessionId:"owner-a",directory:fixtures.old,revision:1})).rejects.toThrow("inside the managed artifact root");
  await host.allowRoot(fixtures.old,()=>epoch===2);
  const current=await host.register({viewId:"local-card",sessionId:"owner-a",directory:fixtures.old,revision:1},()=>epoch===2);
  expect(host.binding(current.token)).toBe(current);
});

