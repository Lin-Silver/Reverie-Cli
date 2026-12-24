// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import { PdfPreview } from "./PdfPreview";

// The toolbar needs no document data or worker: keep the synthetic read pending.
vi.mock("pdfjs-dist", () => ({
  GlobalWorkerOptions: {},
  getDocument: () => ({promise: new Promise<never>(() => {}), destroy: async () => {}}),
}));
vi.mock("pdfjs-dist/build/pdf.worker.min.mjs?url", () => ({default: "fixture-worker"}));
afterEach(cleanup);

it.each([
  ["en-US", "Zoom out of PDF", "Reset PDF zoom to 100%", "Zoom in on PDF"],
  ["zh-CN", "缩小 PDF 页面", "将 PDF 缩放重置为 100%", "放大 PDF 页面"],
] as const)("names the PDF zoom actions, preserves keyboard activation, and exposes their current scale (%s)", async (language, out, reset, zoomIn) => {
  const user = userEvent.setup(), onPage = vi.fn();
  render(<I18nProvider language={language}><PdfPreview url="data:application/pdf;base64,AA==" page={1} onPage={onPage}/></I18nProvider>);
  const smaller = screen.getByRole("button", {name: out, description: "100%"});
  const larger = screen.getByRole("button", {name: zoomIn, description: "100%"});
  const center = screen.getByRole("button", {name: `100% · ${reset}`});
  expect(smaller.textContent).toBe("−");
  expect(larger.textContent).toBe("+");
  expect(center.textContent).toBe("100%");
  expect(smaller.title).toBe(out);
  expect(larger.title).toBe(zoomIn);

  larger.focus();
  await user.keyboard("{Enter}");
  expect(screen.getByRole("button", {name: zoomIn, description: "125%"})).toBe(larger);
  expect(screen.getByRole("button", {name: `125% · ${reset}`})).toBe(center);
  expect(center.title).toBe(`125% · ${reset}`);
  expect(document.activeElement).toBe(larger);
  smaller.focus();
  await user.keyboard(" ");
  await user.keyboard(" ");
  expect(screen.getByRole("button", {name: out, description: "75%"})).toBe(smaller);
  center.focus();
  await user.keyboard("{Enter}");
  expect(screen.getByRole("button", {name: `100% · ${reset}`})).toBe(center);
  expect(document.activeElement).toBe(center);
  expect(onPage).not.toHaveBeenCalled();
});
