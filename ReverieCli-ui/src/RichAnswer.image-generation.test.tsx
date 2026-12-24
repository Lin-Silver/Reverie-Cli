// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { AnswerImage } from "./RichAnswer";
import { I18nProvider } from "./i18n";

afterEach(cleanup);

// Inert local values for synthetic error events; no network or image decoding involved.
const a = "data:image/png;base64,AAA=";
const b = "data:image/png;base64,AAE=";
const label = "Synthetic diagram";
const displayed = () => screen.getByRole("img", { name: label });
const view = (url: string, alt = label) => <AnswerImage url={url} alt={alt} className="fixture-image" />;

it("keeps a failed source as a fallback until its source changes and permits A to render again after B", () => {
  const { rerender } = render(view(a));
  const first = displayed();
  expect(first.tagName).toBe("IMG");
  fireEvent.error(first);
  expect(displayed().tagName).toBe("SPAN");
  rerender(view(a));
  expect(displayed().tagName).toBe("SPAN");
  rerender(view(a, "Updated label"));
  expect(screen.getByRole("img", {name:"Updated label"}).tagName).toBe("SPAN");

  rerender(view(b));
  const second = displayed() as HTMLImageElement;
  expect(second.tagName).toBe("IMG");
  expect(second.getAttribute("src")).toBe(b);
  rerender(view(a));
  const third = displayed() as HTMLImageElement;
  expect(third.tagName).toBe("IMG");
  expect(third.getAttribute("src")).toBe(a);
  expect(third.getAttribute("referrerpolicy")).toBe("no-referrer");
  expect(third.crossOrigin).toBe("anonymous");
  expect(third.className).toBe("fixture-image");
});

it("keeps a new source independent of an old image node's delayed error", () => {
  const {rerender} = render(view(a));
  const old = displayed();
  rerender(view(b));
  const next = displayed() as HTMLImageElement;
  expect(next).not.toBe(old);
  expect(next.getAttribute("src")).toBe(b);
  fireEvent.error(old);
  expect(displayed()).toBe(next);
  fireEvent.error(next);
  expect(displayed().tagName).toBe("SPAN");
  rerender(view(b));
  expect(displayed().tagName).toBe("SPAN");
});

it("preserves the existing unsupported-source fallback without carrying a prior failure into a later image", () => {
  const {rerender} = render(view(a));
  fireEvent.error(displayed());
  expect(displayed().tagName).toBe("SPAN");
  rerender(view("file:///synthetic/blocked.png"));
  expect(displayed().tagName).toBe("SPAN");
  expect(document.querySelector("img")).toBeNull();
  rerender(view(a));
  expect(displayed().tagName).toBe("IMG");
  expect(displayed().getAttribute("src")).toBe(a);
});

it.each([["zh-CN", "图片无法显示"], ["en-US", "Image unavailable"]] as const)(
  "shows a named, readable fallback for whitespace-only alt text (%s)", (language, expected) => {
    const { container } = render(<I18nProvider language={language}>{view("", " \t\u00a0\u3000 ")}</I18nProvider>);
    const fallback = screen.getByRole("img", { name: expected });
    expect(fallback.tagName).toBe("SPAN");
    expect(fallback.textContent).toBe(expected);
    expect(container.querySelector("img")).toBeNull();
  },
);

it("preserves an available fallback description verbatim rather than trimming it", () => {
  const alt = "  The synthetic diagram\n ";
  const { container } = render(view("", alt));
  const fallback = screen.getByRole("img", { name: "The synthetic diagram" });
  expect(fallback.textContent).toBe(alt);
  expect(fallback.getAttribute("aria-label")).toBe(alt);
  expect(container.querySelector("img")).toBeNull();
});

