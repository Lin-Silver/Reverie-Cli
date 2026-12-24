// @vitest-environment jsdom
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

const getDocument=vi.hoisted(()=>vi.fn());
vi.mock("pdfjs-dist",()=>({getDocument,GlobalWorkerOptions:{}}));
vi.mock("pdfjs-dist/build/pdf.worker.min.mjs?url",()=>({default:"fixture-worker"}));
import { PdfPreview } from "./PdfPreview";

afterEach(()=>{cleanup();getDocument.mockReset();});

const a="data:application/pdf;base64,AA==", b="data:application/pdf;base64,AQ==";
function deferred<T>() {
  let resolve!:(value:T)=>void;
  const promise=new Promise<T>(ok=>{resolve=ok;});
  return {promise,resolve};
}
function task(promise:Promise<unknown>) {
  return {promise,destroy:vi.fn(async()=>{})};
}
function documentWith(pages:number,draw:(canvas:HTMLCanvasElement)=>Promise<void>) {
  return {numPages:pages,getPage:vi.fn(async()=>({
    getViewport:()=>({width:100,height:200}),
    render:({canvas}:{canvas:HTMLCanvasElement})=>({promise:draw(canvas)}),
  }))};
}
const canvas=()=>document.querySelector("canvas")!;
const onPage=()=>{};
const preview=(url:string,page=1)=><PdfPreview url={url} page={page} onPage={onPage} />;
const hidden=()=>expect(canvas().style.display).toBe("none");

it("reports malformed encoded input instead of throwing from the renderer effect",()=>{
  expect(()=>render(preview("data:application/pdf;base64,%%%"))).not.toThrow();
  expect(screen.getByRole("alert").textContent).toBeTruthy();
  expect(screen.queryByRole("status")).toBeNull();
  expect(getDocument).not.toHaveBeenCalled();
  hidden();
});

it("reports a synchronous document initialization failure without stale canvas content",()=>{
  getDocument.mockImplementationOnce(()=>{throw Error("Synthetic initialization error");});
  expect(()=>render(preview(a))).not.toThrow();
  expect(screen.getByRole("alert").textContent).toContain("Synthetic initialization error");
  expect(screen.queryByRole("status")).toBeNull();
  hidden();
});

it("does not show document A pages or canvas while a different PDF B is loading and then fails",async()=>{
  const first=task(Promise.resolve(documentWith(3,async node=>{node.dataset.rendered="A";})));
  const pending=deferred<unknown>();
  getDocument.mockReturnValueOnce(first).mockReturnValueOnce(task(pending.promise));
  const view=render(preview(a));
  await waitFor(()=>expect(canvas().dataset.rendered).toBe("A"));
  expect(screen.getByText("1 / 3")).toBeTruthy();
  const old=canvas();
  view.rerender(preview(b));
  expect(first.destroy).toHaveBeenCalledOnce();
  expect(canvas()).not.toBe(old);
  expect(canvas().dataset.rendered).toBeUndefined();
  expect(screen.getByText("1 / ?")).toBeTruthy();
  expect(screen.getByRole("status")).toBeTruthy();
  expect(screen.getByRole("button",{name:"下一页"})).toHaveProperty("disabled",true);
  hidden();
  await act(async()=>pending.resolve(documentWith(1,async()=>{throw Error("Synthetic render error");})));
  expect(screen.getByRole("alert").textContent).toContain("Synthetic render error");
  expect(screen.queryByRole("status")).toBeNull();
  expect(canvas().dataset.rendered).toBeUndefined();
  hidden();
});

it("isolates a delayed page rendering from the new page of the same document",async()=>{
  const pending=deferred<void>();
  const first=task(Promise.resolve(documentWith(3,async node=>{
    node.dataset.renderStarted="1";
    await pending.promise;
    node.dataset.rendered="1";
  })));
  const second=task(Promise.resolve(documentWith(3,async node=>{node.dataset.rendered="2";})));
  getDocument.mockReturnValueOnce(first).mockReturnValueOnce(second);
  const view=render(preview(a,1));
  await waitFor(()=>expect(canvas().dataset.renderStarted).toBe("1"));
  const old=canvas();
  view.rerender(preview(a,2));
  await waitFor(()=>expect(canvas().dataset.rendered).toBe("2"));
  const next=canvas();
  expect(next).not.toBe(old);
  expect(screen.getByText("2 / 3")).toBeTruthy();
  expect(next.style.display).not.toBe("none");
  await act(async()=>pending.resolve());
  expect(canvas()).toBe(next);
  expect(next.dataset.rendered).toBe("2");
  expect(old.dataset.rendered).toBe("1");
  expect(screen.queryByRole("status")).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
});
