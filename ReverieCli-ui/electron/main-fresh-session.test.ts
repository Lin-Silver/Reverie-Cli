import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import path from "node:path";
import { isDeepStrictEqual } from "node:util";
import { describe, expect, it, vi } from "vitest";
import { samePath } from "./workspace-lifecycle";
import { acceptancePrompt, hostResumeContract } from "./host-resume";

const source = readFileSync(new URL("./main.ts", import.meta.url), "utf8").replace(/\r\n/g, "\n");
const start = source.indexOf('  if (["runPrompt", "resumePrompt", "callViewTool"].includes(action)) {');
const end = source.indexOf('  if (action === "resolveApproval" || action === "resolveUserInput") {', start);
if (start < 0 || end < 0) throw new Error("Prompt host routing could not be located.");
// Execute the real host branch, erasing only TypeScript syntax.
const body = stripTypeScriptTypes(`async function route(action: string, payload: JsonRecord, restoredRequest?: JsonRecord, restoredRun?: JsonRecord) {${source.slice(start, end)}}`);
const routeFactory = new Function("deps", `const { bridge, path, attachmentRoot, samePath, isDeepStrictEqual, journal, coordinator, loadGoal, goalInstructions, isolateTask, incorporateTask, workingSnapshot, gitOutput, executors, stopBeforeStart, compactions, approvalOwners, questionOwners, mainWindow, publishNotification, desktopBrowser, verificationEvidence, viewInstances, assertCoreResponse, log, acceptancePrompt, hostResumeContract } = deps; ${body}\nreturn route;`);

it.each(['completed','cancelled','revision conflict','orphan conflict'].flatMap(state=>['verifying','running'].flatMap(parentState=>['none','queued','running','paused'].map(orphanState=>({state,parentState,orphanState})))).filter(item=>item.state!=='orphan conflict' || item.orphanState!=='none'))('handles acceptance-only recovery with $state, a $parentState parent and $orphanState orphan',async({state,parentState,orphanState})=>{
  const {root,bridge,journal,coordinator,route,isolate,incorporate}=harness();
  const sessionId='aio-task-review-recovery',executionRoot=path.join(root,'isolated');
  const nativeRoot=state==='completed' && process.platform==='win32' ? path.toNamespacedPath(executionRoot) : executionRoot;
  const configuration={version:1,settings:{}};
  const acceptance='Read the exact original artifact';
  const parentRequest={assistantId:'aio',sessionId,projectRoot:root,runId:'previous-run',hostManaged:true,_native_started:parentState==='verifying',configuration,executionRoot,runType:'prompt',acceptance,...(parentState==='verifying'?{prompt:'Original task'}:{})};
  const reviewPrompt='Verify this task against its acceptance conditions: '+acceptance+'. Inspect the actual artifacts in the execution directory and tool evidence. For exact text, encoding or line-ending conditions, read the complete file with native file_ops read and inspect its byte size with file_ops info; line-numbered search snippets and creation acknowledgements are insufficient. Report unmet conditions. Return only a JSON object {"passed":true|false,"evidence":"specific observed evidence"}.';
  const parent={id:'previous-run',session_id:sessionId,state:parentState,revision:7,configuration,execution_root:nativeRoot,request:parentRequest};
  const child={id:'previous-run-review',session_id:sessionId,state:'interrupted',configuration,execution_root:nativeRoot,request:{...parentRequest,_native_started:true,runId:'previous-run-review',hostManaged:false,promptAlreadySaved:false,runType:'review',prompt:reviewPrompt}};
  const orphan=orphanState==='none'?undefined:{id:'unfinished-host',session_id:sessionId,state:orphanState,revision:3,configuration,execution_root:root,request:{assistantId:'aio',sessionId,projectRoot:root,runId:'unfinished-host',hostManaged:true,configuration,runType:'prompt',acceptance,freshSession:false,acceptanceResumeFrom:child.id}};
  const previous={id:'previous-run',projectRoot:root,sessionId,executionRoot,taskWorkspaceId:'previous-task',input:{assistantId:'aio'},state:'interrupted'};
  const original=bridge.request.getMockImplementation()!;
  bridge.request.mockImplementation(async(action,payload,onEvent)=>{
    if(action==='listConversationRuns')return {runs:[...(orphan?[orphan]:[]),child,parent]};
    if(action==='aioState')return {aio:{enabled:true,paused:false}};
    if(action==='queueConversationRun')expect(payload.request).toMatchObject({acceptanceResumeFrom:child.id});
    if(action==='updateConversationRun' && payload.runId==='previous-run'){
      expect(coordinator.acquire).toHaveBeenCalled();
      expect(payload).toMatchObject({sessionId,revision:7,state:'interrupted',assistantId:'aio'});
      if(state==='revision conflict')throw new Error('Task revision or conversation identity conflict.');
      return {revision:8};
    }
    if(action==='updateConversationRun' && payload.runId==='unfinished-host'){
      expect(coordinator.acquire).toHaveBeenCalled();
      expect(payload).toMatchObject({sessionId,revision:3,state:'interrupted',assistantId:'aio'});
      if(state==='orphan conflict')throw new Error('Task revision or conversation identity conflict.');
      return {revision:4};
    }
    if(action==='resumePrompt'){
      expect(payload).toMatchObject({runId:'run-1-review',hostManaged:false,runType:'review',promptAlreadySaved:false,prompt:reviewPrompt,executionRoot,configuration});
      const prepared=bridge.request.mock.calls.find(([action,request])=>action==='updateConversationRun' && request.runId==='run-1' && request.state==='queued');
      const verifying=bridge.request.mock.calls.find(([action,request])=>action==='updateConversationRun' && request.runId==='run-1' && request.state==='verifying');
      expect(prepared?.[1]).toMatchObject({executionRoot,revision:1});
      expect(verifying?.[1]).toMatchObject({executionRoot:undefined,revision:2});
      expect(bridge.request.mock.calls.some(([action,request])=>action==='updateConversationRun' && request.runId==='run-1' && request.state==='running')).toBe(false);
      if(state==='cancelled')await route('stopPrompt',{projectRoot:root,sessionId,assistantId:'aio',runId:'run-1'});
      return {type:'prompt.result',result:{success:state==='completed',state,output_text:'Saved acceptance result',...(state==='cancelled'?{error:'Stopped'}:{})}};
    }
    if(action==='stopPrompt'){
      expect(payload.runId).toBe('run-1-review');
      return {type:'run.control',state:'stopping',run_id:'run-1-review'};
    }
    if(action==='runPrompt')throw new Error('Continuing acceptance must not replay execution or start another review.');
    return original(action,payload,onEvent);
  });
  journal.list.mockResolvedValue([previous]);
  coordinator.acquire.mockResolvedValue({id:'lease-1',gitCheckout:true,readOnly:false});
  coordinator.find.mockReturnValue({id:'lease-1'});
  coordinator.incorporate.mockImplementation(async(_id,operation)=>operation());
  const running=route('resumePrompt',{projectRoot:root,sessionId,assistantId:'aio',acceptance,runType:'prompt',configuration});
  if(state.endsWith('conflict')){
    await expect(running).rejects.toThrow('Task revision or conversation identity conflict.');
    expect(isolate).not.toHaveBeenCalled();
    expect(bridge.request.mock.calls.filter(([action])=>action==='resumePrompt' || action==='runPrompt')).toHaveLength(0);
    expect(incorporate).not.toHaveBeenCalled();
    return;
  }
  const response=await running as {result:Record<string,unknown>};
  expect(response.result.completion_state).toBe(state);
  expect(isolate).toHaveBeenCalledWith(root,'run-1',previous);
  expect(bridge.request.mock.calls.filter(([action])=>action==='resumePrompt')).toHaveLength(1);
  expect(bridge.request.mock.calls.filter(([action])=>action==='runPrompt')).toHaveLength(0);
  expect(bridge.request).toHaveBeenCalledWith('updateConversationRun',expect.objectContaining({runId:'previous-run',revision:7,state:'interrupted'}));
  if(orphan)expect(bridge.request).toHaveBeenCalledWith('updateConversationRun',expect.objectContaining({runId:'unfinished-host',revision:3,state:'interrupted'}));
  expect(incorporate).toHaveBeenCalledTimes(state==='completed'?1:0);
  expect(journal.finish).toHaveBeenLastCalledWith('run-1',expect.objectContaining({completion_state:state}),state);
});


function harness() {
  const root = path.resolve("fresh-session-project");
  const executors = new Map<string, unknown>();
  const request = vi.fn(async (action: string, payload: Record<string, unknown>, onEvent?: (event: unknown) => void): Promise<Record<string, unknown>> => {
    if (action === "createSession") return { type: "session.created", session: { id: "fresh-id" } };
    if (action === "getConversationConfig") return { configuration: { version: 1, settings: {} }, revision: 1, active_model: { model: "test" } };
    if (action === "queueConversationRun") return { revision: 1 };
    if (action === "updateConversationRun") return { revision: Number(payload.revision) + 1 };
    if (action === "stopPrompt") return { type: "run.control", state: "stopping", run_id: "run-1" };
    if (action === "runPrompt" || action === "resumePrompt") {
      onEvent?.({ type: "prompt.event", event: { type: "approval.request", approval_id: "approval-1" } });
      return { result: { success: true, state: "completed", output_text: "done" } };
    }
    throw new Error(`Unexpected action: ${action}`);
  });
  const bridge = { getProjectRoot: () => root, request, getPid: () => 123, hasActivePrompt: () => true };
  const journal = {
    list: vi.fn(async () => [] as Record<string, unknown>[]),
    start: vi.fn(async (_root: string, _sessionId: string, _payload: unknown, _model: string, _restored?: string) => ({ id: "run-1" })),
    update: vi.fn(async (_id: string, _patch: Record<string,unknown>) => {}), event: vi.fn(), finish: vi.fn(async () => {}),
  };
  const leases = new Map<string, { root: string; sessionId: string; assistantId?: string }>();
  const coordinator = {
    acquire: vi.fn(async (root: string, sessionId: string, _review: boolean, _writes: boolean, _prompt: boolean, assistantId?: string) => {
      leases.set("lease-1", { root, sessionId, assistantId });
      return { id: "lease-1", gitCheckout: false, readOnly: true };
    }),
    find: vi.fn((root: string, sessionId: string, assistantId?: string) => [...leases].find(([, lease]) => samePath(lease.root, root) && lease.sessionId === sessionId && lease.assistantId === assistantId) ? { id: "lease-1" } : undefined),
    cancelQueued: vi.fn(() => false),
    pid: vi.fn(), release: vi.fn((id: string) => leases.delete(id)), incorporate: vi.fn(),
  };
  const sendEvent = vi.fn();
  const isolate = vi.fn(async () => ({id:'task-worktree',path:path.join(root,'isolated'),sourceRoot:root}));
  const incorporate = vi.fn(async () => ({conflicts:[],files:[],afterRef:'after'}));
  const snapshot = vi.fn(async (_root: string, _ref: string) => {});
  const git = vi.fn(async (_root: string, _args: string[]) => "original-ref-commit");
  const desktopBrowser = { prepare: vi.fn(async (_root: string, _runId: string) => {}), finish: vi.fn() };
  const route = routeFactory({
    bridge, path, attachmentRoot: path.resolve, samePath, isDeepStrictEqual, journal, coordinator, executors, acceptancePrompt, hostResumeContract,
    loadGoal: async () => null, goalInstructions: () => "", isolateTask: isolate, incorporateTask: incorporate, workingSnapshot: snapshot, gitOutput: git,
    stopBeforeStart: new Set(), compactions: new Map(), approvalOwners: new Map(), questionOwners: new Map(),
    mainWindow: { webContents: { send: sendEvent } }, publishNotification: async () => {},
    desktopBrowser, verificationEvidence: () => ({ passed: true, evidence: "verified" }),
    viewInstances: { require: vi.fn() }, assertCoreResponse: (_action: string, response: unknown) => response, log: vi.fn(),
  }) as (action: string, payload: Record<string, unknown>, restoredRequest?: Record<string, unknown>, restoredRun?: Record<string, unknown>) => Promise<unknown>;
  return { root, bridge, journal, coordinator, sendEvent, executors, route, isolate, incorporate, snapshot, git, desktopBrowser };
}

function queuedNative(root: string, sessionId: string, request: Record<string, unknown>): Record<string, unknown> {
  return { id: "run-1", session_id: sessionId, state: "queued", revision: 7, configuration_revision: 1,
    configuration: { version: 1, settings: {} }, execution_root: root, request: structuredClone(request) };
}

describe("desktop deferred recovery-root preparation", () => {
  it.each(["cold matcher", "Stop", "revision conflict"])("prepares only a genuine acceptance wrapper as verifying before its original child: %s", async scenario => {
    const { root, bridge, journal, route } = harness();
    bridge.hasActivePrompt = () => false;
    const owner = { projectRoot: root, sessionId: "aio-mainline", assistantId: "aio" };
    const configuration = { version: 1, settings: {} };
    const acceptance = "Read the exact original artifact";
    const parentRequest = { ...owner, runId: "original", hostManaged: true, _native_started: true, configuration, executionRoot: root, runType: "prompt", acceptance, prompt: "Original task" };
    const parent = { id: "original", session_id: owner.sessionId, state: "verifying", revision: 7, configuration, execution_root: root, request: parentRequest };
    const child = { id: "original-review", session_id: owner.sessionId, state: "interrupted", configuration, execution_root: root, request: { ...parentRequest, runId: "original-review", hostManaged: false, runType: "review", promptAlreadySaved: false, prompt: acceptancePrompt(acceptance) } };
    const original = bridge.request.getMockImplementation()!;
    let wrapper: Record<string, unknown> | undefined;
    const updates: Record<string, unknown>[] = [];
    bridge.request.mockImplementation(async (action, payload, onEvent) => {
      if (action === "listConversationRuns") return { runs: [child, parent] };
      if (action === "aioState") return { aio: { enabled: true, paused: false } };
      if (action === "queueConversationRun") wrapper = { id: payload.runId, session_id: owner.sessionId, state: "queued", revision: 1, configuration, execution_root: root, request: structuredClone(payload.request) };
      if (action === "updateConversationRun" && payload.runId === "run-1") {
        expect(wrapper).toBeDefined();
        expect(payload.revision).toBe(wrapper!.revision);
        updates.push(structuredClone(payload));
        if (payload.state === "verifying") {
          expect(wrapper!.state).toBe("queued");
          expect(updates[0]).toMatchObject({ state: "queued", revision: 1, executionRoot: root });
          expect(payload).toMatchObject({ revision: 2, executionRoot: undefined });
          if (scenario === "revision conflict") throw new Error("Task revision or conversation identity conflict.");
          if (scenario === "Stop") await route("stopPrompt", owner);
        }
        wrapper!.state = payload.state;
        wrapper!.revision = Number(wrapper!.revision) + 1;
        if (payload.executionRoot !== undefined) wrapper!.execution_root = payload.executionRoot;
        return { revision: wrapper!.revision };
      }
      if (action === "resumePrompt") {
        expect(scenario).toBe("cold matcher");
        expect(wrapper!.state).toBe("verifying");
        expect(updates.slice(0, 2).map(update => update.state)).toEqual(["queued", "verifying"]);
        expect(payload).toMatchObject({ runId: "run-1-review", hostManaged: false, runType: "review", promptAlreadySaved: false, prompt: child.request.prompt, executionRoot: root, configuration });
        expect(wrapper!.request).not.toHaveProperty("prompt");
        expect(Object.keys(wrapper!.request as Record<string, unknown>).some(key => key.startsWith("_native_"))).toBe(false);
        const coldParent = { ...structuredClone(wrapper!), state: "interrupted" };
        const coldChild = { id: "run-1-review", session_id: owner.sessionId, state: "interrupted", configuration, execution_root: root, request: { ...structuredClone(payload), _native_started: true } };
        const recovered = hostResumeContract([coldChild, coldParent], owner);
        expect(recovered?.run.id).toBe("run-1");
        expect(recovered?.review?.id).toBe("run-1-review");
        return { type: "prompt.result", result: { success: true, state: "completed", output_text: "Saved acceptance result" } };
      }
      if (action === "runPrompt") throw new Error("Acceptance-only recovery must not replay execution.");
      return original(action, payload, onEvent);
    });
    const running = route("resumePrompt", { ...owner, acceptance, configuration, runType: "prompt" });
    if (scenario === "cold matcher") await running;
    else {
      await expect(running).rejects.toThrow(scenario === "Stop" ? "Run stopped before tools started." : "Task revision or conversation identity conflict.");
      expect(bridge.request.mock.calls.filter(([action]) => action === "resumePrompt" || action === "runPrompt")).toHaveLength(0);
      expect(journal.finish).toHaveBeenCalledWith("run-1", expect.anything(), scenario === "Stop" ? "cancelled" : "interrupted");
    }
    expect(updates.some(update => update.state === "running")).toBe(false);
  });

  it("durably queues before waiting and prepares the saved actual root while native state is still queued", async () => {
    const { root, bridge, journal, coordinator, route, isolate } = harness();
    const original = bridge.request.getMockImplementation()!;
    const request = { projectRoot: root, sessionId: "source-id", prompt: "保留原文\r\n原始任务 😀", attachments: [{ relativePath: ".reverie/attachments/input.txt" }] };
    let queued: () => void = () => {};
    const registered = new Promise<void>(resolve => { queued = resolve; });
    let grant: (lease: { id: string; gitCheckout: boolean; readOnly: boolean }) => void = () => {};
    let waiting: () => void = () => {};
    const waitingForSlot = new Promise<void>(resolve => { waiting = resolve; });
    coordinator.acquire.mockImplementation(() => new Promise(resolve => { grant = resolve; waiting(); }));
    coordinator.incorporate.mockImplementation(async (_id, operation) => operation());
    let saved: Record<string, unknown> = {};
    const nativeStates: string[] = [];
    bridge.request.mockImplementation(async (action, payload, onEvent) => {
      if (action === "queueConversationRun") {
        expect(journal.start).toHaveBeenCalled();
        expect(payload.deferRecoveryBinding).toBe(true);
        saved = structuredClone(payload.request as Record<string, unknown>);
        expect(saved).toMatchObject(request);
        expect(saved).not.toHaveProperty("deferRecoveryBinding");
        expect(saved).not.toHaveProperty("executionRoot");
        queued();
      }
      if (action === "updateConversationRun") {
        nativeStates.push(String(payload.state));
        if (payload.executionRoot !== undefined) {
          expect(payload).toMatchObject({ state: "queued", revision: 1, executionRoot: path.join(root, "isolated") });
          expect(journal.update).toHaveBeenCalledWith("run-1", expect.objectContaining({ executionRoot: payload.executionRoot, taskWorkspaceId: "task-worktree", beforeRef: "refs/reverie/runs/run-1/before" }));
        }
      }
      if (action === "runPrompt") {
        expect(nativeStates).toEqual(["queued"]);
        expect(payload).toMatchObject({ executionRoot: path.join(root, "isolated"), prompt: request.prompt, attachments: request.attachments });
      }
      return original(action, payload, onEvent);
    });
    const running = route("runPrompt", structuredClone(request));
    await Promise.race([registered, running]);
    await Promise.race([waitingForSlot, running]);
    expect(isolate).not.toHaveBeenCalled();
    expect(bridge.request.mock.calls.some(([action]) => action === "runPrompt")).toBe(false);
    grant({ id: "lease-1", gitCheckout: true, readOnly: false });
    await running;
    expect(saved.prompt).toBe(request.prompt);
    expect(saved.attachments).toEqual(request.attachments);
    expect(nativeStates).not.toContain("running");
    expect(coordinator.release).toHaveBeenCalledWith("lease-1");
  });

  it("stops a durably queued request before the coordinator grants a slot", async () => {
    const { root, bridge, journal, coordinator, route, isolate } = harness();
    let waiting: () => void = () => {};
    const acquired = new Promise<void>(resolve => { waiting = resolve; });
    let cancel: (error: Error) => void = () => {};
    coordinator.acquire.mockImplementation(() => { waiting(); return new Promise((_resolve, reject) => { cancel = reject; }); });
    coordinator.cancelQueued.mockImplementation(() => { cancel(new Error("Queued run cancelled")); return true; });
    const running = route("runPrompt", { projectRoot: root, sessionId: "source-id", prompt: "Keep queued" });
    const failed = expect(running).rejects.toThrow("Queued run cancelled");
    await acquired;
    await expect(route("stopPrompt", { projectRoot: root, sessionId: "source-id" })).resolves.toMatchObject({ state: "cancelled" });
    await failed;
    expect(isolate).not.toHaveBeenCalled();
    expect(bridge.request.mock.calls.filter(([action]) => action === "runPrompt")).toHaveLength(0);
    expect(journal.finish).toHaveBeenCalledWith("run-1", expect.anything(), "cancelled");
    expect(bridge.request).toHaveBeenCalledWith("updateConversationRun", expect.objectContaining({ state: "cancelled", revision: 1 }));
  });

  it("awaits in-flight isolation after Stop and retains its committed local root without preparing or dispatching", async () => {
    const { root, bridge, journal, coordinator, route, isolate } = harness();
    const acquire = coordinator.acquire.getMockImplementation()!;
    coordinator.acquire.mockImplementation(async (...args) => ({ ...await acquire(...args), gitCheckout: true, readOnly: false }));
    coordinator.incorporate.mockImplementation(async (_id, operation) => operation());
    let began: () => void = () => {};
    const isolating = new Promise<void>(resolve => { began = resolve; });
    let finish: (task: { id: string; path: string; sourceRoot: string }) => void = () => {};
    isolate.mockImplementation(() => { began(); return new Promise(resolve => { finish = resolve; }); });
    const running = route("runPrompt", { projectRoot: root, sessionId: "source-id", prompt: "Original" });
    const failed = expect(running).rejects.toThrow("Run stopped before tools started.");
    await isolating;
    await expect(route("stopPrompt", { projectRoot: root, sessionId: "source-id" })).resolves.toMatchObject({ state: "stopping" });
    expect(journal.finish).not.toHaveBeenCalled();
    expect(coordinator.release).not.toHaveBeenCalled();
    finish({ id: "task-worktree", path: path.join(root, "isolated"), sourceRoot: root });
    await failed;
    expect(journal.update).toHaveBeenCalledWith("run-1", expect.objectContaining({ executionRoot: path.join(root, "isolated"), taskWorkspaceId: "task-worktree" }));
    expect(bridge.request.mock.calls.filter(([action, payload]) => action === "updateConversationRun" && payload.executionRoot !== undefined)).toHaveLength(0);
    expect(bridge.request.mock.calls.filter(([action]) => action === "runPrompt")).toHaveLength(0);
    expect(coordinator.release).toHaveBeenCalledWith("lease-1");
  });

  it("does not dispatch when Stop wins native preparation and awaits the original preparation outcome", async () => {
    const { root, bridge, journal, coordinator, route } = harness();
    const original = bridge.request.getMockImplementation()!;
    let began: () => void = () => {};
    const preparing = new Promise<void>(resolve => { began = resolve; });
    let rejectPreparation: (error: Error) => void = () => {};
    bridge.request.mockImplementation((action, payload, onEvent) => {
      if (action === "updateConversationRun" && payload.state === "queued" && payload.executionRoot !== undefined) {
        began();
        return new Promise((_resolve, reject) => { rejectPreparation = reject; });
      }
      return original(action, payload, onEvent);
    });
    const running = route("runPrompt", { projectRoot: root, sessionId: "source-id", prompt: "Original" });
    const failed = expect(running).rejects.toThrow("Task was cancelled during preparation.");
    await preparing;
    await route("stopPrompt", { projectRoot: root, sessionId: "source-id" });
    expect(journal.finish).not.toHaveBeenCalled();
    expect(coordinator.release).not.toHaveBeenCalled();
    rejectPreparation(new Error("Task was cancelled during preparation."));
    await failed;
    expect(bridge.request.mock.calls.filter(([action]) => action === "runPrompt")).toHaveLength(0);
    expect(journal.finish).toHaveBeenCalledWith("run-1", expect.anything(), "cancelled");
  });

  it("passes the actual restored revision to native CAS and refuses a stale or terminal current row", async () => {
    const { root, bridge, route } = harness();
    const request = { projectRoot: root, sessionId: "source-id", prompt: "Original", runId: "run-1" };
    const native = queuedNative(root, "source-id", request);
    const original = bridge.request.getMockImplementation()!;
    bridge.request.mockImplementation(async (action, payload, onEvent) => {
      if (action === "updateConversationRun") {
        expect(payload.revision).toBe(7);
        throw new Error("Task revision or conversation identity conflict.");
      }
      return original(action, payload, onEvent);
    });
    await expect(route("runPrompt", { ...request, restoredRunId: "run-1" }, request, native)).rejects.toThrow("Task revision or conversation identity conflict.");
    expect(bridge.request.mock.calls.filter(([action]) => action === "queueConversationRun" || action === "runPrompt" || action === "listConversationRuns")).toHaveLength(0);
    expect(native.revision).toBe(7);
  });

  it("does not automatically retry root preparation after an unknown transport outcome", async () => {
    const { root, bridge, journal, coordinator, route } = harness();
    const original = bridge.request.getMockImplementation()!;
    bridge.request.mockImplementation(async (action, payload, onEvent) => {
      if (action === "updateConversationRun" && payload.state === "queued" && payload.executionRoot !== undefined) throw new Error("IPC closed; preparation delivery is unknown.");
      return original(action, payload, onEvent);
    });
    await expect(route("runPrompt", { projectRoot: root, sessionId: "source-id", prompt: "Original" })).rejects.toThrow("IPC closed; preparation delivery is unknown.");
    expect(bridge.request.mock.calls.filter(([action]) => action === "queueConversationRun")).toHaveLength(1);
    expect(bridge.request.mock.calls.filter(([action, payload]) => action === "updateConversationRun" && payload.state === "queued" && payload.executionRoot !== undefined)).toHaveLength(1);
    expect(bridge.request.mock.calls.filter(([action]) => action === "runPrompt")).toHaveLength(0);
    expect(journal.finish).toHaveBeenCalledWith("run-1", { error: expect.stringContaining("delivery is unknown") }, "interrupted");
    expect(coordinator.release).toHaveBeenCalledWith("lease-1");
  });

  it("does not dispatch after Stop during browser preparation following successful root binding", async () => {
    const { root, bridge, journal, route, desktopBrowser } = harness();
    bridge.hasActivePrompt = () => false;
    let began: () => void = () => {};
    const preparing = new Promise<void>(resolve => { began = resolve; });
    let finish: () => void = () => {};
    desktopBrowser.prepare.mockImplementation(() => { began(); return new Promise<void>(resolve => { finish = resolve; }); });
    const running = route("runPrompt", { projectRoot: root, sessionId: "source-id", prompt: "Original" });
    const failed = expect(running).rejects.toThrow("Run stopped before tools started.");
    await preparing;
    await expect(route("stopPrompt", { projectRoot: root, sessionId: "source-id" })).resolves.toMatchObject({ state: "stopping" });
    expect(journal.finish).not.toHaveBeenCalled();
    finish();
    await failed;
    expect(bridge.request.mock.calls.filter(([action]) => action === "runPrompt")).toHaveLength(0);
    expect(journal.finish).toHaveBeenCalledWith("run-1", expect.anything(), "cancelled");
    expect(desktopBrowser.finish).toHaveBeenCalledWith("run-1", true);
  });

  it("preserves a cold non-isolated task's existing before ref instead of resnapshotting changed current files", async () => {
    const { root, bridge, journal, route, snapshot, isolate, git } = harness();
    const request = { projectRoot: root, sessionId: "source-id", prompt: "Original" };
    const native = queuedNative(root, "source-id", request);
    const previous = { id: "run-1", sessionId: "source-id", projectRoot: root, executionRoot: root, beforeRef: "refs/reverie/runs/run-1/before", input: request, state: "interrupted" };
    journal.list.mockResolvedValue([previous]);
    journal.start.mockResolvedValue({ id: "run-1", ...{ beforeRef: previous.beforeRef } });
    await route("runPrompt", { ...request, restoredRunId: "run-1" }, request, native);
    expect(git).toHaveBeenCalledWith(root, ["rev-parse", "--verify", `${previous.beforeRef}^{commit}`]);
    expect(snapshot.mock.calls.filter(([, ref]) => ref === previous.beforeRef)).toHaveLength(0);
    expect(isolate).not.toHaveBeenCalled();
    expect(bridge.request).toHaveBeenCalledWith("updateConversationRun", expect.objectContaining({ state: "queued", revision: 7, executionRoot: root }));
  });

  it.each(["missing", "different run"])("refuses a %s ordinary-root before ref without taking a replacement snapshot", async failure => {
    const { root, bridge, journal, coordinator, route, snapshot, git } = harness();
    const request = { projectRoot: root, sessionId: "source-id", prompt: "Original" };
    const native = queuedNative(root, "source-id", request);
    const beforeRef = failure === "missing" ? "refs/reverie/runs/run-1/before" : "refs/reverie/runs/different/before";
    journal.list.mockResolvedValue([{ id: "run-1", sessionId: "source-id", projectRoot: root, executionRoot: root, beforeRef, input: request, state: "interrupted" }]);
    git.mockRejectedValue(new Error("fatal: Needed a single revision"));
    await expect(route("runPrompt", { ...request, restoredRunId: "run-1" }, request, native)).rejects.toThrow(/before reference/);
    if (failure === "missing") expect(git).toHaveBeenCalledWith(root, ["rev-parse", "--verify", `${beforeRef}^{commit}`]);
    else expect(git).not.toHaveBeenCalled();
    expect(journal.start).not.toHaveBeenCalled();
    expect(snapshot).not.toHaveBeenCalled();
    expect(coordinator.acquire).not.toHaveBeenCalled();
    expect(bridge.request.mock.calls.filter(([action]) => action === "queueConversationRun" || action === "updateConversationRun" || action === "runPrompt")).toHaveLength(0);
  });

  it.each(["read-only", "review"])("prepares the actual project root for %s work without creating a writable task tree", async kind => {
    const { root, bridge, coordinator, route, isolate } = harness();
    coordinator.acquire.mockResolvedValue({ id: "lease-1", gitCheckout: true, readOnly: true });
    await route("runPrompt", { projectRoot: root, sessionId: "source-id", prompt: "Original", ...(kind === "review" ? { runType: "review" } : {}) });
    expect(isolate).not.toHaveBeenCalled();
    expect(bridge.request).toHaveBeenCalledWith("updateConversationRun", expect.objectContaining({ state: "queued", revision: 1, executionRoot: root }));
    expect(bridge.request.mock.calls.some(([action, payload]) => action === "updateConversationRun" && payload.state === "running")).toBe(false);
  });

  it.each(["missing", "id", "session", "project", "owner", "configuration", "request configuration", "raw", "request id", "started", "invalidated", "paused", "revision", "root"])("refuses a restored %s identity before creating local recovery state", async failure => {
    const { root, bridge, journal, coordinator, route } = harness();
    const request = { projectRoot: root, sessionId: "source-id", prompt: "Original", configuration: { version: 1, settings: {} } };
    const native = queuedNative(root, "source-id", request);
    const saved = native.request as Record<string, unknown>;
    if (failure === "id") native.id = "different-run";
    if (failure === "session") native.session_id = "different-session";
    if (failure === "project") saved.projectRoot = path.join(root, "other");
    if (failure === "owner") saved.assistantId = "aio";
    if (failure === "configuration") native.configuration = { version: 2, settings: {} };
    if (failure === "request configuration") saved.configuration = { version: 2, settings: {} };
    if (failure === "request id") saved.runId = "different-run";
    if (failure === "started") saved._native_started = true;
    if (failure === "invalidated") saved._native_recovery_invalidated = { reason: "retained" };
    if (failure === "paused") native.state = "paused";
    if (failure === "revision") native.revision = 0;
    if (failure === "root") native.execution_root = "relative-root";
    await expect(route("runPrompt", { ...request, restoredRunId: "run-1" }, failure === "raw" ? { ...saved, prompt: "Changed" } : saved, failure === "missing" ? undefined : native)).rejects.toThrow("The original native queued task and its owner must be loaded before recovery.");
    expect(bridge.request).not.toHaveBeenCalled();
    expect(journal.start).not.toHaveBeenCalled();
    expect(coordinator.acquire).not.toHaveBeenCalled();
  });

  it("reuses a cold native-queued task and the retained original byte-base identity without registering another queue", async () => {
    const { root, bridge, journal, coordinator, route, isolate } = harness();
    const request = { projectRoot: root, sessionId: "source-id", prompt: "Original", runId: "run-1", hostManaged: true };
    const native = queuedNative(root, "source-id", request);
    native.execution_root = path.join(root, "isolated");
    const previous = { id: "run-1", sessionId: "source-id", projectRoot: root, executionRoot: native.execution_root, taskWorkspaceId: "task-worktree", beforeRef: "refs/reverie/runs/run-1/before", input: request, state: "interrupted" };
    journal.list.mockResolvedValue([previous]);
    coordinator.acquire.mockResolvedValue({ id: "lease-1", gitCheckout: true, readOnly: false });
    coordinator.incorporate.mockImplementation(async (_id, operation) => operation());
    await route("runPrompt", { ...request, restoredRunId: "run-1" }, request, native);
    expect(isolate).toHaveBeenCalledWith(root, "run-1", previous);
    expect(bridge.request.mock.calls.filter(([action]) => action === "queueConversationRun" || action === "listConversationRuns")).toHaveLength(0);
    expect(bridge.request).toHaveBeenCalledWith("updateConversationRun", expect.objectContaining({ state: "queued", revision: 7, executionRoot: native.execution_root }));
    expect(native.request).toEqual(request);
  });

  it("refuses an isolated native queue without its original local task instead of creating a replacement", async () => {
    const { root, bridge, journal, coordinator, route, isolate } = harness();
    const request = { projectRoot: root, sessionId: "source-id", prompt: "Original" };
    const native = queuedNative(root, "source-id", request);
    native.execution_root = path.join(root, "isolated");
    await expect(route("runPrompt", { ...request, restoredRunId: "run-1" }, request, native)).rejects.toThrow("The original queued task worktree is unavailable; no replacement will be created.");
    expect(journal.start).not.toHaveBeenCalled();
    expect(coordinator.acquire).not.toHaveBeenCalled();
    expect(isolate).not.toHaveBeenCalled();
    expect(bridge.request.mock.calls.filter(([action]) => action === "queueConversationRun" || action === "runPrompt")).toHaveLength(0);
  });

  it.each([false, true])("explicitly CASes a live AiO pause back to queued before root preparation; Stop=%s", async stop => {
    const { root, bridge, route, isolate } = harness();
    const original = bridge.request.getMockImplementation()!;
    let paused: () => void = () => {};
    const didPause = new Promise<void>(resolve => { paused = resolve; });
    let observations = 0;
    const updates: Record<string, unknown>[] = [];
    bridge.request.mockImplementation(async (action, payload, onEvent) => {
      if (action === "aioState") return { aio: { enabled: true, paused: observations++ === 0 } };
      if (action === "updateConversationRun") {
        updates.push(structuredClone(payload));
        if (payload.state === "paused") paused();
        if (payload.state === "queued" && payload.executionRoot === undefined && stop) await route("stopPrompt", { projectRoot: root, sessionId: "aio-mainline", assistantId: "aio" });
      }
      if (action === "runPrompt") expect(updates.slice(0, 3)).toEqual([
        expect.objectContaining({ state: "paused", revision: 1, executionRoot: undefined }),
        expect.objectContaining({ state: "queued", revision: 2, executionRoot: undefined }),
        expect.objectContaining({ state: "queued", revision: 3, executionRoot: root }),
      ]);
      return original(action, payload, onEvent);
    });
    vi.useFakeTimers();
    try {
      const running = route("runPrompt", { projectRoot: root, sessionId: "aio-mainline", assistantId: "aio", prompt: "Original" });
      const outcome = stop ? expect(running).rejects.toThrow("Run stopped before tools started.") : running;
      await didPause;
      await vi.advanceTimersByTimeAsync(500);
      await outcome;
      expect(updates[1]).toMatchObject({ state: "queued", revision: 2, executionRoot: undefined });
      expect(updates.some(update => update.state === "running")).toBe(false);
      if (stop) {
        expect(updates.some(update => update.executionRoot !== undefined)).toBe(false);
        expect(bridge.request.mock.calls.filter(([action]) => action === "runPrompt")).toHaveLength(0);
        expect(isolate).not.toHaveBeenCalled();
      }
    } finally { vi.useRealTimers(); }
  });
});

describe("desktop fresh session identity handoff", () => {
  it.each([true,false])('marks only the execution phase when its prompt was already saved: %s',async promptAlreadySaved=>{
    const {root,bridge,route,sendEvent}=harness();const original=bridge.request.getMockImplementation()!;
    bridge.request.mockImplementation(async(action,payload,onEvent)=>{
      if(action==='aioState')return {aio:{enabled:true,paused:false}};
      if(action==='runPrompt')onEvent?.({type:'prompt.event',event:{type:'run.started',run_id:payload.runId,history_message_count:1,prompt:payload.prompt}});
      return original(action,payload,onEvent);
    });
    await route('runPrompt',{projectRoot:root,assistantId:'aio',sessionId:'aio-mainline',prompt:'Saved task',promptAlreadySaved,acceptance:'Inspect the artifact'});
    const starts=sendEvent.mock.calls.map(([,message])=>message.event).filter(event=>event?.type==='run.started');
    expect(starts).toHaveLength(2);
    expect(starts[0]).toMatchObject({run_id:'run-1',history_message_count:1,prompt_already_saved:promptAlreadySaved});
    expect(starts[1]).toMatchObject({run_id:'run-1',prompt_already_saved:false});
  });
  it('stops the active native acceptance run through its parent task control',async()=>{
    const {root,bridge,route,journal}=harness();const original=bridge.request.getMockImplementation()!;
    bridge.request.mockImplementation(async(action,payload,onEvent)=>{
      if(action==='aioState')return {aio:{enabled:true,paused:false}};
      if(action==='stopPrompt'){
        expect(payload.runId).toBe('run-1-review');
        return {type:'run.control',state:'stopping',run_id:'run-1-review'};
      }
      if(action==='runPrompt' && payload.runType==='review'){
        await route('stopPrompt',{projectRoot:root,sessionId:'aio-mainline',assistantId:'aio',runId:'run-1'});
        return {result:{success:false,state:'cancelled',error:'Stopped'}};
      }
      return original(action,payload,onEvent);
    });
    const response=await route('runPrompt',{projectRoot:root,assistantId:'aio',sessionId:'aio-mainline',prompt:'Original task',acceptance:'Read the exact artifact'}) as {result:Record<string,unknown>};
    expect(response.result).toMatchObject({success:false,state:'cancelled',completion_state:'cancelled'});
    expect(journal.finish).toHaveBeenLastCalledWith('run-1',expect.objectContaining({success:false,state:'cancelled'}),'cancelled');
  });
  it('does not start acceptance after a stop between execution and verification',async()=>{
    const {root,bridge,route,journal}=harness();const original=bridge.request.getMockImplementation()!;
    bridge.request.mockImplementation(async(action,payload,onEvent)=>action==='aioState'?{aio:{enabled:true,paused:false}}:original(action,payload,onEvent));
    bridge.hasActivePrompt=()=>false;
    journal.update.mockImplementation(async(_id,patch)=>{
      if((patch as Record<string,unknown>).state==='verifying')await route('stopPrompt',{projectRoot:root,sessionId:'aio-mainline',assistantId:'aio',runId:'run-1'});
    });
    await expect(route('runPrompt',{projectRoot:root,assistantId:'aio',sessionId:'aio-mainline',prompt:'Original task',acceptance:'Read the exact artifact'})).rejects.toThrow('Run stopped before tools started.');
    expect(bridge.request.mock.calls.filter(([action,payload])=>action==='runPrompt' && payload.runType==='review')).toHaveLength(0);
    expect(journal.finish).toHaveBeenLastCalledWith('run-1',expect.anything(),'cancelled');
  });
  it.each(['user.question','approval.request'])('keeps the native acceptance run identity for %s decisions',async(type)=>{
    const {root,bridge,route,sendEvent}=harness();const original=bridge.request.getMockImplementation()!;
    bridge.request.mockImplementation(async(action,payload,onEvent)=>{
      if(action==='aioState')return {aio:{enabled:true,paused:false}};
      if(action==='runPrompt' && payload.runType==='review'){
        onEvent?.({type:'prompt.event',event:{type,run_id:'run-1-review',session_id:'aio-mainline',question_id:'review-question',approval_id:'review-approval'}});
        return {result:{success:true,state:'completed',output_text:'verified'}};
      }
      return original(action,payload,onEvent);
    });
    await route('runPrompt',{projectRoot:root,assistantId:'aio',sessionId:'aio-mainline',prompt:'Original task',acceptance:'Read the exact artifact'});
    expect(sendEvent).toHaveBeenCalledWith('core:event',expect.objectContaining({event:expect.objectContaining({type,project_root:root,session_id:'aio-mainline',assistant_id:'aio',run_id:'run-1-review'})}));
  });
  it('keeps automatic verification events in the original AiO task owner',async()=>{
    const {root,bridge,route,sendEvent}=harness();const original=bridge.request.getMockImplementation()!;
    bridge.request.mockImplementation(async(action,payload,onEvent)=>{
      if(action==='aioState')return {aio:{enabled:true,paused:false}};
      if(action==='runPrompt' && payload.runType==='review'){
        onEvent?.({type:'prompt.event',event:{type:'run.started',run_id:'run-1-review',session_id:'aio-mainline'}});
        return {result:{success:true,state:'completed',output_text:'verified'}};
      }
      return original(action,payload,onEvent);
    });
    await route('runPrompt',{projectRoot:root,assistantId:'aio',sessionId:'aio-mainline',prompt:'Original task',acceptance:'Read the exact artifact'});
    expect(sendEvent).toHaveBeenCalledWith('core:event',expect.objectContaining({event:expect.objectContaining({type:'run.started',project_root:root,session_id:'aio-mainline',assistant_id:'aio',run_id:'run-1'})}));
  });
  it('continues the original host-managed task directory after loading its durable owner',async()=>{
    const {root,bridge,journal,coordinator,route,isolate}=harness();
    const originalRequest={assistantId:'aio',sessionId:'aio-mainline',projectRoot:root,hostManaged:true,_native_started:true};
    const previous={id:'previous-run',projectRoot:root,sessionId:'aio-mainline',executionRoot:path.join(root,'isolated'),taskWorkspaceId:'previous-task',input:{assistantId:'aio'},state:'interrupted'};
    const original=bridge.request.getMockImplementation()!;
    bridge.request.mockImplementation(async(action,payload,onEvent)=>{
      if(action==='listConversationRuns')return {runs:[{id:previous.id,session_id:previous.sessionId,state:'interrupted',execution_root:previous.executionRoot,request:originalRequest}]};
      if(action==='aioState')return {aio:{enabled:true,paused:false}};
      return original(action,payload,onEvent);
    });
    journal.list.mockResolvedValue([previous]);
    coordinator.acquire.mockResolvedValue({id:'lease-1',gitCheckout:true,readOnly:false});
    coordinator.incorporate.mockImplementation(async(_id,operation)=>operation());
    await route('resumePrompt',{projectRoot:root,assistantId:'aio',sessionId:'aio-mainline'});
    expect(isolate).toHaveBeenCalledWith(root,'run-1',previous);
    expect(bridge.request).toHaveBeenCalledWith('resumePrompt',expect.objectContaining({executionRoot:previous.executionRoot}),expect.any(Function));
  });
  it('refuses a host-managed continuation when its original recovery record is missing',async()=>{
    const {root,bridge,route,journal,isolate}=harness();const original=bridge.request.getMockImplementation()!;
    bridge.request.mockImplementation(async(action,payload,onEvent)=>action==='listConversationRuns'?{runs:[{id:'missing-run',session_id:'source-id',state:'interrupted',execution_root:path.join(root,'missing'),request:{projectRoot:root,hostManaged:true,_native_started:true}}]}:original(action,payload,onEvent));
    await expect(route('resumePrompt',{projectRoot:root,sessionId:'source-id'})).rejects.toThrow(/recover|original|retained/i);
    expect(journal.start).not.toHaveBeenCalled();expect(isolate).not.toHaveBeenCalled();
  });
  it("reuses the exact durable request when recovering without registering execution metadata as new content", async () => {
    const { root, bridge, journal, route } = harness();
    const durable = { prompt: "", attachments: [{ relativePath: ".reverie/attachments/input.png", kind: "copy" }] };
    const saved = structuredClone(durable);
    const native = queuedNative(root, "source-id", durable);
    const original = bridge.request.getMockImplementation()!;
    bridge.request.mockImplementation(async (action, payload, onEvent) => {
      if (action === "queueConversationRun") throw new Error("A restored native queue must not be registered again.");
      return original(action, payload, onEvent);
    });

    await route("runPrompt", { ...durable, projectRoot: root, sessionId: "source-id", restoredRunId: "run-1" }, durable, native);

    expect(native.request).toEqual(saved);
    expect(bridge.request.mock.calls.filter(([action]) => action === "queueConversationRun")).toHaveLength(0);
    expect(durable).toEqual(saved);
    expect(journal.start).toHaveBeenCalledWith(root, "source-id", expect.any(Object), expect.any(String), "run-1");
    expect(bridge.request.mock.calls.filter(([action]) => action === "runPrompt")).toHaveLength(1);
    expect(bridge.request).toHaveBeenCalledWith("runPrompt", expect.objectContaining({ sessionId: "source-id", runId: "run-1", hostManaged: true }), expect.any(Function));
  });

  it("creates the new identity before configuration, durable state, execution and review", async () => {
    const { root, bridge, journal, coordinator, sendEvent, executors, route } = harness();
    const configuration = { version: 1, settings: { mode: "writer" }, pinned_skills: ["draft"] };
    const original = bridge.request.getMockImplementation()!;
    bridge.request.mockImplementation(async (action, payload, onEvent) => {
      if (action === "runPrompt" && payload.runType !== "review") {
        expect(executors.get("lease-1")).toMatchObject({ root, sessionId: "fresh-id", runId: "run-1" });
      }
      return original(action, payload, onEvent);
    });
    await route("runPrompt", { projectRoot: root, sessionId: "source-id", freshSession: true, configuration, prompt: "Write", acceptance: "Deliver" });
    expect(bridge.request.mock.calls[0]).toEqual(["createSession", { projectRoot: root, sourceSessionId: "source-id", configuration }]);
    expect(bridge.request).toHaveBeenCalledWith("getConversationConfig", expect.objectContaining({ sessionId: "fresh-id", executionConfiguration: configuration }));
    expect(journal.start).toHaveBeenCalledWith(root, "fresh-id", expect.objectContaining({ sessionId: "fresh-id", freshSession: false }), expect.any(String), undefined);
    expect(coordinator.acquire).toHaveBeenCalledWith(root, "fresh-id", false, true, true, undefined);
    expect(bridge.request).toHaveBeenCalledWith("queueConversationRun", expect.objectContaining({ sessionId: "fresh-id", request: expect.objectContaining({ freshSession: false }) }));
    const runs = bridge.request.mock.calls.filter(([action]) => action === "runPrompt");
    expect(runs).toHaveLength(2);
    for (const [, payload] of runs) expect(payload).toMatchObject({ sessionId: "fresh-id", freshSession: false });
    expect(bridge.request.mock.calls.filter(([action]) => action === "createSession")).toHaveLength(1);
    expect(sendEvent).toHaveBeenCalledWith("core:event", expect.objectContaining({ event: expect.objectContaining({ type: "conversation.saved", session_id: "fresh-id" }) }));
    expect(executors.size).toBe(0);
  });

  it.each([
    { error: "Invalid source conversation." },
    { type: "session.created", session: {} },
  ])("does not acquire a run or write recovery state after creation fails: %j", async failure => {
    const { bridge, journal, coordinator, route } = harness();
    bridge.request.mockResolvedValueOnce(failure);
    await expect(route("runPrompt", { sessionId: "source-id", freshSession: true })).rejects.toThrow();
    expect(journal.start).not.toHaveBeenCalled();
    expect(coordinator.acquire).not.toHaveBeenCalled();
    expect(bridge.request).toHaveBeenCalledTimes(1);
  });

  it.each([
    { action: "resumePrompt", payload: {} },
    { action: "callViewTool", payload: {} },
    { action: "runPrompt", payload: { assistantId: "aio" } },
  ])("rejects incompatible fresh requests before creating state: %j", async ({ action, payload }) => {
    const { bridge, journal, route } = harness();
    await expect(route(action, { ...payload, sessionId: "source-id", freshSession: true })).rejects.toThrow(/fresh/i);
    expect(bridge.request).not.toHaveBeenCalled();
    expect(journal.start).not.toHaveBeenCalled();
  });

  it("leaves ordinary prompt identity unchanged", async () => {
    const { bridge, journal, route } = harness();
    await route("runPrompt", { sessionId: "source-id", prompt: "Continue" });
    expect(bridge.request.mock.calls.some(([action]) => action === "createSession")).toBe(false);
    expect(journal.start.mock.calls[0][1]).toBe("source-id");
  });

  it("replays durable requests without creating a second fresh conversation", async () => {
    const { root, bridge, journal, route } = harness();
    await bridge.request("createSession", { projectRoot: root, sourceSessionId: "source-id" });
    const request = { projectRoot: root, sessionId: "fresh-id", freshSession: false, prompt: "Write" };
    const native = queuedNative(root, "fresh-id", request);
    await route("runPrompt", { ...request, restoredRunId: "run-1" }, request, native);
    expect(bridge.request.mock.calls.filter(([action]) => action === "createSession")).toHaveLength(1);
    expect(bridge.request.mock.calls.filter(([action]) => action === "queueConversationRun")).toHaveLength(0);
    expect(journal.start.mock.calls[0]).toEqual([expect.any(String), "fresh-id", expect.objectContaining({ freshSession: false }), expect.any(String), "run-1"]);
  });

  it("routes stop only to the fresh conversation while its run is active", async () => {
    const { bridge, journal, route } = harness();
    const original = bridge.request.getMockImplementation()!;
    let started: () => void = () => {};
    const ready = new Promise<void>(resolve => { started = resolve; });
    let complete: (response: Record<string, unknown>) => void = () => {};
    bridge.request.mockImplementation((action, payload, onEvent) => {
      if (action === "runPrompt") {
        started();
        return new Promise(resolve => { complete = resolve; });
      }
      return original(action, payload, onEvent);
    });
    const running = route("runPrompt", { sessionId: "source-id", freshSession: true, prompt: "Write" });
    await ready;
    await expect(route("stopPrompt", { sessionId: "source-id" })).rejects.toThrow("No active run");
    await expect(route("stopPrompt", { sessionId: "fresh-id", runId: "run-1" })).resolves.toMatchObject({ state: "stopping" });
    complete({ result: { success: false, state: "cancelled", output_text: "" } });
    await running;
    expect(journal.finish).toHaveBeenCalledWith("run-1", expect.objectContaining({ state: "cancelled" }), "cancelled");
    expect(bridge.request).toHaveBeenCalledWith("stopPrompt", { sessionId: "fresh-id", runId: "run-1" });
  });
});

it("still rejects an AiO journal that points to a different physical worktree", async () => {
  const {root,bridge,journal,route,coordinator,isolate}=harness();
  const sessionId="aio-mainline";
  const executionRoot=path.join(root,"owned");
  const request={projectRoot:root,sessionId,assistantId:"aio",hostManaged:true,_native_started:true};
  const original=bridge.request.getMockImplementation()!;
  bridge.request.mockImplementation((action,payload,event) => action==="listConversationRuns"
    ? Promise.resolve({runs:[{id:"previous",session_id:sessionId,execution_root:path.toNamespacedPath(executionRoot),request}]})
    : original(action,payload,event));
  journal.list.mockResolvedValue([{id:"previous",projectRoot:root,sessionId,executionRoot:executionRoot+"-other",input:{assistantId:"aio"}}]);
  await expect(route("resumePrompt",{projectRoot:root,sessionId,assistantId:"aio"})).rejects.toThrow(/original task recovery record/);
  expect(coordinator.acquire).not.toHaveBeenCalled();
  expect(isolate).not.toHaveBeenCalled();
  expect(bridge.request.mock.calls.some(([action])=>action==="runPrompt" || action==="resumePrompt")).toBe(false);
});
