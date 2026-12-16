import { describe, expect, it } from "vitest";
import { isThinkTool, thinkToolResult, thinkToolText } from "./thinking-tool";

describe("thinking tool identity", () => {
  it("recognizes every spelling the model may use", () => {
    for (const name of ["deep_think", "think", "think_tool", "deep_thinking"]) {
      expect(isThinkTool(name)).toBe(true);
      expect(isThinkTool(`  ${name.toUpperCase()}  `)).toBe(true);
    }
  });

  it("does not claim ordinary tools", () => {
    for (const name of ["command_exec", "codebase-retrieval", "thinking_output", "", null, undefined]) {
      expect(isThinkTool(name)).toBe(false);
    }
  });
});

describe("thinking tool native results", () => {
  it("reads explicit native failure without mistaking the JSON envelope for success", () => {
    expect(thinkToolResult('{"success":false,"output":"","error":"No reasoning was supplied."}')).toEqual({ success: false, error: "No reasoning was supplied." });
    expect(thinkToolResult({ success: true, output: "Thought recorded." })).toEqual({ success: true, error: "" });
  });

  it("reconstructs only typed public summary data and preserves its text", () => {
    expect(thinkToolResult({ success: true, data: { tag: "think_tool", thought: "  Evidence 原文😀\r\n  ", topic: "Topic", next_step: "Read it" } })).toEqual({ success: true, error: "", arguments: { thought: "  Evidence 原文😀\r\n  ", topic: "Topic", next_step: "Read it" } });
    expect(thinkToolResult({ success: true, data: { tag: "other", thought: "Not a Thinking Tool summary" } })).toEqual({ success: true, error: "" });
    expect(thinkToolResult({ success: true, data: { tag: "think_tool", thought: { text: "not typed" } } })).toEqual({ success: true, error: "" });
  });

  it("does not reinterpret legacy text or malformed envelopes as typed results", () => {
    for (const value of ["Thought recorded.", "{\"success\":false", [], null, { success: "false" }, { thought: "Arguments, not a result" }]) expect(thinkToolResult(value)).toBeNull();
  });
});

describe("thinking tool body", () => {
  it("builds one block from topic, thought, and next step", () => {
    const text = thinkToolText({
      topic: "  Retrieval channel  ",
      thought: "Scores are computed twice.",
      next_step: "Read the ranker.",
    });

    expect(text).toBe("**Retrieval channel**\n\nScores are computed twice.\n\nNext: Read the ranker.");
  });

  it("reads the arguments the bridge sends as a JSON string", () => {
    expect(thinkToolText(JSON.stringify({ thought: "Just this." }))).toBe("Just this.");
  });

  it("shows a half-streamed call verbatim rather than nothing", () => {
    expect(thinkToolText('{"thought": "still arriving')).toBe('{"thought": "still arriving');
  });

  it("returns nothing when there is nothing to show", () => {
    expect(thinkToolText("")).toBe("");
    expect(thinkToolText("   ")).toBe("");
    expect(thinkToolText({})).toBe("");
    expect(thinkToolText(null)).toBe("");
    expect(thinkToolText([1, 2])).toBe("");
  });

  it("renders structured fields as JSON rather than object coercions", () => {
    expect(thinkToolText({
      topic: { subject: "证据😀" },
      thought: [{ fact: "实际输出" }, "  Next observation.  ", null],
      next_step: { action: "inspect", paths: ["原文.txt"] },
    })).toBe('**{"subject":"证据😀"}**\n\n{"fact":"实际输出"}\nNext observation.\n\nNext: {"action":"inspect","paths":["原文.txt"]}');
  });

  it("joins a thought the model sent as a list of steps", () => {
    expect(thinkToolText({ thought: ["First.", "  ", "Second."] })).toBe("First.\nSecond.");
  });
});
