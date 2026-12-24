// @vitest-environment jsdom
import { act, fireEvent, render, screen, waitFor, cleanup, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AvatarEditor, UserAvatar, avatarCrop } from "./AvatarEditor";
import { readFileSync } from "node:fs";

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

describe("avatar crop", () => {
  it("allows uploaded image previews in the packaged renderer policy", () => {
    const html = readFileSync("index.html", "utf8");
    expect(html.match(/img-src[^;]+/)?.[0].split(/\s+/)).toContain("blob:");
    expect(html).toContain("script-src 'self';");
  });
  it("crops the center and clamps movement to real image bounds", () => {
    expect(avatarCrop(600, 300, 1, 0, 0)).toMatchObject({ sx: 150, sy: 0, size: 300 });
    expect(avatarCrop(600, 300, 1, 10000, 0)).toMatchObject({ sx: 0, sy: 0, size: 300 });
    expect(avatarCrop(300, 600, 2, 0, -10000)).toMatchObject({ sx: 75, sy: 450, size: 150 });
  });

  it("shows a saved photo or Unicode initial", () => {
    const { container, rerender } = render(<UserAvatar name="小王" url="" />);
    expect(container.textContent).toBe("小");
    rerender(<UserAvatar name="小王" url="data:image/png;base64,YQ==" />);
    expect(container.querySelector("img")?.getAttribute("src")).toContain("data:image/png");
  });

  it("rejects unsupported files without changing the saved avatar", async () => {
    const save = vi.fn();
    render(<AvatarEditor name="王" url="" save={save} />);
    fireEvent.change(screen.getByLabelText("选择头像图片"), { target: { files: [new File(["svg"], "avatar.svg", { type: "image/svg+xml" })] } });
    await screen.findByRole("alert");
    expect(save).not.toHaveBeenCalled();
  });

  it("saves only the selected crop and lets cancellation retain the old photo", async () => {
    const revoke = vi.fn();
    vi.stubGlobal("URL", { createObjectURL: () => "blob:avatar", revokeObjectURL: revoke });
    vi.stubGlobal("Image", class {
      width = 600; height = 300; onload?: () => void;
      private source = "";
      set src(value: string) { this.source = value; queueMicrotask(() => this.onload?.()); }
      get src() { return this.source; }
    });
    const originalModal = Object.getOwnPropertyDescriptor(HTMLDialogElement.prototype, "showModal");
    Object.defineProperty(HTMLDialogElement.prototype, "showModal", { configurable: true, value: function (this: HTMLDialogElement) { this.open = true; } });
    const drawImage = vi.fn();
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ drawImage } as unknown as CanvasRenderingContext2D);
    vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue("data:image/png;base64,YQ==");
    const save = vi.fn(async () => true);
    render(<AvatarEditor name="王" url="" save={save} />);
    const file = new File(["photo"], "avatar.png", { type: "image/png" });
    fireEvent.change(screen.getByLabelText("选择头像图片"), { target: { files: [file] } });
    await screen.findByRole("dialog");
    fireEvent.change(screen.getByLabelText("水平位置"), { target: { value: 120 } });
    fireEvent.click(screen.getByRole("button", { name: "保存头像" }));
    expect(drawImage).toHaveBeenCalledWith(expect.anything(), 0, 0, 300, 300, 0, 0, 256, 256);
    expect(save).toHaveBeenCalledWith("data:image/png;base64,YQ==");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    fireEvent.change(screen.getByLabelText("选择头像图片"), { target: { files: [file] } });
    await screen.findByRole("dialog");
    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    await waitFor(() => expect(revoke).toHaveBeenCalledTimes(2));
    expect(save).toHaveBeenCalledTimes(1);
    if (originalModal) Object.defineProperty(HTMLDialogElement.prototype, "showModal", originalModal);
    else Reflect.deleteProperty(HTMLDialogElement.prototype, "showModal");
    vi.unstubAllGlobals();
  });
});

describe("avatar save acknowledgement",()=>{
  const originalModal=Object.getOwnPropertyDescriptor(HTMLDialogElement.prototype,"showModal");
  afterEach(()=>{
    if(originalModal)Object.defineProperty(HTMLDialogElement.prototype,"showModal",originalModal);
    else Reflect.deleteProperty(HTMLDialogElement.prototype,"showModal");
  });
  function fixture(save:(url:string)=>Promise<boolean>){
    const revoke=vi.fn();
    vi.stubGlobal("URL",{createObjectURL:()=>"blob:synthetic-crop",revokeObjectURL:revoke});
    vi.stubGlobal("Image",class {
      width=600; height=300; onload?:()=>void;
      private source="";
      set src(value:string){this.source=value;queueMicrotask(()=>this.onload?.());}
      get src(){return this.source;}
    });
    Object.defineProperty(HTMLDialogElement.prototype,"showModal",{configurable:true,value:function(this:HTMLDialogElement){this.open=true;}});
    const drawImage=vi.fn();
    vi.spyOn(HTMLCanvasElement.prototype,"getContext").mockReturnValue({drawImage} as unknown as CanvasRenderingContext2D);
    vi.spyOn(HTMLCanvasElement.prototype,"toDataURL").mockReturnValue("data:image/png;base64,YQ==");
    const view=render(<AvatarEditor name="甲" url="data:image/png;base64,Yg==" save={save}/>);
    const upload=()=>fireEvent.change(screen.getByLabelText("选择头像图片"),{target:{files:[new File(["local-fixture"],"avatar.png",{type:"image/png"})]}});
    return {upload,drawImage,revoke,view};
  }

  it("keeps an unsaved crop in the open dialog after a failed confirmation and retries the same pixels once",async()=>{
    let settle:((saved:boolean)=>void)|undefined;
    const save=vi.fn(async()=>await new Promise<boolean>(resolve=>{settle=resolve;}));
    const {upload,drawImage,revoke}=fixture(save);
    upload();
    const dialog=await screen.findByRole("dialog");
    const offset=within(dialog).getByLabelText("水平位置") as HTMLInputElement;
    fireEvent.change(offset,{target:{value:120}});
    const submit=within(dialog).getByRole("button",{name:"保存头像"});
    submit.focus();
    fireEvent.click(submit);
    expect(screen.queryByRole("dialog")).toBe(dialog);
    expect(document.activeElement).toBe(submit);
    expect(submit.getAttribute("aria-busy")).toBe("true");
    fireEvent.click(submit);
    fireEvent.click(within(dialog).getByRole("button",{name:"取消"}));
    fireEvent(dialog,new Event("cancel",{cancelable:true}));
    expect(save).toHaveBeenCalledTimes(1);
    expect(revoke).not.toHaveBeenCalled();
    await act(async()=>settle?.(false));
    expect((await within(dialog).findByRole("alert")).textContent).toBe("设置未保存");
    expect(offset.value).toBe("120");
    expect(document.activeElement).toBe(submit);
    const first=drawImage.mock.calls[0];
    fireEvent.click(submit);
    expect(save).toHaveBeenCalledTimes(2);
    expect(drawImage.mock.calls[1]).toEqual(first);
    await act(async()=>settle?.(true));
    await waitFor(()=>expect(screen.queryByRole("dialog")).toBeNull());
    expect(revoke).toHaveBeenCalledExactlyOnceWith("blob:synthetic-crop");
  });

  it("does not reopen a crop or re-release its preview when a save replies after unmount",async()=>{
    let settle:((saved:boolean)=>void)|undefined;
    const save=vi.fn(async()=>await new Promise<boolean>(resolve=>{settle=resolve;}));
    const {upload,revoke,view}=fixture(save);
    upload();
    await screen.findByRole("dialog");
    fireEvent.click(screen.getByRole("button",{name:"保存头像"}));
    view.unmount();
    expect(revoke).toHaveBeenCalledExactlyOnceWith("blob:synthetic-crop");
    render(<AvatarEditor name="乙" url="data:image/png;base64,Yg==" save={save}/>);
    await act(async()=>settle?.(true));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(revoke).toHaveBeenCalledTimes(1);
    expect(save).toHaveBeenCalledTimes(1);
  });

  it("acknowledges an avatar removal only after the asynchronous save settles",async()=>{
    let settle:((saved:boolean)=>void)|undefined;
    const save=vi.fn(async()=>await new Promise<boolean>(resolve=>{settle=resolve;}));
    const {view}=fixture(save);
    const remove=screen.getByRole("button",{name:"移除头像"});
    remove.focus();
    fireEvent.click(remove);
    fireEvent.click(remove);
    expect(save).toHaveBeenCalledExactlyOnceWith("");
    expect(remove.getAttribute("aria-busy")).toBe("true");
    expect(view.container.querySelector(".user-avatar img")?.getAttribute("src")).toBe("data:image/png;base64,Yg==");
    await act(async()=>settle?.(false));
    expect((await screen.findByRole("alert")).textContent).toBe("设置未保存");
    expect(document.activeElement).toBe(remove);
    fireEvent.click(remove);
    expect(save).toHaveBeenCalledTimes(2);
    await act(async()=>settle?.(true));
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

it.each([
  ["e\u0301mile", "e\u0301"],
  ["✈️旅客", "✈️"],
  ["🇨🇳小林", "🇨🇳"],
  ["👩‍🔬实验员", "👩‍🔬"],
  ["🧑🏽‍💻 Lin", "🧑🏽‍💻"],
  ["1️⃣队", "1️⃣"],
  ["\u1100\u1161\u11A8 김", "\u1100\u1161\u11A8"],
  ["", ""],
])("uses the whole first displayed character for avatar initials: %s", (name, expected) => {
  const { container } = render(<UserAvatar name={name} url="" />);
  expect(container.textContent).toBe(expected);
  expect(container.querySelector("img")).toBeNull();
});
