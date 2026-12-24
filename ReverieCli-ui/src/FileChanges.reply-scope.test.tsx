// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { FileChanges } from "./FileChanges";
import { I18nProvider } from "./i18n";

afterEach(cleanup);
const replyError = "Could not verify the file changes for this session. Refresh to try again.";
const prior = { path: "fixture/prior.txt", operation: "modify", timestamp: "", diff: "+known row",
  additions: 1, deletions: 0, truncated: false, unavailable: false };
const other = { ...prior, path: "fixture/foreign.txt", diff: "+foreign row" };

function show(request: ReturnType<typeof vi.fn>) {
  window.reverie = { request } as unknown as typeof window.reverie;
  render(<I18nProvider language="en-US">
    <FileChanges projectRoot="C:/Synthetic" sessionId="current" running={false} revision={0} />
  </I18nProvider>);
}

it.each([
  ["missing session", { changes: [], partial: false }],
  ["different session", { session_id: "foreign", changes: [], partial: false }],
])("does not confirm an empty preview from a reply with %s", async (_case, response) => {
  const request = vi.fn().mockResolvedValue(response);
  show(request);
  expect((await screen.findByRole("alert")).textContent).toBe(replyError);
  expect(screen.queryByText("No file changes yet")).toBeNull();
  expect(screen.queryByLabelText("+0 −0")).toBeNull();
  expect(request).toHaveBeenCalledTimes(1);
});

it("keeps a prior own row visibly stale on a foreign reply, then accepts an older correctly scoped reply with unknown coverage", async () => {
  const request = vi.fn()
    .mockResolvedValueOnce({ session_id: "current", changes: [prior], partial: false })
    .mockResolvedValueOnce({ session_id: "foreign", changes: [other], partial: false })
    .mockResolvedValueOnce({ session_id: "current", changes: [] });
  show(request);
  expect(await screen.findByText("+known row")).toBeTruthy();
  const refresh = screen.getByRole("button", { name: "Refresh changes" });
  fireEvent.click(refresh);
  expect((await screen.findByRole("alert")).textContent).toBe(replyError);
  expect(screen.queryByText("+foreign row")).toBeNull();
  expect(screen.getByText("+known row")).toBeTruthy();
  expect(screen.getByText("Showing the last successful read. The current changes are unconfirmed.")).toBeTruthy();
  fireEvent.click(refresh);
  expect(await screen.findByText("No changes returned. The coverage is unconfirmed.")).toBeTruthy();
  expect(screen.queryByText("+known row")).toBeNull();
  expect(screen.queryByText("No file changes yet")).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(request.mock.calls).toEqual(Array.from({ length: 3 }, () =>
    ["getFileChanges", { sessionId: "current", projectRoot: "C:/Synthetic" }]));
});

it("an omitted changes array is retryable instead of leaving the inspector permanently loading", async () => {
  const request = vi.fn()
    .mockResolvedValueOnce({ session_id: "current", partial: false })
    .mockResolvedValueOnce({ session_id: "current", changes: [], partial: false });
  show(request);
  expect((await screen.findByRole("alert")).textContent).toBe(replyError);
  const refresh = screen.getByRole("button", { name: "Refresh changes" });
  expect(refresh.getAttribute("aria-disabled")).toBe("false");
  fireEvent.click(refresh);
  expect(await screen.findByText("No file changes yet")).toBeTruthy();
  expect(screen.getByLabelText("+0 −0")).toBeTruthy();
});
