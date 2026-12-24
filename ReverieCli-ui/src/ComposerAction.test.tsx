// @vitest-environment jsdom
import { act, cleanup, render, screen } from "@testing-library/react";
import { fireEvent } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ComposerAction } from "./ComposerAction";

afterEach(cleanup);

describe("ComposerAction", () => {
  it("keeps one primary control as send, pause, stopping and continue", () => {
    const send=vi.fn(), pause=vi.fn(), resume=vi.fn();
    const props={send,pause,resume,labels:{send:"Send",pause:"Stop request",stopping:"Stopping",resume:"Continue"},canSend:true,disabled:false};
    const {rerender}=render(<ComposerAction {...props} running={false} stopping={false} resumable={false}/>);
    const control=screen.getByRole("button",{name:"Send"});
    fireEvent.click(control);
    rerender(<ComposerAction {...props} running stopping={false} resumable={false}/>);
    expect(screen.getByRole("button",{name:"Stop request"})).toBe(control);
    fireEvent.click(control);
    rerender(<ComposerAction {...props} running stopping resumable={false}/>);
    expect(screen.getByRole("button",{name:"Stopping"})).toBe(control);
    expect(control).toHaveProperty("disabled",false);
    expect(control.getAttribute("aria-disabled")).toBe("true");
    expect(control.getAttribute("aria-busy")).toBe("true");
    fireEvent.click(control);
    fireEvent.click(control);
    rerender(<ComposerAction {...props} running={false} stopping={false} resumable/>);
    expect(screen.getByRole("button",{name:"Continue"})).toBe(control);
    fireEvent.click(control);
    expect([send,pause,resume].map(fn=>fn.mock.calls.length)).toEqual([1,1,1]);
  });

  it("keeps an empty idle Send natively disabled", () => {
    const send=vi.fn(), pause=vi.fn(), resume=vi.fn();
    render(<ComposerAction send={send} pause={pause} resume={resume} labels={{send:"Send",pause:"Stop request",stopping:"Stopping",resume:"Continue"}} running={false} stopping={false} resumable={false} canSend={false} disabled={false}/>);
    const control=screen.getByRole("button",{name:"Send"});
    expect(control).toHaveProperty("disabled",true);
    fireEvent.click(control);
    expect([send,pause,resume].map(fn=>fn.mock.calls.length)).toEqual([0,0,0]);
  });

  it("keeps cancellation available even when input or attachments are busy", () => {
    const pause=vi.fn();
    render(<ComposerAction send={vi.fn()} pause={pause} resume={vi.fn()} labels={{send:"Send",pause:"Stop request",stopping:"Stopping",resume:"Continue"}} running stopping={false} resumable={false} canSend={false} disabled/>);
    fireEvent.click(screen.getByRole("button",{name:"Stop request"}));
    expect(pause).toHaveBeenCalledOnce();
  });
});

function resumedActionFixture(initial: "resume" | "send" = "resume") {
  const actions: string[] = [];
  const clicks: Array<{ action: string | undefined; detail: number }> = [];
  const user = userEvent.setup();
  const labels = { send: "\u53d1\u9001", pause: "\u505c\u6b62", stopping: "\u6b63\u5728\u505c\u6b62", resume: "\u7ee7\u7eed\u4efb\u52a1" };
  function Harness() {
    const [mode, setMode] = useState<"send" | "resume" | "pause" | "stopping">(initial);
    return <ComposerAction running={mode === "pause" || mode === "stopping"} stopping={mode === "stopping"} resumable={mode === "resume"}
      canSend disabled={false} labels={labels} send={() => { actions.push("send"); setMode("pause"); }}
      pause={() => { actions.push("pause"); setMode("stopping"); }}
      resume={() => { actions.push("resume"); setMode("pause"); }} />;
  }
  render(<Harness />);
  const control = screen.getByRole("button", { name: labels[initial] });
  control.addEventListener("click", event => {
    const button = event.currentTarget as HTMLButtonElement;
    clicks.push({ action: button.dataset.action, detail: (event as MouseEvent).detail });
  });
  return { user, actions, clicks, labels, control };
}

describe("ComposerAction Continue to Stop gestures", () => {
  it("does not use the second click in the same Continue pointer sequence to Stop", async () => {
    const { user, actions, clicks, labels, control } = resumedActionFixture();
    await user.dblClick(control);
    expect(clicks).toEqual([{ action: "resume", detail: 1 }, { action: "pause", detail: 2 }]);
    expect(actions).toEqual(["resume"]);
    expect(screen.getByRole("button", { name: labels.pause })).toBe(control);
    expect(document.activeElement).toBe(control);
  });

  it("still stops on the very next independent click", async () => {
    const { user, actions, clicks, labels, control } = resumedActionFixture();
    await user.click(control);
    expect(screen.getByRole("button", { name: labels.pause })).toBe(control);
    await user.click(control);
    expect(clicks).toEqual([{ action: "resume", detail: 1 }, { action: "pause", detail: 1 }]);
    expect(actions).toEqual(["resume", "pause"]);
    expect(screen.getByRole("button", { name: labels.stopping })).toBe(control);
    expect(document.activeElement).toBe(control);
  });

  it.each([["Enter", "{Enter}"], ["Space", " "]] as const)("allows immediate keyboard Stop with %s after a pointer Continue", async (_key, input) => {
    const { user, actions, clicks, labels, control } = resumedActionFixture();
    await user.click(control);
    expect(screen.getByRole("button", { name: labels.pause })).toBe(control);
    expect(document.activeElement).toBe(control);
    expect(actions).toEqual(["resume"]);
    await user.keyboard(input);
    const expectedClicks = [{ action: "resume", detail: 1 }, { action: "pause", detail: 0 }];
    expect(clicks).toEqual(expectedClicks);
    expect(actions).toEqual(["resume", "pause"]);
    const stopping = screen.getByRole("button", { name: labels.stopping });
    expect(stopping).toBe(control);
    expect(stopping.getAttribute("aria-disabled")).toBe("true");
    expect(stopping.getAttribute("aria-busy")).toBe("true");
    expect(document.activeElement).toBe(control);
    await user.keyboard(input);
    expect(actions).toEqual(["resume", "pause"]);
    expect(clicks).toEqual([...expectedClicks, { action: "stopping", detail: 0 }]);
  });
});


describe("ComposerAction held Enter", () => {
  it.each([["send", "pause"], ["pause", "resume"], ["resume", "pause"]] as const)(
    "requires a new Enter press after %s changes the focused button to %s",
    async (initial, next) => {
      type Mode = "send" | "pause" | "stopping" | "resume";
      const actions: string[] = [];
      const user = userEvent.setup();
      const labels = { send: "\u53d1\u9001", pause: "\u505c\u6b62", stopping: "\u6b63\u5728\u505c\u6b62", resume: "\u7ee7\u7eed\u4efb\u52a1" };
      let acknowledgeStop: () => void = () => { throw new Error("Stop not initiated"); };
      function Harness() {
        const [mode, setMode] = useState<Mode>(initial);
        return <ComposerAction running={mode === "pause" || mode === "stopping"} stopping={mode === "stopping"}
          resumable={mode === "resume"} canSend disabled={false} labels={labels}
          send={() => { actions.push("send"); setMode("pause"); }}
          pause={() => { actions.push("pause"); setMode("stopping"); acknowledgeStop = () => setMode("resume"); }}
          resume={() => { actions.push("resume"); setMode("pause"); }} />;
      }
      render(<Harness />);
      const control = screen.getByRole("button", { name: labels[initial] });
      control.focus();
      await user.keyboard("{Enter>}");
      expect(actions).toEqual([initial]);
      if (initial === "pause") {
        expect(screen.getByRole("button", { name: labels.stopping })).toBe(control);
        act(() => acknowledgeStop());
      }
      expect(screen.getByRole("button", { name: labels[next] })).toBe(control);
      expect(document.activeElement).toBe(control);

      // jsdom has no OS key repeat or native button activation; dispatch a repeat
      // keydown and model its detail=0 click only if the browser default was not canceled.
      const allowsDefault = fireEvent.keyDown(control, { key: "Enter", code: "Enter", repeat: true });
      if (allowsDefault) fireEvent.click(control, { detail: 0 });
      expect(actions).toEqual([initial]);
      expect(allowsDefault).toBe(false);
      expect(document.activeElement).toBe(control);

      await user.keyboard("{/Enter}");
      await user.keyboard("{Enter}");
      expect(actions).toEqual([initial, next]);
      expect(document.activeElement).toBe(control);
    },
  );
});

describe("ComposerAction Send to Stop gestures", () => {
  it("does not reinterpret the second click of one Send double-click as Stop", async () => {
    const { user, actions, clicks, labels, control } = resumedActionFixture("send");
    await user.dblClick(control);
    expect(clicks).toEqual([{ action: "send", detail: 1 }, { action: "pause", detail: 2 }]);
    expect(actions).toEqual(["send"]);
    expect(screen.getByRole("button", { name: labels.pause })).toBe(control);
    expect(document.activeElement).toBe(control);
  });

  it("still honors the very next independent Stop click", async () => {
    const { user, actions, clicks, labels, control } = resumedActionFixture("send");
    await user.click(control);
    expect(screen.getByRole("button", { name: labels.pause })).toBe(control);
    await user.click(control);
    expect(clicks).toEqual([{ action: "send", detail: 1 }, { action: "pause", detail: 1 }]);
    expect(actions).toEqual(["send","pause"]);
    expect(screen.getByRole("button", { name: labels.stopping })).toBe(control);
    expect(document.activeElement).toBe(control);
  });

  it.each([["Enter", "{Enter}"], ["Space", " "]] as const)("honors immediate keyboard Stop with %s after a pointer Send", async (_key, input) => {
    const { user, actions, clicks, labels, control } = resumedActionFixture("send");
    await user.click(control);
    expect(screen.getByRole("button", { name: labels.pause })).toBe(control);
    await user.keyboard(input);
    expect(clicks).toEqual([{ action: "send", detail: 1 }, { action: "pause", detail: 0 }]);
    expect(actions).toEqual(["send","pause"]);
    expect(screen.getByRole("button", { name: labels.stopping })).toBe(control);
    expect(document.activeElement).toBe(control);
  });
});


it.each([{ isComposing: true }, { keyCode: 229 }])("does not allow an IME Enter to activate the focused Stop control (%o)", async composing => {
  const user = userEvent.setup();
  const pause = vi.fn();
  render(<ComposerAction send={vi.fn()} pause={pause} resume={vi.fn()} labels={{send:"Send",pause:"Stop request",stopping:"Stopping",resume:"Continue"}} running stopping={false} resumable={false} canSend={false} disabled={false}/>);
  const control=screen.getByRole("button",{name:"Stop request"});
  control.focus();
  expect(fireEvent.keyDown(control,{key:"Enter",code:"Enter",...composing})).toBe(false);
  expect(fireEvent.keyDown(control,{key:"Escape",...composing})).toBe(true);
  expect(pause).not.toHaveBeenCalled();
  expect(document.activeElement).toBe(control);
  await user.keyboard("{Enter}");
  expect(pause).toHaveBeenCalledOnce();
});


it("does not turn a single Pause pointer sequence into Send after checking finishes", () => {
  const send=vi.fn(), pause=vi.fn(), resume=vi.fn();
  const props={send,pause,resume,canSend:true,disabled:false,labels:{send:"Send",pause:"Pause",stopping:"Pausing",resume:"Continue"}};
  const view=render(<ComposerAction {...props} running stopping={false} resumable={false}/>);
  const button=screen.getByRole("button",{name:"Pause"});
  button.focus();
  fireEvent.click(button,{detail:1});
  view.rerender(<ComposerAction {...props} running={false} stopping={false} resumable={false} checkingResume="Checking"/>);
  expect(screen.getByRole("button",{name:"Checking"})).toBe(button);
  expect(document.activeElement).toBe(button);
  view.rerender(<ComposerAction {...props} running={false} stopping={false} resumable={false}/>);
  fireEvent.click(button,{detail:2});
  expect(pause).toHaveBeenCalledOnce();
  expect(send).not.toHaveBeenCalled();
  fireEvent.click(button,{detail:1});
  expect(send).toHaveBeenCalledOnce();
  expect(resume).not.toHaveBeenCalled();
});