// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import type { UiVariant } from "./preferences";
import { UiVariantPicker } from "./UiVariantPicker";

afterEach(cleanup);

function VariantHarness({ update, compact = false }: { update: (value: UiVariant) => void; compact?: boolean }) {
  const [variant, setVariant] = useState<UiVariant>("classic");
  return <I18nProvider language="en-US"><UiVariantPicker value={variant} compact={compact} onChange={next => {
    update(next);
    setVariant(next);
  }} /></I18nProvider>;
}

it("does not activate an appearance option repeatedly while Enter is held", async () => {
  const user = userEvent.setup();
  const update = vi.fn();
  render(<VariantHarness update={update} />);
  const picker = within(screen.getByRole("group", { name: "Interface" }));
  const classic = picker.getByRole("button", { name: /^Classic/ });
  const glass = picker.getByRole("button", { name: /^Liquid Glass/ });
  await user.tab();
  expect(document.activeElement).toBe(classic);
  await user.tab();
  expect(document.activeElement).toBe(glass);

  await user.keyboard("{Enter}");
  // jsdom has no native button default for these explicit repeated keydowns.
  // Mirror the default Enter activation only when the real React handler did not cancel it.
  for (let repeat = 0; repeat < 3; repeat++) {
    if (fireEvent.keyDown(glass, { key: "Enter", code: "Enter", repeat: true })) {
      fireEvent.click(glass, { detail: 0 });
    }
  }
  expect(update.mock.calls).toEqual([["liquid-glass"]]);
  expect(glass.getAttribute("aria-pressed")).toBe("true");
  expect(classic.getAttribute("aria-pressed")).toBe("false");
  expect(document.activeElement).toBe(glass);

  // A newly pressed Enter is still a legitimate explicit retry.
  await user.keyboard("{Enter}");
  expect(update.mock.calls).toEqual([["liquid-glass"], ["liquid-glass"]]);
  expect(document.activeElement).toBe(glass);
  await user.tab({ shift: true });
  await user.keyboard(" ");
  expect(update.mock.calls).toEqual([["liquid-glass"], ["liquid-glass"], ["classic"]]);
  expect(document.activeElement).toBe(classic);
  expect(classic.getAttribute("aria-pressed")).toBe("true");
});

it("still lets a compact chooser activate its current option for normal dismissal", async () => {
  const user = userEvent.setup();
  const activate = vi.fn();
  render(<VariantHarness compact update={activate} />);
  const classic = screen.getByRole("button", { name: "Classic" });
  await user.tab();
  expect(document.activeElement).toBe(classic);
  await user.keyboard("{Enter}");
  expect(activate.mock.calls).toEqual([["classic"]]);
});

it("does not cancel Enter belonging to an input composition", () => {
  const update = vi.fn();
  render(<VariantHarness update={update} />);
  const glass = screen.getByRole("button", { name: /^Liquid Glass/ });
  expect(fireEvent.keyDown(glass, { key: "Enter", repeat: true, isComposing: true })).toBe(true);
  expect(fireEvent.keyDown(glass, { key: "Enter", repeat: true, keyCode: 229 })).toBe(true);
  expect(update).not.toHaveBeenCalled();
});
