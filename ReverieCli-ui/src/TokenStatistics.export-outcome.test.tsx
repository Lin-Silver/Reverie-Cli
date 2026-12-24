// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import TokenStatistics from "./TokenStatistics";
import type { TokenFilters, TokenStatisticsData } from "./types";

afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });
const options: TokenStatisticsData["options"] = {
  projects: [{ id:"fixture", name:"Synthetic", path:"C:/Synthetic" }],
  sessions:["a","b"].map(id=>({id:"fixture::"+id,session_id:id,name:"Conversation "+id,project_id:"fixture",project_name:"Synthetic"})),
  models:["a","b"].map(id=>({id:"synthetic-"+id+"::fixture",name:"Model fixture",provider:"synthetic-"+id})),
};
function report(filters: TokenFilters): TokenStatisticsData {
  return {
    filters, options, timezone:"UTC", daily:[], prices:{}, excluded_historical_calls:0, warnings:[], models:[],
    totals:{calls:0,input_tokens:0,uncached_input_tokens:0,cached_input_tokens:0,output_tokens:0,total_tokens:0,
      api_calls:0,mixed_calls:0,local_calls:0,historical_calls:0,unknown_cache_calls:0,unpriced_calls:0,costs:{}},
  };
}
const exported = { type: "token.csv", filename: "Synthetic.csv", content: "model,total_tokens\r\n" };
const fail = "Could not export CSV. Try again.";
const requested = "CSV download requested. Check your downloads to confirm it was saved.";
function mount(exportRequest: (scope: { projectRoot: string; filters: TokenFilters }) => Promise<unknown>) {
  const request = vi.fn(async (action: string, payload: { projectRoot: string; filters: TokenFilters }) => {
    if(action === "getTokenStatistics")return {type:"token.statistics",statistics:report(payload.filters)};
    if(action === "exportTokenStatistics")return exportRequest(payload);
    throw new Error("Unexpected request: "+action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  const create = vi.fn((_blob: Blob) => "blob:synthetic-token-export");
  class MockURL extends URL { static createObjectURL=create; static revokeObjectURL=vi.fn(); }
  vi.stubGlobal("URL", MockURL);
  const anchor = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  render(<I18nProvider language="en-US"><TokenStatistics projectRoot="C:/Synthetic" /></I18nProvider>);
  const button = screen.getByRole("button", { name: "Export CSV" }) as HTMLButtonElement;
  return { request, button, anchor, create };
}
async function ready(button: HTMLButtonElement) { await waitFor(() => expect(button.disabled).toBe(false)); }

it("makes an empty backend error visible and distinguishes retry dispatch from a saved file", async () => {
  const {button, anchor}=mount(vi.fn().mockRejectedValueOnce("").mockResolvedValueOnce(exported));
  await ready(button);
  fireEvent.click(button);
  expect((await screen.findByRole("alert")).textContent).toBe(fail);
  expect(anchor).not.toHaveBeenCalled();
  expect(screen.queryByText(requested)).toBeNull();
  await ready(button);
  fireEvent.click(button);
  expect(await screen.findByText(requested)).toBeTruthy();
  expect(anchor).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByText(/CSV saved successfully/i)).toBeNull();
});

it.each([{ filename: "", content: exported.content }, { filename: exported.filename, content: null }])(
  "rejects a malformed fulfilled CSV without creating a download", async malformed => {
    const {button, anchor, create}=mount(vi.fn().mockResolvedValue({type:"token.csv",...malformed}));
    await ready(button);
    fireEvent.click(button);
    expect((await screen.findByRole("alert")).textContent).toContain("The export response was invalid.");
    expect(anchor).not.toHaveBeenCalled();
    expect(create).not.toHaveBeenCalled();
    expect(screen.queryByText(requested)).toBeNull();
  },
);

it.each([
  ["Conversation", "session", "fixture::a", "fixture::b"],
  ["Model", "model", "synthetic-a::fixture", "synthetic-b::fixture"],
] as const)("does not attach an old %s export rejection or download to the new filter", async (label, filter, before, after) => {
  let rejectOld!: (failure: Error) => void;
  const first = new Promise((_resolve, reject) => { rejectOld=reject; });
  const { request, button, anchor }=mount(vi.fn().mockReturnValueOnce(first).mockResolvedValueOnce(exported));
  await ready(button);
  fireEvent.change(screen.getByRole("combobox", {name:label}), {target:{value:before}});
  await ready(button);
  fireEvent.click(button);
  expect(button.disabled).toBe(true);
  fireEvent.change(screen.getByRole("combobox", {name:label}), {target:{value:after}});
  expect(await screen.findByText(/previous CSV wasn.t downloaded/)).toBeTruthy();
  await act(async () => { rejectOld(new Error("Old owner export error")); });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(anchor).not.toHaveBeenCalled();
  await ready(button);
  fireEvent.click(button);
  expect(await screen.findByText(requested)).toBeTruthy();
  expect(screen.queryByText(/previous CSV wasn.t downloaded/)).toBeNull();
  expect(anchor).toHaveBeenCalledTimes(1);
  expect(request.mock.calls.filter(([action])=>action==="exportTokenStatistics")).toEqual([before,after].map(value=>
    ["exportTokenStatistics",{projectRoot:"C:/Synthetic",filters:{[filter]:value}}]));
});

const nativeColumns = "occurred_at,project_name,project_id,session_name,session_id,provider,model,model_display_name,calls,input_tokens,uncached_input_tokens,cached_input_tokens,output_tokens,reasoning_tokens,cache_creation_tokens,total_tokens,usage_source,input_source,output_source,total_source,currency,estimated_cost";
const nativeRow = (title: string) => ["2026-12-21", "P", "p", '"' + title.replace(/"/g,'""') + '"', ...Array<string>(18).fill("")].join(",");
const nativeReceipt = (content: string, extra: Record<string,unknown> = {}) => ({type:"token.csv",filename:"用量明细.csv",content,...extra});
function detail(label: string) {
  return screen.getByText(label, {selector:"dt"}).nextElementSibling?.textContent;
}
it("reports the suggested filename, logical data rows and exact sampling positions without changing CSV bytes or repeating a request",async()=>{
  const body = nativeColumns + "\r\n" + [nativeRow('Line 1, "quoted"\r\nLine 2'),nativeRow("plain"),nativeRow("x\ny")].join("\r\n") + "\r\n";
  const {button,request,anchor,create} = mount(vi.fn().mockResolvedValue(nativeReceipt(body,{mcp_sampling_rows:[1,3]})));
  await ready(button); fireEvent.click(button);
  await waitFor(()=>expect(detail("Data rows (header excluded)")).toBe("3"));
  expect(detail("Suggested filename")).toBe("用量明细.csv");
  expect(detail("MCP sampling data rows")).toBe("1, 3 (2 total)");
  expect(anchor).toHaveBeenCalledTimes(1);
  expect(request.mock.calls.map(c=>c[0])).toEqual(["getTokenStatistics","exportTokenStatistics"]);
  const actual=await new Promise<string>((resolve,reject)=>{const r=new FileReader();r.onerror=()=>reject(r.error);r.onload=()=>resolve(String(r.result));r.readAsDataURL(create.mock.calls[0]![0] as Blob);});
  const bytes=Uint8Array.from(atob(actual.split(",")[1]!),char=>char.charCodeAt(0));
  expect(Array.from(bytes)).toEqual(Array.from(new TextEncoder().encode("\uFEFF"+body)));
});
it("distinguishes a true header-only zero and absent sampling from a complete receipt with an explicitly empty sampling list",async()=>{
  const go=vi.fn().mockResolvedValueOnce(nativeReceipt(nativeColumns+"\r\n")).mockResolvedValueOnce(nativeReceipt(nativeColumns+"\r\n",{mcp_sampling_rows:[]}));
  const {button}=mount(go);await ready(button);fireEvent.click(button);
  await waitFor(()=>expect(detail("Data rows (header excluded)")).toBe("0"));
  expect(screen.queryByText("MCP sampling data rows")).toBeNull();
  await ready(button);fireEvent.click(button);
  await waitFor(()=>expect(detail("MCP sampling data rows")).toBe("0 reported"));
});
it.each([
  ["legacy schema","model,total_tokens\r\nfixture,12\r\n"],
  ["wrong width",nativeColumns+"\r\n"+nativeRow("x")+",extra\r\n"],
  ["unterminated quote",nativeColumns+"\r\n"+'"unfinished\r\n'],
  ["missing final record terminator",nativeColumns+"\r\n"+nativeRow("x")],
  ["characters after quoted field",nativeColumns+"\r\n"+nativeRow("x").replace('"x"','"x"oops')+"\r\n"],
  ["lone carriage return",nativeColumns+"\r\n"+nativeRow("x")+"\r"],
])("does not infer data rows for %s or change the existing download",async(_case,body)=>{
  const {button,anchor}=mount(vi.fn().mockResolvedValue(nativeReceipt(body,{mcp_sampling_rows:[1]})));
  await ready(button);fireEvent.click(button);await waitFor(()=>expect(detail("Data rows (header excluded)")).toBe("Unknown"));
  expect(detail("MCP sampling data rows")).toBe("Unknown");
  expect(anchor).toHaveBeenCalledTimes(1);
  expect(screen.getByText(requested)).toBeTruthy();
});
it.each([[0],[2],[1,1],[1.5]])("does not present invalid sampling index metadata as confirmed",async (...values)=>{
  const {button}=mount(vi.fn().mockResolvedValue(nativeReceipt(nativeColumns+"\r\n"+nativeRow("one")+"\r\n",{mcp_sampling_rows:values})));
  await ready(button);fireEvent.click(button);
  await waitFor(()=>expect(detail("Data rows (header excluded)")).toBe("1"));
  expect(detail("MCP sampling data rows")).toBe("Unknown");
});

it("a later export wins if the earlier long in-memory receipt is still being counted; no extra request is made",async()=>{
  const big = nativeColumns+"\r\n"+nativeRow("x".repeat(70000)+'"quoted\r\nline')+"\r\n";
  const {button,request}=mount(vi.fn().mockResolvedValueOnce(nativeReceipt(big,{filename:"old.csv",mcp_sampling_rows:[1]}))
    .mockResolvedValueOnce(nativeReceipt(nativeColumns+"\r\n",{filename:"new.csv"})));
  await ready(button);
  vi.useFakeTimers({toFake:["setTimeout","clearTimeout"]});
  try{
    await act(async()=>{fireEvent.click(button);});
    expect(detail("Suggested filename")).toBe("old.csv");
    expect(detail("Data rows (header excluded)")).toBe("Counting…");
    await act(async()=>{fireEvent.click(button);});
    expect(detail("Suggested filename")).toBe("new.csv");
    expect(detail("Data rows (header excluded)")).toBe("0");
    await act(async()=>{await vi.runAllTimersAsync();});
    expect(detail("Suggested filename")).toBe("new.csv");
    expect(detail("Data rows (header excluded)")).toBe("0");
    expect(screen.queryByText("MCP sampling data rows")).toBeNull();
    expect(request.mock.calls.map(c=>c[0])).toEqual(["getTokenStatistics","exportTokenStatistics","exportTokenStatistics"]);
  }finally{vi.useRealTimers();}
});
it("bounds the visible list of sampling indices but reports the exact number; long valid quoted records can be counted",async()=>{
  const big=nativeColumns+"\r\n"+Array.from({length:15},(_,i)=>nativeRow(i===0?"x".repeat(70000)+'",\r\ncontinued':"plain")).join("\r\n")+"\r\n";
  const {button}=mount(vi.fn().mockResolvedValue(nativeReceipt(big,{mcp_sampling_rows:Array.from({length:15},(_,i)=>i+1)})));
  await ready(button);fireEvent.click(button);
  await waitFor(()=>expect(detail("Data rows (header excluded)")).toBe("15"));
  expect(detail("MCP sampling data rows")).toBe("1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12… (15 total)");
});
it("keeps untyped legacy downloads compatible but never attests row counts from an unrecognized envelope",async()=>{
  const {button,anchor}=mount(vi.fn().mockResolvedValue({filename:"legacy.csv",content:nativeColumns+"\r\n"}));
  await ready(button);fireEvent.click(button);
  await waitFor(()=>expect(detail("Data rows (header excluded)")).toBe("Unknown"));
  expect(anchor).toHaveBeenCalledTimes(1);
});
