// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FileBrowser } from "./FileBrowser";

let serial = 0;
beforeEach(() => { vi.stubGlobal("requestAnimationFrame", (fn: () => void) => setTimeout(fn, 0)); });
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });
const document = { relativePath: "src/one.ts", text: "original\n", version: "v1", size: 9, newline: "lf", bom: false };
function install(overrides: (operation: string, payload: Record<string, unknown>) => unknown = () => undefined) {
  const root = `C:/editor-fixture-${++serial}`;
  const workbench = vi.fn(async (operation: string, payload: Record<string, unknown>) => {
    const result = overrides(operation, payload); if (result !== undefined) return result;
    if (operation === "list-directory") return payload.directory === "." ? { directory: ".", entries: [{ name: "src", path: "src", directory: true }], truncated: false } : { directory: "src", entries: [{ name: "one.ts", path: document.relativePath, directory: false }], truncated: false };
    if (operation === "preview") return { ...document, path: `${root}/src/one.ts`, kind: "text", modifiedAt: "now", totalLines: 2, offset: 0, next: null };
    if (operation === "read-file") return document;
    if (operation === "save-file") return { ...document, version: "v2", text: payload.text };
    return {};
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench } });
  return { root, workbench };
}
it("opens nested directories lazily, edits text and saves the expected disk revision", async () => {
  const { root, workbench } = install(); render(<FileBrowser root={root} running={false} requested={null} onDraft={vi.fn()} />);
  expect(workbench).not.toHaveBeenCalledWith("list-directory", expect.objectContaining({ directory: "src" }));
  fireEvent.click(await screen.findByRole("treeitem", { name: "src" }));
  fireEvent.click(await screen.findByRole("treeitem", { name: "one.ts" }));
  const editor = await screen.findByRole("textbox", { name: "文件编辑内容" });
  fireEvent.change(editor, { target: { value: "changed\n" } }); expect(screen.getByText("未保存")).toBeTruthy();
  fireEvent.click(screen.getByRole("treeitem", { name: "one.ts" }));
  expect((editor as HTMLTextAreaElement).value).toBe("changed\n");
  expect(workbench.mock.calls.filter(([operation]) => operation === "preview")).toHaveLength(1);
  fireEvent.keyDown(editor, { ctrlKey: true, key: "s" });
  await screen.findByText("文件已保存"); expect(workbench).toHaveBeenCalledWith("save-file", { projectRoot: root, file: document.relativePath, text: "changed\n", version: "v1" });
  expect(screen.queryByText("未保存")).toBeNull();
});
it("keeps a conflicting draft visible and lets the user cancel discarding it", async () => {
  const { root } = install(operation => operation === "save-file" ? Promise.reject(new Error("File changed on disk")) : undefined);
  render(<FileBrowser root={root} running={false} requested={{ path: document.relativePath, line: 1, sequence: 1 }} onDraft={vi.fn()} />);
  const editor = await screen.findByRole("textbox", { name: "文件编辑内容" }); fireEvent.change(editor, { target: { value: "my draft" } });
  fireEvent.click(screen.getByRole("button", { name: "保存文件" })); await screen.findByRole("alert"); expect((editor as HTMLTextAreaElement).value).toBe("my draft");
  fireEvent.click(screen.getByRole("button", { name: "重新加载" })); await screen.findByRole("alertdialog", { name: "文件尚未保存" });
  fireEvent.click(screen.getByRole("button", { name: "取消" })); expect((editor as HTMLTextAreaElement).value).toBe("my draft");
});
it("does not turn a paginated preview into an editable fragment", async () => {
  const { root, workbench } = install(operation => operation === "read-file" ? Promise.reject(new Error("File exceeds editing limit")) : undefined);
  render(<FileBrowser root={root} running={false} requested={{ path: document.relativePath, line: 1, sequence: 1 }} onDraft={vi.fn()} />);
  await screen.findByText("File exceeds editing limit"); expect(screen.queryByRole("textbox", { name: "文件编辑内容" })).toBeNull(); expect(screen.queryByRole("button", { name: "保存文件" })).toBeNull();
  expect(workbench).not.toHaveBeenCalledWith("save-file", expect.anything());
});
it("ignores a file response after its owning view is unmounted", async () => {
  let finish!: (value: unknown) => void;
  const { root } = install(operation => operation === "preview" ? new Promise(resolve => { finish = resolve; }) : undefined);
  const view = render(<FileBrowser root={root} running={false} requested={{ path: document.relativePath, line: 1, sequence: 1 }} onDraft={vi.fn()} />);
  await waitFor(() => expect(finish).toBeTypeOf("function")); view.unmount();
  await act(async () => finish({ kind: "text", relativePath: document.relativePath })); expect(screen.queryByText("original")).toBeNull();
});
it("binds a screenshot preview to its session and assistant and keeps the snapshot in the app", async () => {
  const file='C:/outside/computer-use/owned.png';
  const {root,workbench}=install(operation=>operation==='preview' ? {path:file,relativePath:file,kind:'image',url:'data:image/png;base64,AA==',version:'digest',size:1,modifiedAt:'',totalLines:0,offset:0,next:null,snapshot:true} : undefined);
  render(<FileBrowser root={root} sessionId="owned-session" assistantId="aio" running={false} requested={{path:file,line:1,sequence:1}} onDraft={vi.fn()}/>);
  const image=await screen.findByRole('img',{name:file});
  expect(image.getAttribute('src')).toBe('data:image/png;base64,AA==');
  expect(workbench).toHaveBeenCalledWith('preview',expect.objectContaining({projectRoot:root,sessionId:'owned-session',assistantId:'aio',file}));
  const external=screen.getByRole('button',{name:'系统打开'}) as HTMLButtonElement;
  expect(external.disabled).toBe(true);fireEvent.click(external);
  expect(workbench).not.toHaveBeenCalledWith('open-editor',expect.anything());
});


describe("dirty file navigation", () => {
  const nextFile = { ...document, relativePath: "src/two.ts", version: "b1", text: "different file B\n" };

  async function clickSaveAndOpen() {
    let acknowledge!: (saved: typeof document) => void;
    const { root, workbench } = install((operation, payload) => {
      if (operation === "list-directory" && payload.directory === "src") {
        return { directory: "src", entries: [document, nextFile].map(file => ({
          name: file.relativePath.split("/").pop(), path: file.relativePath, directory: false,
        })), truncated: false };
      }
      if (operation === "preview" && payload.file === nextFile.relativePath) {
        return { ...nextFile, path: nextFile.relativePath, kind: "text", modifiedAt: "now", totalLines: 2, offset: 0, next: null };
      }
      if (operation === "read-file" && payload.file === nextFile.relativePath) return nextFile;
      if (operation === "save-file") return new Promise<typeof document>(resolve => { acknowledge = resolve; });
    });
    const ui = render(<FileBrowser root={root} running={false} requested={null} onDraft={vi.fn()} />);
    fireEvent.click(await screen.findByRole("treeitem", { name: "src" }));
    fireEvent.click(await screen.findByRole("treeitem", { name: "one.ts" }));
    const editor = await screen.findByRole("textbox", { name: "文件编辑内容" });
    fireEvent.change(editor, { target: { value: "saved in file A\n" } });
    fireEvent.click(screen.getByRole("treeitem", { name: "two.ts" }));
    const dialog = screen.getByRole("alertdialog", { name: "文件尚未保存" });
    fireEvent.click(screen.getByRole("button", { name: "保存并打开" }));
    expect(workbench.mock.calls.filter(([action]) => action === "save-file")).toEqual([
      ["save-file", { projectRoot: root, file: document.relativePath, text: "saved in file A\n", version: "v1" }],
    ]);
    return { dialog, root, ui, workbench, finish: async () => {
      await act(async () => { acknowledge({ ...document, version: "a2", text: "saved in file A\n" }); });
    } };
  }

  it.each(["Cancel button", "Escape"])("does not navigate after %s retracts a pending save-and-open", async method => {
    const { dialog, workbench, finish } = await clickSaveAndOpen();
    if (method === "Cancel button") fireEvent.click(screen.getByRole("button", { name: "取消" }));
    else fireEvent.keyDown(dialog, { key: "Escape" });
    expect(screen.queryByRole("alertdialog")).toBeNull();
    await finish();
    expect(workbench.mock.calls.filter(([action]) => action === "preview").map(([, payload]) => payload.file))
      .toEqual([document.relativePath]);
    expect(screen.getByRole("treeitem", { name: "one.ts" }).getAttribute("aria-selected")).toBe("true");
    expect((screen.getByRole("textbox", { name: "文件编辑内容" }) as HTMLTextAreaElement).value).toBe("saved in file A\n");
    expect(screen.getByText("文件已保存")).toBeTruthy();
    expect(screen.queryByText("未保存")).toBeNull();
  });

  it("opens the requested next document once after its still-current save confirms", async () => {
    const { workbench, finish } = await clickSaveAndOpen();
    await finish();
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(screen.getByRole("treeitem", { name: "two.ts" }).getAttribute("aria-selected")).toBe("true");
    expect(workbench.mock.calls.filter(([action]) => action === "preview").map(([, payload]) => payload.file))
      .toEqual([document.relativePath, nextFile.relativePath]);
    expect((screen.getByRole("textbox", { name: "文件编辑内容" }) as HTMLTextAreaElement).value).toBe(nextFile.text);
  });

  it("does not open an old document or announce the old save in a new file owner", async () => {
    const { root, ui, workbench, finish } = await clickSaveAndOpen();
    const otherRoot = root + "-new-owner";
    ui.rerender(<FileBrowser key={otherRoot} root={otherRoot} running={false} requested={null} onDraft={vi.fn()} />);
    expect(await screen.findByRole("treeitem", { name: "src" })).toBeTruthy();
    await finish();
    expect(screen.getByText("选择一个文件")).toBeTruthy();
    expect(screen.queryByText("文件已保存")).toBeNull();
    expect(workbench.mock.calls.filter(([action]) => action === "preview").map(([, payload]) => payload.file))
      .toEqual([document.relativePath]);
    expect(workbench).toHaveBeenCalledWith("list-directory", { projectRoot: otherRoot, directory: "." });
  });

  it("keeps edits made while saving and does not leave the newer unsaved text", async () => {
    const { workbench, finish } = await clickSaveAndOpen();
    const editor = screen.getByRole("textbox", { name: "文件编辑内容" }) as HTMLTextAreaElement;
    fireEvent.change(editor, { target: { value: "newer, still unsaved A\n" } });
    await finish();
    expect(editor.value).toBe("newer, still unsaved A\n");
    expect(screen.getByText("未保存")).toBeTruthy();
    expect(screen.getByRole("alertdialog", { name: "文件尚未保存" })).toBeTruthy();
    expect(workbench.mock.calls.filter(([action]) => action === "preview").map(([, payload]) => payload.file))
      .toEqual([document.relativePath]);
  });
});


it("keeps Control+S on the displayed document after a delayed file switch", async () => {
  const next = { ...document, relativePath: "src/two.ts", text: "B on disk\n", version: "b1" };
  const aDraft = "A 的未保存草稿\n";
  const bDraft = "B 独立的正文\n";
  const disk = new Map([[document.relativePath, document], [next.relativePath, next]]);
  let showNext!: (value: unknown) => void;
  let oldSave: (() => void) | undefined;
  const asPreview = (item: typeof document) => ({
    ...item, path: item.relativePath, kind: "text", modifiedAt: "synthetic", totalLines: 2, offset: 0, next: null,
  });
  const { root, workbench } = install((operation, payload) => {
    if (operation === "list-directory" && payload.directory === "src") {
      return { directory: "src", entries: [...disk.values()].map(item => ({
        name: item.relativePath.split("/").pop(), path: item.relativePath, directory: false,
      })), truncated: false };
    }
    const file = disk.get(String(payload.file));
    if (!file) return undefined;
    if (operation === "preview" && file.relativePath === next.relativePath) {
      return new Promise(resolve => { showNext = resolve; });
    }
    if (operation === "preview") return asPreview(file);
    if (operation === "read-file") return file;
    if (operation === "save-file") {
      const updated = { ...file, text: String(payload.text), version: file.relativePath === next.relativePath ? "b2" : "a2" };
      if (file.relativePath === document.relativePath && !oldSave) {
        return new Promise(resolve => { oldSave = () => {
          disk.set(file.relativePath, updated);
          resolve(updated);
        }; });
      }
      disk.set(file.relativePath, updated);
      return updated;
    }
    return undefined;
  });
  render(<FileBrowser root={root} running={false} requested={null} onDraft={vi.fn()} />);
  fireEvent.click(await screen.findByRole("treeitem", { name: "src" }));
  fireEvent.click(await screen.findByRole("treeitem", { name: "one.ts" }));
  const aEditor = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: "文件编辑内容" });
  fireEvent.click(screen.getByRole("treeitem", { name: "two.ts" }));
  expect(showNext).toBeTypeOf("function");
  expect((screen.getByRole("button", { name: "保存文件" }) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.change(aEditor, { target: { value: aDraft } });
  fireEvent.keyDown(aEditor, { ctrlKey: true, key: "s" });
  await act(async () => { showNext(asPreview(next)); });
  const bEditor = screen.getByRole<HTMLTextAreaElement>("textbox", { name: "文件编辑内容" });
  expect(bEditor.value).toBe(next.text);
  expect(screen.getByRole("treeitem", { name: "two.ts" }).getAttribute("aria-selected")).toBe("true");
  // In the vulnerable renderer only, finish the old file's already-issued mocked save after B is visible.
  if (oldSave) await act(async () => { oldSave?.(); });
  fireEvent.change(bEditor, { target: { value: bDraft } });
  fireEvent.keyDown(bEditor, { ctrlKey: true, key: "s" });
  await screen.findByText("文件已保存");
  const writes = workbench.mock.calls.filter(([action]) => action === "save-file").map(([, payload]) => (
    [payload.projectRoot, payload.file, payload.version, payload.text]
  ));
  expect(writes).toEqual([[root, next.relativePath, "b1", bDraft]]);
  expect(disk.get(document.relativePath)?.text).toBe(document.text);
  expect(disk.get(next.relativePath)?.text).toBe(bDraft);
  fireEvent.click(screen.getByRole("treeitem", { name: "one.ts" }));
  await waitFor(() => expect(screen.getByRole<HTMLTextAreaElement>("textbox", { name: "文件编辑内容" }).value).toBe(aDraft));
  expect(screen.getByText("未保存")).toBeTruthy();
});


it.each(["opening", "reply before render", "failure before render"] as const)(
  "does not save discarded A with a batched keyboard event (%s)",
  async phase => {
    const next = { ...document, relativePath: "src/two.ts", text: "file B\n", version: "b1" };
    const viewOf = (item: typeof document) => ({ ...item, path: item.relativePath, kind: "text", modifiedAt: "now", totalLines: 2, offset: 0, next: null });
    let finishB!: (preview: unknown) => void;
    let failB!: (failure: Error) => void;
    const { root, workbench } = install((operation, payload) => {
      if (operation === "list-directory" && payload.directory === "src") {
        return { directory: "src", entries: [document, next].map(item => ({ name: item.relativePath.split("/").pop(), path: item.relativePath, directory: false })), truncated: false };
      }
      if (operation === "preview" && payload.file === next.relativePath) return new Promise((resolve, reject) => { finishB = resolve; failB = reject; });
      if (operation === "preview") return viewOf(document);
      if (operation === "read-file" && payload.file === next.relativePath) return next;
      return undefined;
    });
    render(<FileBrowser root={root} running={false} requested={null} onDraft={vi.fn()} />);
    fireEvent.click(await screen.findByRole("treeitem", { name: "src" }));
    fireEvent.click(await screen.findByRole("treeitem", { name: "one.ts" }));
    const oldEditor = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: "文件编辑内容" });
    fireEvent.change(oldEditor, { target: { value: "explicitly discarded content\n" } });
    fireEvent.click(screen.getByRole("treeitem", { name: "two.ts" }));
    const discardButton = screen.getByRole("button", { name: "放弃修改" });
    await act(async () => {
      fireEvent.click(discardButton);
      if (phase === "reply before render") {
        finishB(viewOf(next));
        for (let i = 0; i < 8; i++) await Promise.resolve();
        expect(workbench).toHaveBeenCalledWith("read-file", expect.objectContaining({ file: next.relativePath }));
      } else if (phase === "failure before render") {
        failB(new Error("B preview failed"));
        for (let i = 0; i < 8; i++) await Promise.resolve();
      }
      if (phase === "opening") expect(oldEditor.value).toBe("explicitly discarded content\n");
      fireEvent.keyDown(oldEditor, { ctrlKey: true, key: "s" });
      if (phase === "opening") finishB(viewOf(next));
    });
    expect(workbench.mock.calls.filter(([action]) => action === "save-file")).toEqual([]);
    const expectedReport = phase === "failure before render" ? "B preview failed" : null;
    expect(screen.queryByRole("alert")?.textContent ?? null).toBe(expectedReport);
    expect(screen.getByRole<HTMLTextAreaElement>("textbox", { name: "文件编辑内容" }).value)
      .toBe(phase === "failure before render" ? document.text : next.text);
    expect(screen.queryByRole("alertdialog")).toBeNull();
    fireEvent.click(screen.getByRole("treeitem", { name: "one.ts" }));
    await waitFor(() => expect(screen.getByRole<HTMLTextAreaElement>("textbox", { name: "文件编辑内容" }).value).toBe(document.text));
    expect(screen.queryByText("未保存")).toBeNull();
  },
);

it("keeps the newest preview pending through an older failure, then allows a deliberate save on the original file after the latest failure", async () => {
  const files = [document.relativePath, "src/two.ts", "src/three.ts"];
  const rejectPreview = new Map<string, (reason: Error) => void>();
  const { root, workbench } = install((operation, payload) => {
    if (operation === "list-directory" && payload.directory === "src") {
      return { directory: "src", entries: files.map(path => ({ name: path.split("/").pop(), path, directory: false })), truncated: false };
    }
    const path = String(payload.file);
    if (operation === "preview" && path !== document.relativePath) {
      return new Promise((_resolve, reject) => rejectPreview.set(path, reject));
    }
    return undefined;
  });
  render(<FileBrowser root={root} running={false} requested={null} onDraft={vi.fn()} />);
  fireEvent.click(await screen.findByRole("treeitem", { name: "src" }));
  fireEvent.click(await screen.findByRole("treeitem", { name: "one.ts" }));
  const editor = await screen.findByRole<HTMLTextAreaElement>("textbox", { name: "文件编辑内容" });
  fireEvent.click(screen.getByRole("treeitem", { name: "two.ts" }));
  fireEvent.click(screen.getByRole("treeitem", { name: "three.ts" }));
  await act(async () => { rejectPreview.get(files[1])!(new Error("old B failure")); });
  expect(screen.queryByText("old B failure")).toBeNull();
  fireEvent.change(editor, { target: { value: "keep A through both failed reads\n" } });
  fireEvent.keyDown(editor, { ctrlKey: true, key: "s" });
  expect(workbench.mock.calls.filter(([action]) => action === "save-file")).toEqual([]);
  await act(async () => { rejectPreview.get(files[2])!(new Error("current C failure")); });
  expect(screen.getByRole("alert").textContent).toBe("current C failure");
  expect(screen.getByText("未保存")).toBeTruthy();
  fireEvent.keyDown(editor, { ctrlKey: true, key: "s" });
  await screen.findByText("文件已保存");
  expect(workbench.mock.calls.filter(([action]) => action === "save-file").map(([, p]) => [p.file, p.version, p.text]))
    .toEqual([[document.relativePath, "v1", "keep A through both failed reads\n"]]);
});


it.each(["stale save", "stale discard", "B read failure"] as const)(
  "binds a dirty A decision to the actually displayed preview (%s)",
  async branch => {
    const b={...document,relativePath:"src/two.ts",text:"B disk",version:"b1"};
    const c={...document,relativePath:"src/three.ts",text:"C disk",version:"c1"};
    const items=[document,b,c];
    let loadB!: (value: unknown) => void;
    let failB!: (reason: Error) => void;
    const previewOf=(v: typeof document)=>({...v,path:v.relativePath,kind:"text",modifiedAt:"synthetic",totalLines:1,offset:0,next:null});
    const {root,workbench}=install((operation,payload)=>{
      if(operation==="list-directory"&&payload.directory==="src"){
        return {directory:"src",entries:items.map(item=>({name:item.relativePath.split("/").pop(),path:item.relativePath,directory:false})),truncated:false};
      }
      const item=items.find(value=>value.relativePath===payload.file);
      if(!item)return undefined;
      if(operation==="preview"&&item===b)return new Promise((resolve,reject)=>{loadB=resolve;failB=reject;});
      if(operation==="preview")return previewOf(item);
      if(operation==="read-file")return item;
      if(operation==="save-file")return {...item,text:payload.text,version:"v2"};
      return undefined;
    });
    render(<FileBrowser root={root} running={false} requested={null} onDraft={vi.fn()} />);
    fireEvent.click(await screen.findByRole("treeitem",{name:"src"}));
    fireEvent.click(await screen.findByRole("treeitem",{name:"one.ts"}));
    const editor=await screen.findByRole<HTMLTextAreaElement>("textbox",{name:"文件编辑内容"});
    fireEvent.click(screen.getByRole("treeitem",{name:"two.ts"}));
    fireEvent.change(editor,{target:{value:"A draft made during B load"}});
    fireEvent.click(screen.getByRole("treeitem",{name:"three.ts"}));
    expect(screen.getByRole("alertdialog",{name:"文件尚未保存"})).toBeTruthy();
    const writes=()=>workbench.mock.calls.filter(([name])=>name==="save-file").map(([,p])=>[p.file,p.version,p.text]);
    const previews=()=>workbench.mock.calls.filter(([name])=>name==="preview").map(([,p])=>p.file);
    if(branch==="B read failure"){
      await act(async()=>failB(new Error("B preview failed")));
      expect(screen.getByRole("alert").textContent).toBe("B preview failed");
      expect(screen.getByRole("alertdialog",{name:"文件尚未保存"})).toBeTruthy();
      expect(editor.value).toBe("A draft made during B load");
      expect(writes()).toEqual([]);
      fireEvent.click(screen.getByRole("button",{name:"保存并打开"}));
      await waitFor(()=>expect(screen.getByRole("treeitem",{name:"three.ts"}).getAttribute("aria-selected")).toBe("true"));
      expect(writes()).toEqual([[document.relativePath,"v1","A draft made during B load"]]);
      expect(previews()).toEqual([document.relativePath,b.relativePath,c.relativePath]);
      return;
    }
    await act(async()=>loadB(previewOf(b)));
    expect(screen.getByRole("treeitem",{name:"two.ts"}).getAttribute("aria-selected")).toBe("true");
    const bEditor=screen.getByRole<HTMLTextAreaElement>("textbox",{name:"文件编辑内容"});
    fireEvent.change(bEditor,{target:{value:"B draft unrelated to the A decision"}});
    const stale=screen.queryByRole("alertdialog",{name:"文件尚未保存"});
    if(stale){
      await act(async()=>fireEvent.click(
        screen.getByRole("button",{name:branch==="stale save"?"保存并打开":"放弃修改"}),
      ));
    }
    expect(writes()).toEqual([]);
    expect(previews()).toEqual([document.relativePath,b.relativePath]);
    expect(stale).toBeNull();
    expect(bEditor.value).toBe("B draft unrelated to the A decision");
    expect(screen.getByText("未保存")).toBeTruthy();
    fireEvent.keyDown(bEditor,{ctrlKey:true,key:"s"});
    await screen.findByText("文件已保存");
    expect(writes()).toEqual([[b.relativePath,"b1","B draft unrelated to the A decision"]]);
  },
);

describe("directory refresh generation",()=>{
  const listing=(dir:string,name:string)=>({directory:dir,entries:[{name,path:dir+"/"+name,directory:false}],truncated:false});
  const rootListing={directory:".",entries:["src","docs"].map(name=>({name,path:name,directory:true})),truncated:false};
  const deferred=()=>{
    let resolve!:(value:ReturnType<typeof listing>)=>void,reject!:(reason:Error)=>void;
    const promise=new Promise<ReturnType<typeof listing>>((a,b)=>{resolve=a;reject=b;});
    return {promise,resolve,reject};
  };
  const setup=async()=>{
    const old=deferred(), newest=deferred();
    let srcReads=0,docReads=0;
    const {root,workbench}=install((op,payload)=>{
      if(op!=="list-directory")throw new Error("Unexpected non-list synthetic operation "+op);
      if(payload.directory===".")return rootListing;
      if(payload.directory==="docs")return listing("docs","docs-"+ ++docReads +".txt");
      if(payload.directory!=="src")throw new Error("Unexpected synthetic directory");
      switch(++srcReads){
        case 1: return listing("src","initial.ts");
        case 2: return old.promise;
        case 3: return newest.promise;
        default: throw new Error("Unexpected duplicate src request");
      }
    });
    render(<FileBrowser root={root} running={false} requested={null} onDraft={vi.fn()}/>);
    const src=await screen.findByRole("treeitem",{name:"src"});
    fireEvent.click(src);
    await screen.findByRole("treeitem",{name:"initial.ts"});
    fireEvent.click(screen.getByRole("treeitem",{name:"docs"}));
    await screen.findByRole("treeitem",{name:"docs-1.txt"});
    const refresh=screen.getByRole("button",{name:"刷新文件列表"});
    refresh.focus();
    await act(async()=>{fireEvent.click(refresh);fireEvent.click(refresh);});
    await screen.findByRole("treeitem",{name:"docs-3.txt"});
    const verifyReads=()=>expect(workbench.mock.calls.map(([action,payload])=>[action,payload.directory])).toEqual(
      [".","src","docs",".","src","docs",".","src","docs"].map(directory=>["list-directory",directory]),
    );
    return {old,newest,src,refresh,verifyReads};
  };
  it("does not let older success overwrite newer confirmed children",async()=>{
    const {old,newest,src,refresh,verifyReads}=await setup();
    await act(async()=>newest.resolve(listing("src","new.ts")));
    expect(await screen.findByRole("treeitem",{name:"new.ts"})).toBeTruthy();
    await act(async()=>old.resolve(listing("src","stale.ts")));
    expect(screen.getByRole("treeitem",{name:"new.ts"})).toBeTruthy();
    expect(screen.queryByRole("treeitem",{name:"stale.ts"})).toBeNull();
    expect(src.getAttribute("aria-expanded")).toBe("true");
    expect(window.document.activeElement).toBe(refresh);
    verifyReads();
  });
  it("keeps newest read pending through an older failure independently of the healthy sibling",async()=>{
    const {old,newest,src,refresh,verifyReads}=await setup();
    expect(src.querySelector(".spin")).toBeTruthy();
    await act(async()=>old.reject(new Error("synthetic stale directory failure")));
    expect(src.querySelector(".spin")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    await act(async()=>newest.resolve(listing("src","new.ts")));
    expect(await screen.findByRole("treeitem",{name:"new.ts"})).toBeTruthy();
    expect(src.querySelector(".spin")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(window.document.activeElement).toBe(refresh);
    verifyReads();
  });
});
