import { describe, expect, it } from "vitest";
import { groupTranscriptMessages, inlineStaticTurnMessages, messageReasoningText, previousTurnBoundary, resolveToolResultNames, reuseSessionMessages, refreshSessionWindow, sessionIsEmpty, toolCallNames, toolCallRecords, visibleSessionMessages } from "./session-utils";
import type { LiveTurn, SessionState } from "./types";
import nativeMcpAppTool from "./fixtures/native-c04-mcp-app-tool.json";

describe("inline static turns", () => {
  const turn: LiveTurn = { userText: "Show the supplied data", assistantText: "Answer", reasoningText: "Native thought", events: [], error: "",
    segments: [{ kind: "reasoning", text: "Native thought" }, { kind: "assistant", text: "Answer" }] };
  it("preserves the exact text and native reasoning in the eventual history slots", () => {
    expect(inlineStaticTurnMessages(turn)).toEqual([
      { role: "user", content: "Show the supplied data" },
      { role: "assistant", content: "Answer", reasoning_content: "Native thought" },
    ]);
  });
  it.each<Partial<LiveTurn>>([
    { resumed: true }, { stopped: true }, { error: "Provider failed" },
    { attachments: [{ name: "image.png", relativePath: "image.png", size: 64 }] },
    { events: [{ event: "tool_start", tool_name: "file_ops" }] },
    { events: [{ type: "approval.request" }] },
    { segments: [{ kind: "view", view: { sessionId: "s", viewId: "v", revision: 1, title: "Chart", summary: "Live view", status: "ready" } }] },
    { segments: [{ kind: "assistant", text: "Answer" }, { kind: "reasoning", text: "Native thought" }] },
    { segments: [{ kind: "assistant", text: "First" }, { kind: "assistant", text: "Answer" }] },
    { assistantText: "A corrected final answer" },
  ])("keeps structured, interrupted or interleaved turns on the existing path (%j)", patch => {
    expect(inlineStaticTurnMessages({ ...turn, ...patch })).toBeNull();
  });
});

const session = (messages: SessionState["messages"]): SessionState => ({
  id: "session-1",
  name: "Conversation",
  created_at: "",
  updated_at: "",
  metadata: {},
  messages,
});

describe("session interaction helpers", () => {
  it("retains expanded history and message identities when a paged turn completes", async () => {
    const messages = Array.from({length:120}, (_, index) => ({role:'user',content:`message ${1080+index}`}));
    const previous = {...session(messages), before:1080, total:1200, revision:1};
    const incoming = {...session([...JSON.parse(JSON.stringify(messages.slice(62))),{role:'user',content:'next'},{role:'assistant',content:'answer'}]),before:1142,total:1202,revision:2};
    const refreshed = await refreshSessionWindow(previous,incoming);
    expect(refreshed.before).toBe(1080);
    expect(refreshed.messages).toHaveLength(122);
    messages.forEach((message,index)=>expect(refreshed.messages[index]).toBe(message));
    expect(refreshed.messages.slice(-2)).toEqual(incoming.messages.slice(-2));
  });

  it("loads missing new-turn pages without dropping expanded history or duplicating rows", async () => {
    const messages = Array.from({length:360}, (_, index) => ({role:'user',content:`message ${940+index}`}));
    const previous = {...session(messages.slice(0,60)),before:940,total:1000,revision:1};
    const page = (end:number) => ({...session(JSON.parse(JSON.stringify(messages.slice(Math.max(0,end-1000),end-940)))),before:Math.max(940,end-60),total:1300,revision:2});
    const requested:number[]=[];
    const refreshed = await refreshSessionWindow(previous,page(1300),async before=>{requested.push(before);return page(before);});
    expect(requested).toEqual([1240,1180,1120,1060]);
    expect(refreshed.before).toBe(940);
    expect(refreshed.messages).toEqual(messages);
    previous.messages.forEach((message,index)=>expect(refreshed.messages[index]).toBe(message));
  });

  it("retains a loaded window when only configuration changes, and resets it after rewind", async () => {
    const messages = Array.from({length:120}, (_, index) => ({role:'user',content:`message ${index}`}));
    const previous = {...session(messages),before:null,total:120,revision:1};
    const changed = {...session(messages.slice(60)),before:60,total:120,revision:2,metadata:{rules:'new'}};
    expect(await refreshSessionWindow(previous,changed)).toEqual({...changed,before:null,messages});
    const rewind = {...session(messages.slice(0,40)),before:null,total:40,revision:3};
    expect(await refreshSessionWindow(previous,rewind)).toEqual(rewind);
  });

  it("rejects pages from another revision instead of combining inconsistent histories", async () => {
    const previous={...session([{role:'user',content:'old'}]),before:null,total:1,revision:1};
    const incoming={...session([{role:'assistant',content:'tail'}]),before:80,total:81,revision:2};
    await expect(refreshSessionWindow(previous,incoming,async()=>({...incoming,before:20,revision:3}))).rejects.toThrow('Conversation changed');
  });

  it.each([0, 1])("preserves visible message identities when workspace memory is inserted at raw offset %s", offset => {
    const previous = [{ role: "user", content: "question" }, { role: "assistant", content: "answer", reasoning_content: "original trace" }];
    const incoming = JSON.parse(JSON.stringify(previous));
    incoming.splice(offset, 0, { role: "system", content: "new workspace memory" });
    incoming.push({ role: "user", content: "next question" });
    const restored = reuseSessionMessages(previous, incoming);
    const visible = visibleSessionMessages(restored);
    expect(visible[0]).toBe(previous[0]);
    expect(visible[1]).toBe(previous[1]);
    expect(restored[offset]).toBe(incoming[offset]);
    expect(restored).toEqual(incoming);
  });

  it("keeps refreshed hidden memory and changed reasoning instead of reusing stale records", () => {
    const previous = [{ role: "system", content: "old memory" }, { role: "user", content: "question" }, { role: "assistant", content: "answer", reasoning_content: "old trace" }];
    const incoming = [{ role: "system", content: "new memory" }, { role: "user", content: "question" }, { role: "assistant", content: "answer", reasoning_content: "new trace" }];
    const restored = reuseSessionMessages(previous, incoming);
    expect(restored).toEqual(incoming);
    expect(restored[0]).toBe(incoming[0]);
    expect(restored[1]).toBe(previous[1]);
    expect(restored[2]).toBe(incoming[2]);
  });
  it("keeps native reasoning from a failed answerless attempt visible in restored history", () => {
    const reasoning = "  The system prompt says to use tools. Raw model output.\n";
    const rows = groupTranscriptMessages([{ role: "assistant", content: null, reasoning_content: reasoning }]);
    expect(rows).toEqual([{ kind: "message", index: 0, message: { role: "assistant", content: null, reasoning_content: reasoning } }]);
    expect(messageReasoningText(rows[0].kind === "message" ? rows[0].message : { role: "assistant", content: null })).toBe(reasoning);
  });

  it("groups stored calls with matching results after their commentary", () => {
    const rows = groupTranscriptMessages([
      { role: "user", content: "Build it" },
      { role: "assistant", content: "Inspect first", tool_calls: [
        { id: "a", function: { name: "read_file", arguments: '{"path":"app.py"}' } },
        { id: "b", function: { name: "read_file", arguments: '{"path":"tests.py"}' } },
      ] },
      { role: "tool", tool_call_id: "b", content: "tests source" },
      { role: "tool", tool_call_id: "a", content: "app source" },
      { role: "assistant", content: "Verified" },
    ]);
    expect(rows.map(row => row.kind)).toEqual(["message", "message", "activity", "message"]);
    expect(rows[2]).toMatchObject({ events: [
      { tool_call_id: "a", output: "app source" }, { tool_call_id: "b", output: "tests source" },
    ] });
    expect(rows[1]).toMatchObject({ message: { content: "Inspect first", tool_calls: [] } });
  });
  it("restores Thinking Tool lifecycle failures from native JSON without merging them into provider reasoning", () => {
    const rows = groupTranscriptMessages([
      { role: "user", content: "Inspect the public evidence" },
      { role: "assistant", content: "Provisional text", reasoning_content: "Native trace", tool_calls: [
        { id: "think-native", function: { name: "deep_think", arguments: '{"thought":"Public evidence"}' } },
      ] },
      { role: "tool", tool_call_id: "think-native", content: JSON.stringify({ success: false, output: "", error: "No reasoning was supplied." }) },
    ]);
    expect(rows[1]).toMatchObject({ kind: "message", message: { content: null, reasoning_content: "Native trace", tool_calls: [] } });
    expect(rows[2]).toMatchObject({ kind: "activity", events: [{
      tool_call_id: "think-native", arguments: '{"thought":"Public evidence"}', success: false, status: "error", error: "No reasoning was supplied.",
    }] });
    expect(JSON.stringify(rows)).not.toContain("Provisional text");
  });

  it("does not turn a successful Thinking Tool confirmation into public reasoning or a final answer", () => {
    const rows = groupTranscriptMessages([
      { role: "assistant", content: null, tool_calls: [{ id: "think-ok", function: { name: "think", arguments: '{"thought":"Public analysis"}' } }] },
      { role: "tool", tool_call_id: "think-ok", content: JSON.stringify({ success: true, output: "Thought recorded. Now act on it -- call a real tool or answer the user.", data: { tag: "think_tool", thought: "Public analysis" } }) },
    ]);
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ kind: "activity", events: [{ tool_name: "think", success: true, status: "success", arguments: '{"thought":"Public analysis"}' }] });
  });

  it("restores a result-only Thinking Tool page from its typed public summary data", () => {
    const rows = groupTranscriptMessages([
      { role: "tool", tool_call_id: "paged-think", name: "deep_think", content: JSON.stringify({ success: true, output: "Thought recorded. Now act on it: Read the file", data: { tag: "think_tool", thought: "Paged public evidence", topic: "Page boundary", next_step: "Read the file", characters: 21 } }) },
    ]);
    expect(rows).toMatchObject([{ kind: "activity", events: [{ tool_name: "deep_think", tool_call_id: "paged-think", success: true, arguments: { thought: "Paged public evidence", topic: "Page boundary", next_step: "Read the file" } }] }]);
  });

  it("keeps one Thinking Tool call when a saved lifecycle is repeated", () => {
    const call = { role: "assistant", content: null, tool_calls: [{ id: "replayed-think", function: { name: "deep_think", arguments: '{"thought":"Only once"}' } }] };
    const result = { role: "tool", tool_call_id: "replayed-think", content: JSON.stringify({ success: true, output: "Thought recorded." }) };
    const rows = groupTranscriptMessages([call, result, call, result]);
    expect(rows).toHaveLength(1);
    expect(rows[0]).toMatchObject({ kind: "activity", events: [{ tool_call_id: "replayed-think", success: true }] });
    if (rows[0].kind === "activity") expect(rows[0].events).toHaveLength(1);
  });

  it("does not merge Thinking Tool calls from separate user turns even when IDs and arguments repeat", () => {
    const call = { role: "assistant", content: null, tool_calls: [{ id: "reused-id", function: { name: "deep_think", arguments: '{"thought":"Same public evidence"}' } }] };
    const result = { role: "tool", tool_call_id: "reused-id", content: JSON.stringify({ success: true, output: "Thought recorded." }) };
    const rows = groupTranscriptMessages([{ role: "user", content: "First turn" }, call, result, { role: "user", content: "Second turn" }, call, result]);
    const activities = rows.filter(row => row.kind === "activity");
    expect(activities).toHaveLength(2);
    expect(activities.every(row => row.events.length === 1 && row.events[0].success === true)).toBe(true);
  });

  it("keeps separate ID-less Thinking Tool calls instead of deduplicating their text", () => {
    const call = { role: "assistant", content: null, tool_calls: [{ function: { name: "deep_think", arguments: '{"thought":"Same text"}' } }] };
    const rows = groupTranscriptMessages([call, call]);
    expect(rows[0]).toMatchObject({ kind: "activity", events: [{ tool_name: "deep_think" }, { tool_name: "deep_think" }] });
    if (rows[0].kind === "activity") expect(rows[0].events).toHaveLength(2);
  });

  it("restores an unnamed Thinking Tool result by its native data tag without reclassifying other tools", () => {
    const content = JSON.stringify({ success: true, output: "Thought recorded.", data: { tag: "think_tool", thought: "Tagged public evidence", topic: "", next_step: "" } });
    const rows = groupTranscriptMessages([{ role: "tool", tool_call_id: "tagged", content }]);
    expect(rows[0]).toMatchObject({ kind: "activity", events: [{ tool_name: "deep_think", arguments: { thought: "Tagged public evidence", topic: "", next_step: "" } }] });
    const ordinary = groupTranscriptMessages([{ role: "tool", tool_call_id: "read", name: "read_file", content }]);
    expect(ordinary[0]).toMatchObject({ kind: "activity", events: [{ tool_name: "read_file" }] });
  });

  it("does not treat hidden workspace memory as a visible conversation", () => {
    const messages = [{ role: "system", content: "memory" }];
    expect(visibleSessionMessages(messages)).toEqual([]);
    expect(sessionIsEmpty(session(messages))).toBe(true);
  });

  it("rewinds to the beginning of the latest user turn", () => {
    const messages = [
      { role: "system", content: "memory" },
      { role: "user", content: "one" },
      { role: "assistant", content: "answer one" },
      { role: "user", content: "two" },
      { role: "assistant", content: null },
      { role: "tool", content: "result" },
    ];
    expect(previousTurnBoundary(messages)).toBe(3);
  });

  it("extracts persisted tool call names without rendering empty assistant cards", () => {
    expect(toolCallNames({ role: "assistant", content: null, tool_calls: [{ function: { name: "read_file" } }] })).toEqual([
      "read_file",
    ]);
  });

  it("keeps tool arguments available for technical activity disclosures", () => {
    expect(toolCallRecords({
      role: "assistant",
      content: null,
      tool_calls: [{ function: { name: "read_file", arguments: { path: "src/App.tsx" } } }],
    })).toEqual([{ name: "read_file", arguments: '{\n  "path": "src/App.tsx"\n}' }]);
  });

  it("omits RATS tool arguments from UI activity records", () => {
    expect(toolCallRecords({
      role: "assistant",
      content: null,
      tool_calls: [{ function: { name: "rats_reverie_engine_ping", arguments: { token: "secret" } } }],
    })).toEqual([{ name: "rats_reverie_engine_ping", arguments: "" }]);
  });

  it("normalizes provider-specific reasoning fields", () => {
    expect(messageReasoningText({ role: "assistant", content: "", reasoning_content: "native" })).toBe("native");
    expect(messageReasoningText({ role: "assistant", content: "", thinking: [{ text: "provider" }, { text: "trace" }] })).toBe("provider\ntrace");
    expect(messageReasoningText({ role: "assistant", content: "", analysis: { content: "analysis" } })).toBe("analysis");
  });

  it("uses the matching model call name for persisted tool results", () => {
    const messages = resolveToolResultNames([
      { role: "assistant", content: "", tool_calls: [{ id: "call-1", function: { name: "serial_novel" } }] },
      { role: "tool", content: "done", tool_call_id: "call-1" },
    ]);
    expect(messages[1].name).toBe("serial_novel");
  });
});

// Reconstructing an interactive view from a reloaded transcript: the live
// view_ready event is gone, so the render_view tool result must become a `view`
// row carrying the opaque handle (dereferenced later via getView). The handle is
// bound to the kernel session, which the renderer threads in -- the stored text
// never carries it. A render_view FAILURE must stay an ordinary activity row so
// errors remain visible and nothing fabricates a view.
describe("view timeline reconstruction", () => {
  it("restores the exact native MCP App JSON handle after the live turn becomes history", () => {
    const rows = groupTranscriptMessages([nativeMcpAppTool.message], nativeMcpAppTool.session_id);
    const view = JSON.parse(nativeMcpAppTool.message.content).data.view;
    expect(rows).toEqual([expect.objectContaining({ kind: "view", view: expect.objectContaining({
      sessionId: nativeMcpAppTool.session_id, viewId: view.view_id, revision: view.revision,
      title: view.title, summary: view.summary, schemaVersion: view.schema_version,
    }) })]);
    expect(JSON.stringify(rows)).not.toContain("structuredContent");
  });

  it("does not restore native MCP handles from failed, malformed or other-session results", () => {
    const content = JSON.parse(nativeMcpAppTool.message.content);
    for (const invalid of [
      { ...content, success: false },
      { ...content, data: { ...content.data, view: { ...content.data.view, revision: 0 } } },
      { ...content, data: { ...content.data, view: { ...content.data.view, session_id: "another-session" } } },
    ]) {
      const rows = groupTranscriptMessages([{ ...nativeMcpAppTool.message, content: JSON.stringify(invalid) }], nativeMcpAppTool.session_id);
      expect(rows.some(row => row.kind === "view")).toBe(false);
    }
    const ordinary = groupTranscriptMessages([{ ...nativeMcpAppTool.message, name: "read_file" }], nativeMcpAppTool.session_id);
    expect(ordinary.some(row => row.kind === "view")).toBe(false);
  });

  it("restores a registered MCP App handle while keeping plain MCP text as activity", () => {
    const rows = groupTranscriptMessages([
      { role: "assistant", content: "", tool_calls: [{ id: "mcp-1", function: { name: "mcp_official_get_time" } }] },
      { role: "tool", tool_call_id: "mcp-1", content: "2026-10-16T14:00:00Z\nInteractive view ready (view_id=v123, revision=1)." },
      { role: "assistant", content: "", tool_calls: [{ id: "mcp-2", function: { name: "mcp_fixture_missing" } }] },
      { role: "tool", tool_call_id: "mcp-2", content: "Useful text. UI unavailable." },
    ], "session");
    expect(rows.filter(x => x.kind === "view")).toEqual([expect.objectContaining({ view: expect.objectContaining({ viewId: "v123", sessionId: "session" }) })]);
    expect(JSON.stringify(rows)).toContain("Useful text. UI unavailable.");
  });

  const ready = (callId: string, viewId: string, revision: number, title: string, summary: string) => ({
    role: "tool" as const,
    tool_call_id: callId,
    name: "render_view",
    content:
      `Interactive view ready: "${title}" (view_id=${viewId}, revision=${revision}). ` +
      `It is shown to the user in the Reverie view panel. Summary: ${summary}`,
  });

  it("reconstructs a render_view result as a view row carrying the kernel-bound handle", () => {
    const rows = groupTranscriptMessages([
      { role: "user", content: "chart it" },
      { role: "assistant", content: "", tool_calls: [{ id: "c1", function: { name: "render_view" } }] },
      ready("c1", "vabc123", 1, "Sales", "Q3 bars."),
    ], "sess-9");
    expect(rows.map((row) => row.kind)).toEqual(["message", "view"]);
    expect(rows[1]).toMatchObject({
      kind: "view",
      view: { sessionId: "sess-9", viewId: "vabc123", revision: 1, title: "Sales", summary: "Q3 bars.", status: "ready" },
    });
  });

  it("collapses revisions of one view to a single row at the highest revision", () => {
    const rows = groupTranscriptMessages([
      { role: "assistant", content: "", tool_calls: [{ id: "c1", function: { name: "render_view" } }] },
      ready("c1", "vabc", 1, "Chart", "first"),
      { role: "assistant", content: "", tool_calls: [{ id: "c2", function: { name: "render_view" } }] },
      ready("c2", "vabc", 2, "Chart v2", "second"),
    ], "sess-1");
    expect(rows.filter((row) => row.kind === "view")).toHaveLength(1);
    expect(rows[0]).toMatchObject({ kind: "view", view: { viewId: "vabc", revision: 2, title: "Chart v2", summary: "second" } });
  });

  it("keeps a failed render_view as an activity row, never a view", () => {
    const rows = groupTranscriptMessages([
      { role: "assistant", content: "", tool_calls: [{ id: "c1", function: { name: "render_view" } }] },
      { role: "tool", tool_call_id: "c1", name: "render_view", content: "render_view rejected the artifact: artifact resolves outside the workspace and is refused." },
    ], "sess-1");
    expect(rows).toHaveLength(1);
    expect(rows[0].kind).toBe("activity");
  });
});

describe("gap-page completeness", () => {
  const messages = Array.from({length:7},(_,i)=>({role:"user",content:"synthetic-"+i}));
  const previous={...session(messages.slice(0,2)),before:null,total:2,revision:1};
  const incoming={...session(messages.slice(5)),before:5,total:7,revision:2};
  const page={...session(messages.slice(2,5)),before:2,total:7,revision:2};
  it.each([
    ["short", {messages:page.messages.slice(0,2)}],
    ["overlong", {messages:messages.slice(1,5)}],
    ["contradictory total", {total:8}],
    ["negative cursor", {before:-1,messages:messages.slice(0,6)}],
  ] as const)("does not certify a %s gap reply as a fully loaded transcript", async (_case,patch)=>{
    const requested:number[]=[];
    await expect(refreshSessionWindow(previous,incoming,async cursor=>{
      requested.push(cursor);
      return {...page,...patch};
    })).rejects.toThrow("Conversation changed while refreshing history; reload it.");
    expect(requested).toEqual([5]);
    expect(previous.messages).toEqual(messages.slice(0,2));
  });
  it("merges a valid gap page overlapping the loaded window without duplicating rows", async()=>{
    const loaded=await refreshSessionWindow(previous,incoming,async()=>({...page,before:1,messages:messages.slice(1,5)}));
    expect(loaded.messages).toEqual(messages);
    expect(loaded.before).toBeNull();
    expect(loaded.messages[0]).toBe(previous.messages[0]);
  });
  it("retains a contiguous compatible gap without requiring an old reply to report a total", async()=>{
    const loaded=await refreshSessionWindow(previous,incoming,async()=>({...page,total:undefined}));
    expect(loaded.messages).toEqual(messages);
    expect(loaded.before).toBeNull();
  });
});
