// @vitest-environment jsdom
import { render, screen } from "@testing-library/react";
import { fireEvent } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ComposerAction } from "./ComposerAction";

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
    expect(control).toHaveProperty("disabled",true);
    fireEvent.click(control);
    rerender(<ComposerAction {...props} running={false} stopping={false} resumable/>);
    expect(screen.getByRole("button",{name:"Continue"})).toBe(control);
    fireEvent.click(control);
    expect([send,pause,resume].map(fn=>fn.mock.calls.length)).toEqual([1,1,1]);
  });

  it("keeps cancellation available even when input or attachments are busy", () => {
    const pause=vi.fn();
    render(<ComposerAction send={vi.fn()} pause={pause} resume={vi.fn()} labels={{send:"Send",pause:"Stop request",stopping:"Stopping",resume:"Continue"}} running stopping={false} resumable={false} canSend={false} disabled/>);
    fireEvent.click(screen.getByRole("button",{name:"Stop request"}));
    expect(pause).toHaveBeenCalledOnce();
  });
});
