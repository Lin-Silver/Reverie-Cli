import { describe, expect, it } from "vitest";
import nativeRecovery from "../src/fixtures/native-c07-recovery.json";

import {
  assertCoreAction,
  assertCoreResponse,
  normalizeCorePayload,
} from "./core-actions";

describe("core protocol runtime boundary", () => {
  it("requires the operation-bound frozen c09 memory envelope at the Electron boundary", () => {
    for(const action of ["previewLegacyMemoryImport","correctMemory","deleteMemory","importLegacyMemory"] as const){
      expect(assertCoreAction(action)).toBe(action);
      const type=action==="previewLegacyMemoryImport"?"memory.import-plan":"memory.mutation";
      expect(assertCoreResponse(action,{type,operation_id:"reviewed-client-operation",memory:{}}).type).toBe(type);
      expect(()=>assertCoreResponse(action,{type,memory:{}})).toThrow(/operation_id/);
      expect(()=>assertCoreResponse(action,{type,operation_id:"reviewed-client-operation"})).toThrow(/memory/);
    }
  });
  it("accepts the frozen native recovery inspection and operation-bound result envelopes", () => {
    expect(assertCoreAction("getRecovery")).toBe("getRecovery");
    expect(assertCoreResponse("getRecovery", nativeRecovery.inspection).type).toBe("recovery");
    expect(() => assertCoreResponse("getRecovery", { type: "recovery" })).toThrow(/recovery/);
    expect(assertCoreResponse("rollbackCheckpoint", nativeRecovery.completed).type).toBe("rollback.result");
    const { operation_id: _operation, ...unbound } = nativeRecovery.completed;
    expect(() => assertCoreResponse("rollbackCheckpoint", unbound)).toThrow(/operation_id/);
  });
  it("accepts declared actions and object payloads", () => {
    expect(assertCoreAction("initialize")).toBe("initialize");
    expect(assertCoreAction("getState")).toBe("getState");
    expect(normalizeCorePayload({ projectRoot: "C:/workspace" })).toEqual({ projectRoot: "C:/workspace" });
  });

  it("requires the actual native video catalogue and media edit envelopes", () => {
    for (const action of ["getVideoModelSources", "refreshVideoModelSources"] as const) {
      expect(assertCoreAction(action)).toBe(action);
      expect(assertCoreResponse(action, { type: "video-models", videoModels: {} }).type).toBe("video-models");
      expect(() => assertCoreResponse(action, { type: "video-models" })).toThrow(/videoModels/);
    }
    expect(assertCoreAction("selectVideoModel")).toBe("selectVideoModel");
    expect(() => assertCoreResponse("selectVideoModel", { type: "video-model.selected", selected: {} })).toThrow(/videoModels/);
    for (const action of ["setMediaConfig", "migrateMediaConfig"] as const) {
      expect(assertCoreAction(action)).toBe(action);
      expect(assertCoreResponse(action, { type: "media.updated", settings: {}, workspace: {} }).type).toBe("media.updated");
      expect(() => assertCoreResponse(action, { type: "media.updated", settings: {} })).toThrow(/workspace/);
    }
  });

  it("rejects undeclared actions and non-object payloads", () => {
    expect(() => assertCoreAction("typoAction")).toThrow(/Unsupported Reverie core action/);
    expect(() => normalizeCorePayload("not-an-object")).toThrow(/payload must be an object/);
  });

  it("detects response discriminant and required-field drift", () => {
    expect(assertCoreResponse("initialize", { type: "state", state: {} }).type).toBe("state");
    expect(() => assertCoreResponse("initialize", { type: "session", state: {} })).toThrow(/protocol mismatch/);
    expect(() => assertCoreResponse("initialize", { type: "state" })).toThrow(/missing: state/);
    expect(() => assertCoreResponse("compactContext", { type: "context.compacted", success: true })).toThrow(/missing: message, session, sessions, recovery, context_engine/);
  });

  it("requires a durable identity on steering acknowledgments", () => {
    const reply = {type:"run.control",state:"waiting",run_id:"run"};
    expect(() => assertCoreResponse("steerPrompt",reply)).toThrow(/message_id/);
    expect(assertCoreResponse("steerPrompt",{...reply,message_id:"persisted-id"}).message_id).toBe("persisted-id");
  });

  it("keeps user answers separate from permission approvals", () => {
    expect(assertCoreAction("resolveUserInput")).toBe("resolveUserInput");
    expect(assertCoreResponse("resolveUserInput",{type:"user.resolved",question_id:"question"}).question_id).toBe("question");
    expect(() => assertCoreResponse("resolveApproval",{type:"user.resolved",question_id:"question"})).toThrow(/protocol mismatch/);
  });
  it('requires the complete native LSP status envelope for inspection and both controls',()=>{
    for(const action of ['getLspStatus','setLspTrust','setLspEnabled'] as const){
      expect(assertCoreAction(action)).toBe(action);
      expect(assertCoreResponse(action,{type:'lsp.status',project_root:'project',servers:[],runtime:{servers:[]}}).type).toBe('lsp.status');
      expect(()=>assertCoreResponse(action,{type:'lsp.status',project_root:'project',servers:[]})).toThrow(/missing: runtime/);
    }
  });
  it("requires complete transcript export content and companion metadata", () => {
    expect(assertCoreAction("forkSession")).toBe("forkSession");
    expect(assertCoreAction("rewindSession")).toBe("rewindSession");
    expect(assertCoreAction("exportSession")).toBe("exportSession");
    const response = {type:"session.exported",filename:"session.json",content:"{}",companions:[],message_count:73,revision:4};
    expect(assertCoreResponse("exportSession",response).message_count).toBe(73);
    const {companions, ...incomplete} = response;
    expect(() => assertCoreResponse("exportSession",incomplete)).toThrow(/missing: companions/);
  });
  it("keeps Connector control distinct from MCP execution and config replies",()=>{
    expect(assertCoreAction('clearConnectorCredentials')).toBe('clearConnectorCredentials');
    expect(()=>assertCoreResponse('listMcp',{type:'mcp',mcp:{},servers:[]})).toThrow(/effective_server_ids/);
    expect(()=>assertCoreResponse('authorizeConnector',{type:'connector.control',authorization_id:'auth',cancelled:true})).toThrow(/protocol mismatch/);
    expect(assertCoreResponse('cancelConnectorAuthorization',{type:'connector.control',authorization_id:'auth',cancelled:true}).cancelled).toBe(true);
  });
  it("keeps prepared plugin content separate from activation and complete inspection",()=>{
    expect(assertCoreAction('preparePlugin')).toBe('preparePlugin');
    expect(assertCoreResponse('preparePlugin',{type:'plugin.prepared',plugin_id:'one',candidate:{},plugins:{}}).type).toBe('plugin.prepared');
    expect(()=>assertCoreResponse('activatePlugin',{type:'plugin.prepared',plugin_id:'one',candidate:{},plugins:{}})).toThrow(/protocol mismatch/);
    expect(()=>assertCoreResponse('inspectPlugin',{type:'plugin.inspect',plugin_id:'one',record:{}})).toThrow(/missing: active, revision/);
    expect(assertCoreResponse('stopPluginOperation',{type:'plugin.control',operation_id:'job',cancelled:true}).cancelled).toBe(true);
  });
});
