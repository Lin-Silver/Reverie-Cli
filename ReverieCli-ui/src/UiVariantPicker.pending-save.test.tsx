// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import type { UiVariant } from "./preferences";
import { UiVariantPicker } from "./UiVariantPicker";

afterEach(cleanup);

function deferred() {
  let resolve!: (value: boolean) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<boolean>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

function Picker({ update }: { update: (value: UiVariant) => Promise<boolean> }) {
  const [value, setValue] = useState<UiVariant>("classic");
  return <I18nProvider language="en-US">
    <UiVariantPicker value={value} onChange={variant => {
      setValue(variant); // Matches the Settings renderer's optimistic selection.
      return update(variant);
    }} />
  </I18nProvider>;
}

const glass = () => screen.getByRole<HTMLButtonElement>("button", { name: /^Liquid Glass/ });
const classic = () => screen.getByRole<HTMLButtonElement>("button", { name: /^Classic/ });

it("coalesces the same unsettled appearance selection without blocking pointer or keyboard focus", async () => {
  const selection = deferred();
  const update = vi.fn().mockReturnValueOnce(selection.promise).mockResolvedValue(true);
  const user = userEvent.setup();
  render(<Picker update={update} />);
  await user.dblClick(glass());
  await user.keyboard(" ");
  expect(update.mock.calls).toEqual([["liquid-glass"]]);
  expect(glass().getAttribute("aria-pressed")).toBe("true");
  expect(glass().disabled).toBe(false);
  expect(document.activeElement).toBe(glass());

  await act(async () => selection.resolve(true));
  await user.keyboard(" ");
  expect(update.mock.calls).toEqual([["liquid-glass"], ["liquid-glass"]]);
  expect(document.activeElement).toBe(glass());
});

it("lets another choice supersede a slow save, and old acknowledgements cannot unlock the new selection", async () => {
  const first = deferred(), second = deferred(), last = deferred();
  const update = vi.fn()
    .mockReturnValueOnce(first.promise)
    .mockReturnValueOnce(second.promise)
    .mockReturnValueOnce(last.promise)
    .mockResolvedValue(true);
  render(<Picker update={update} />);
  fireEvent.click(glass());
  fireEvent.click(classic());
  fireEvent.click(glass());
  expect(update.mock.calls).toEqual([["liquid-glass"], ["classic"], ["liquid-glass"]]);
  expect(glass().getAttribute("aria-pressed")).toBe("true");

  await act(async () => { first.resolve(true); second.resolve(true); });
  fireEvent.click(glass());
  expect(update).toHaveBeenCalledTimes(3);
  expect(glass().getAttribute("aria-pressed")).toBe("true");

  await act(async () => last.resolve(true));
  fireEvent.click(glass());
  expect(update).toHaveBeenCalledTimes(4);
});

it("allows an explicit retry after a refused acknowledgement and after a rejected save", async () => {
  const declined = deferred(), rejected = deferred();
  const update = vi.fn().mockReturnValueOnce(declined.promise).mockReturnValueOnce(rejected.promise).mockResolvedValue(true);
  render(<Picker update={update} />);
  fireEvent.click(glass());
  fireEvent.click(glass());
  expect(update).toHaveBeenCalledTimes(1);
  await act(async () => declined.resolve(false));

  fireEvent.click(glass());
  fireEvent.click(glass());
  expect(update).toHaveBeenCalledTimes(2);
  await act(async () => rejected.reject(new Error("synthetic acknowledgement failure")));

  fireEvent.click(glass());
  expect(update).toHaveBeenCalledTimes(3);
});

