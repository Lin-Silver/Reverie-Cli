// @vitest-environment jsdom
import { Component, type ReactNode } from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { FileChanges } from "./FileChanges";
import { I18nProvider } from "./i18n";

afterEach(() => { cleanup(); vi.restoreAllMocks(); });
const error = "Could not verify the file changes for this session. Refresh to try again.";
const known = { path: "fixture/known.txt", operation: "modify", timestamp: "", diff: "+known",
  additions: 1, deletions: 0, truncated: false, unavailable: false };

class CrashBoundary extends Component<{ children: ReactNode }, { crashed: boolean }> {
  state = { crashed: false };
  static getDerivedStateFromError() { return { crashed: true }; }
  render() { return this.state.crashed ? <p role="alert">Renderer crashed</p> : this.props.children; }
}

function show(request: ReturnType<typeof vi.fn>, language: "en-US" | "zh-CN" = "en-US") {
  window.reverie = { request } as unknown as typeof window.reverie;
  render(<CrashBoundary><I18nProvider language={language}>
    <FileChanges projectRoot="C:/Synthetic" sessionId="owner" running={false} revision={0} />
  </I18nProvider></CrashBoundary>);
}
const reply = (changes: unknown[]) => ({ session_id: "owner", changes, partial: false });

it.each([
  ["null entry", null],
  ["null diff", { ...known, diff: null }],
  ["object diff", { ...known, diff: { text: "+fake" } }],
  ["unreported counts", { ...known, additions: null, deletions: undefined }],
  ["negative counts", { ...known, additions: -10 }],
])("keeps a same-session malformed receipt (%s) retryable instead of crashing or inventing totals", async (_name, value) => {
  const request = vi.fn().mockResolvedValue(reply([value]));
  show(request);
  expect((await screen.findByRole("alert")).textContent).toBe(error);
  expect(screen.queryByText("Renderer crashed")).toBeNull();
  expect(screen.queryByText("No file changes yet")).toBeNull();
  expect(screen.queryByLabelText("+0 −0")).toBeNull();
  expect(screen.getByRole("button", { name: "Refresh changes" }).getAttribute("aria-disabled")).toBe("false");
});

it("keeps a previous valid diff visibly stale, then accepts a legitimate unavailable preview without fetching the file", async () => {
  const request = vi.fn()
    .mockResolvedValueOnce(reply([known]))
    .mockResolvedValueOnce(reply([{ ...known, path: "fixture/not-opened.txt", diff: null }]))
    .mockResolvedValueOnce(reply([{ ...known, path: "fixture/unavailable.dat", diff: "", unavailable: true, additions: 0 }]));
  show(request);
  expect(await screen.findByText("+known")).toBeTruthy();
  const refresh = screen.getByRole("button", { name: "Refresh changes" });
  fireEvent.click(refresh);
  expect((await screen.findByRole("alert")).textContent).toBe(error);
  expect(screen.getByText("+known")).toBeTruthy();
  expect(screen.getByText("Showing the last successful read. The current changes are unconfirmed.")).toBeTruthy();
  expect(screen.queryByText("fixture/not-opened.txt")).toBeNull();
  fireEvent.click(refresh);
  expect(await screen.findByText("fixture/unavailable.dat")).toBeTruthy();
  expect(screen.getByText(/Binary|binary/)).toBeTruthy();
  expect(screen.getByText("Line counts unavailable", { selector: "code" })).toBeTruthy();
  expect(screen.getByLabelText("Line counts unavailable")).toBeTruthy();
  expect(screen.queryByLabelText("+0 −0")).toBeNull();
  expect(screen.queryByText("+known")).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(request.mock.calls).toEqual(Array.from({ length: 3 }, () =>
    ["getFileChanges", { sessionId: "owner", projectRoot: "C:/Synthetic" }]));
});

it.each([
  ["en-US", "Preview lines: ", "Line counts unavailable"],
  ["zh-CN", "预览行数：", "行数未知"],
] as const)("counts only available previews and labels truncated and unknown lines in %s",async(language, prefix, unknown)=>{
  const rows=[
    { ...known, path:"fixture/exact.txt", additions:2, deletions:1 },
    { ...known, path:"fixture/clipped.txt", additions:3, deletions:2, truncated:true },
    { ...known, path:"fixture/missing.dat", additions:11, deletions:7, unavailable:true, truncated:true, diff:"" },
  ];
  const request=vi.fn().mockResolvedValue(reply(rows));
  show(request,language);
  expect(await screen.findByLabelText(prefix + "+5 −3")).toBeTruthy();
  const counts=Array.from(document.querySelectorAll("details.file-change > summary > code"), el=>el.textContent);
  expect(counts).toEqual(["+2 −1",prefix + "+3 −2",unknown]);
  expect(screen.queryByLabelText("+16 −10")).toBeNull();
  expect(document.querySelectorAll("pre.change-diff")).toHaveLength(2);
  expect(request.mock.calls).toEqual([["getFileChanges",{sessionId:"owner",projectRoot:"C:/Synthetic"}]]);
});

it("keeps a measured zero distinct from an unavailable or truncated preview",async()=>{
  const request=vi.fn().mockResolvedValue(reply([{...known,additions:0,deletions:0,diff:""}]));
  show(request);
  expect(await screen.findByLabelText("+0 −0")).toBeTruthy();
  expect(document.querySelector("details.file-change > summary > code")?.textContent).toBe("+0 −0");
  expect(screen.queryByText("Line counts unavailable")).toBeNull();
});
