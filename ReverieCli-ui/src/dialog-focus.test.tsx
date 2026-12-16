// @vitest-environment jsdom
import { useRef } from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useDialogFocus } from "./dialog-focus";
import { focusableElements } from "./focusable-elements";

afterEach(cleanup);

it('excludes closed details contents while preserving the summary and its controls', () => {
  const view = render(<div><details><summary id="summary" tabIndex={0}>Details <a id="summary-link" href="#details">Shortcut</a></summary><button id="closed">Hidden details action</button><details open><summary tabIndex={0}>Nested</summary><button>Still hidden</button></details></details><button id="outside">Outside</button></div>);
  expect(focusableElements(view.container).map(element => element.id)).toEqual(['summary','summary-link','outside']);
});

function Dialog({ close = () => {} }: { close?: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  useDialogFocus(ref, close);
  return <div ref={ref} role="dialog" aria-label="Options" tabIndex={-1}>
    <section hidden><button autoFocus>Hidden action</button></section>
    <input type="hidden" aria-label="Private metadata" />
    <button>First action</button>
    <section inert><button>Inert action</button></section>
    <section style={{ display: "none" }}><button>Collapsed action</button></section>
    <fieldset disabled><button>Unavailable action</button></fieldset>
    <button>Last action</button>
    <section aria-hidden="true"><button>Hidden footer</button></section>
  </div>;
}

it("focuses usable controls and cycles past hidden, inert and disabled ancestors", () => {
  render(<Dialog />);
  const dialog = screen.getByRole("dialog");
  const first = screen.getByRole("button", { name: "First action" });
  const last = screen.getByRole("button", { name: "Last action" });
  expect(document.activeElement).toBe(first);
  fireEvent.keyDown(first, { key: "Tab", shiftKey: true });
  expect(document.activeElement).toBe(last);
  fireEvent.keyDown(last, { key: "Tab" });
  expect(document.activeElement).toBe(first);
  dialog.focus();
  fireEvent.keyDown(dialog, { key: "Tab" });
  expect(document.activeElement).toBe(first);
});

it("leaves Escape to the input method until composition has finished", () => {
  const close = vi.fn();
  render(<Dialog close={close} />);
  const dialog = screen.getByRole("dialog");
  fireEvent.keyDown(dialog, { key: "Escape", isComposing: true });
  fireEvent.keyDown(dialog, { key: "Escape", keyCode: 229 });
  expect(close).not.toHaveBeenCalled();
  fireEvent.keyDown(dialog, { key: "Escape" });
  expect(close).toHaveBeenCalledOnce();
});

it("restores the trigger when a dialog is removed", () => {
  const trigger = document.createElement("button");
  document.body.append(trigger);
  trigger.focus();
  const view = render(<Dialog />);
  view.unmount();
  expect(document.activeElement).toBe(trigger);
  trigger.remove();
});
