import { describe, expect, it } from "vitest";
import { browserDeliveryLabel, parseBrowserActivityFailure, parseBrowserDownloadReceipt, parseSavedBrowserFailure } from "./browser-result";
import { groupTranscriptMessages } from "./session-utils";
import type { SessionMessage } from "./types";

const error = "Browser adapter rejected the requested operation.";
const envelope = (delivery: "not_started" | "unknown" = "unknown") => ({
  success: false,
  output: "",
  error,
  data: { code: "adapter_rejected", delivery },
  status: "error",
});

function replay(name: string, content: string) {
  const message: SessionMessage = { role: "tool", name, content, tool_call_id: "local" };
  const [row] = groupTranscriptMessages([message], "local");
  if (row?.kind !== "activity") throw new Error("Expected a tool activity");
  return row.events[0];
}

describe("browser tool delivery feedback", () => {
  it.each([
    ["not_started", "未发送操作"],
    ["unknown", "操作结果不确定"],
  ] as const)("preserves %s across live activity and history", (delivery, label) => {
    const live = envelope(delivery);
    const content = JSON.stringify(live);
    const current = parseBrowserActivityFailure("browser", { ...live, event: "tool_result" });
    const saved = replay("browser", content);
    const restored = parseBrowserActivityFailure("browser", saved);
    expect(current).toEqual({ error, data: live.data });
    expect(restored).toEqual(current);
    expect(browserDeliveryLabel(restored!.data.delivery)).toBe(label);
    expect(saved).toMatchObject({ status: "error", success: false, error, output: content, data: live.data });
  });

  it.each([
    ["explicit success", "browser", JSON.stringify({ ...envelope(), success: true, status: "success" })],
    ["other tool", "file_ops", JSON.stringify(envelope())],
    ["invalid JSON", "browser", "{broken"],
    ["invalid success type", "browser", JSON.stringify({ ...envelope(), success: "false" })],
    ["invalid error type", "browser", JSON.stringify({ ...envelope(), error: 1 })],
    ["non-empty output", "browser", JSON.stringify({ ...envelope(), output: "raw text" })],
    ["unknown code", "browser", JSON.stringify({ ...envelope(), data: { code: "unsupported", delivery: "unknown" } })],
    ["completed value", "browser", JSON.stringify({ ...envelope(), data: { code: "adapter_rejected", delivery: "completed" } })],
    ["extra envelope field", "browser", JSON.stringify({ ...envelope(), extra: true })],
    ["oversize payload", "browser", JSON.stringify(envelope()) + " ".repeat(5000)],
  ])("retains existing behavior for %s", (_kind, name, content) => {
    expect(parseSavedBrowserFailure(name, content)).toBeNull();
    expect(replay(name, content)).toMatchObject({ output: content, status: "success" });
  });

  it("preserves legacy failures without inventing a delivery state", () => {
    const content = "Error: legacy browser rejection";
    expect(parseSavedBrowserFailure("browser", content)).toBeNull();
    expect(replay("browser", content)).toMatchObject({ output: content, status: "error" });
  });
});



describe("browser download receipt visibility", () => {
  const path = "样例/笔记.txt";
  const file = { path, bytes: 7, sha256: "ab".repeat(32) };
  const request = { action: "download", path };
  const data = { request_id: "local", delivery: "completed", observation_id: null, result: { type: "changed" }, file };
  const result = { success: true, output: JSON.stringify(data), error: null, data, status: "success" };
  const event = { ...result, arguments: request };

  it("shows exact path and byte count for live and matched persisted results", () => {
    expect(parseBrowserDownloadReceipt("browser", event)).toEqual({ path, bytes: 7 });
    const [row] = groupTranscriptMessages([
      { role: "assistant", content: "", tool_calls: [{ id: "local", type: "function", function: { name: "browser", arguments: JSON.stringify(request) } }] },
      { role: "tool", name: "browser", tool_call_id: "local", content: JSON.stringify(result) },
    ], "local");
    if (row?.kind !== "activity") throw new Error("Expected a tool activity");
    expect(row.events[0].output).toBe(JSON.stringify(result));
    expect(parseBrowserDownloadReceipt("browser", row.events[0])).toEqual({ path, bytes: 7 });
  });

  it.each([
    { success: false },
    { status: "cancelled" },
    { error: "Cancelled" },
    { data: { ...data, delivery: "unknown" } },
    { data: { ...data, delivery: "not_started" } },
    { data: { ...data, file: undefined } },
    { data: { ...data, result: { type: "observed" } } },
    { data: { ...data, file: { ...file, bytes: -1 } } },
    { data: { ...data, file: { ...file, bytes: 1.5 } } },
    { data: { ...data, file: { ...file, path: "other.txt" } } },
    { data: { ...data, file: { ...file, sha256: "invalid" } } },
    { arguments: { action: "upload", path } },
    { arguments: undefined },
    { data: undefined, output: "Legacy download finished." },
    { data: undefined, output: JSON.stringify(result), arguments: "{" },
    { data: undefined, output: JSON.stringify(result) + " ".repeat(5000) },
    { data: undefined, output: JSON.stringify({ ...result, extra: "legacy" }) },
  ])("does not turn missing, cancelled or malformed evidence into a receipt: %j", (override) => {
    expect(parseBrowserDownloadReceipt("browser", { ...event, ...override })).toBeNull();
  });

  it.each(["G:\\private\\receipt.txt", "https://fixture.invalid/x", "../escape.txt", "/absolute", "\\\\server\\file", "a/../b"])(
    "does not present a non-workspace-relative path: %s",
    candidate => {
      expect(parseBrowserDownloadReceipt("browser", { ...event, arguments: { ...request, path: candidate },
        data: { ...data, file: { ...file, path: candidate } } })).toBeNull();
    },
  );

  it("ignores equivalent-looking tool output from a different tool", () => {
    expect(parseBrowserDownloadReceipt("file_ops", event)).toBeNull();
  });
});


describe("saved browser cancellation before dispatch", () => {
  const cancelled = {
    success: false,
    output: "",
    error: "Run cancelled while waiting for approval.",
    data: { delivery: "not_started" },
    status: "cancelled",
  };

  it.each(["cancelled", "canceled"])("shows %s as an upload that was not sent", (status) => {
    const content = JSON.stringify({ ...cancelled, status });
    const expected = { error: cancelled.error, data: { code: "cancelled", delivery: "not_started" } };
    expect(parseSavedBrowserFailure("browser", content)).toEqual(expected);

    const [row] = groupTranscriptMessages([
      { role: "assistant", content: "", tool_calls: [{ id: "directory", type: "function",
        function: { name: "browser", arguments: JSON.stringify({ action: "upload", path: "fixture/" }) } }] },
      { role: "tool", name: "browser", tool_call_id: "directory", content },
    ], "local");
    if (row?.kind !== "activity") throw new Error("Expected a tool activity");
    const saved = row.events[0];
    expect(saved).toMatchObject({ status: "error", success: false, output: content, ...expected });
    expect(parseBrowserActivityFailure("browser", saved)).toEqual(expected);
    expect(parseBrowserActivityFailure("browser", { ...cancelled, status })).toBeNull();
  });

  it("recognizes neither a generic tool cancellation nor an unproven browser delivery", () => {
    const content = JSON.stringify(cancelled);
    expect(parseSavedBrowserFailure("file_ops", content)).toBeNull();
    expect(parseSavedBrowserFailure("browser", JSON.stringify({ ...cancelled, data: { delivery: "unknown" } }))).toBeNull();
    expect(parseSavedBrowserFailure("browser", JSON.stringify({ ...cancelled, status: "pending_approval" }))).toBeNull();
    expect(parseSavedBrowserFailure("browser", JSON.stringify({ ...cancelled, status: "error" }))).toBeNull();
    const adapterUnknown = JSON.stringify(envelope("unknown"));
    expect(parseBrowserActivityFailure("browser", replay("browser", adapterUnknown))).toEqual({
      error, data: { code: "adapter_rejected", delivery: "unknown" },
    });
  });

  it("does not reinterpret success, malformed metadata or unbounded output as cancelled", () => {
    const malformed = [
      { ...cancelled, success: true },
      { ...cancelled, data: { delivery: "not_started", extra: true } },
      { ...cancelled, error: "   " },
      { ...cancelled, error: "X".repeat(1025) },
      { ...cancelled, output: "unrelated output" },
      { ...cancelled, extra: true },
    ];
    for (const value of malformed) expect(parseSavedBrowserFailure("browser", JSON.stringify(value))).toBeNull();
    expect(parseSavedBrowserFailure("browser", JSON.stringify(cancelled) + " ".repeat(4096))).toBeNull();
    const success = JSON.stringify({ success: true, output: "Fixture upload succeeded.", error: null,
      data: { delivery: "completed" }, status: "success" });
    expect(parseSavedBrowserFailure("browser", success)).toBeNull();
    expect(replay("browser", success)).toMatchObject({ output: success, status: "success", success: true });
  });
});


describe("retired ordinary browser download approvals in history", () => {
  const expired = {
    success: false, output: "", error: "Human approval expired when the run was interrupted.",
    data: { delivery: "not_started", approval_id: "synthetic-expired-approval" }, status: "cancelled",
  };
  const raw = JSON.stringify(expired);
  const before = (action = "download"): SessionMessage => ({
    role: "assistant", content: "", tool_calls: [{ id:"recorded-approval", type:"function",
      function:{name:"browser",arguments:JSON.stringify({action,path:"reports/fixture.txt"})} }],
  });
  const after = (name = "browser"): SessionMessage =>
    ({role:"tool",name,tool_call_id:"recorded-approval",content:raw});
  function restored(messages: SessionMessage[]) {
    const [row] = groupTranscriptMessages(messages,"synthetic");
    if (row?.kind !== "activity") throw new Error("Expected a tool activity");
    return row.events[0];
  }

  it("recognizes an expired approval on the matched ordinary download without publishing its identifier", () => {
    const result = restored([before(),after()]);
    const expected = { error: expired.error, data: { code:"cancelled",delivery:"not_started" } };
    expect(result).toMatchObject({status:"error",success:false,output:raw,...expected});
    expect(parseBrowserActivityFailure("browser",result)).toEqual(expected);
    expect(parseBrowserDownloadReceipt("browser",result)).toBeNull();
    expect(result.data).not.toHaveProperty("approval_id");
  });

  it("does not extend the approval form to unbound, nonordinary or malformed results", () => {
    expect(parseSavedBrowserFailure("browser",raw)).toBeNull();
    for (const messageSet of [[after()],[before(),after("file_ops")],[before("upload"),after()],[before("download_post"),after()],[before("unrecognized"),after()]]) {
      expect(parseBrowserActivityFailure("browser",restored(messageSet))).toBeNull();
    }
    for (const override of [
      {status:"error"}, {status:"canceled"}, {success:true}, {output:"raw extra"},
      {data:{delivery:"unknown",approval_id:"with-uncertain-delivery"}},
      {data:{delivery:"not_started",approval_id:null}}, {data:{delivery:"not_started",approval_id:""}},
      {data:{delivery:"not_started",approval_id:"x".repeat(129)}}, {data:{delivery:"not_started",approval_id:"path/forbidden"}},
      {data:{...expired.data,third:"unexpected"}}, {extra:true},
    ]) {
      expect(parseSavedBrowserFailure("browser",JSON.stringify({...expired,...override}),{action:"download"})).toBeNull();
    }
  });

  it("preserves the original host cancellation form and a true ordinary success", () => {
    const host = JSON.stringify({...expired,data:{delivery:"not_started"}});
    expect(parseSavedBrowserFailure("browser",host)).toEqual({error:expired.error,data:{code:"cancelled",delivery:"not_started"}});
    const done = JSON.stringify({success:true,output:"Fixture completed.",error:null,data:{delivery:"completed"},status:"success"});
    const saved = restored([before(),{...after(),content:done}]);
    expect(saved).toMatchObject({success:true,status:"success",output:done});
    expect(parseSavedBrowserFailure("browser",done,{action:"download"})).toBeNull();
  });
});

