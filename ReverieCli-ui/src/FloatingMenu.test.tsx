// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { FloatingMenu } from "./FloatingMenu";

afterEach(cleanup);

function Menu({ close = () => {} }: { close?: () => void }) {
  return <><button>Open options</button><FloatingMenu className="options" label="Options" close={close}>
    <section hidden><button>Hidden action</button></section>
    <button>First action</button>
    <section inert><button>Inert action</button></section>
    <fieldset disabled><button>Unavailable action</button></fieldset>
    <button>Last action</button>
  </FloatingMenu></>;
}

it("moves among usable menu actions without entering hidden or inert groups", () => {
  render(<Menu />);
  const first = screen.getByRole("button", { name: "First action" });
  const last = screen.getByRole("button", { name: "Last action" });
  expect(document.activeElement).toBe(first);
  fireEvent.keyDown(first, { key: "ArrowDown" });
  expect(document.activeElement).toBe(last);
  fireEvent.keyDown(last, { key: "Home" });
  expect(document.activeElement).toBe(first);
  fireEvent.keyDown(first, { key: "ArrowUp" });
  expect(document.activeElement).toBe(last);
});

it("does not close a menu while Escape belongs to IME composition", () => {
  const close = vi.fn();
  render(<Menu close={close} />);
  const menu = screen.getByRole("dialog", { name: "Options" });
  fireEvent.keyDown(menu, { key: "Escape", isComposing: true });
  fireEvent.keyDown(menu, { key: "Escape", keyCode: 229 });
  expect(close).not.toHaveBeenCalled();
  fireEvent.keyDown(menu, { key: "Escape" });
  expect(close).toHaveBeenCalledOnce();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Open options" }));
});

it("starts ArrowUp at the last action when the menu itself holds focus", () => {
  render(<Menu />);
  const menu = screen.getByRole("dialog", { name: "Options" });
  menu.tabIndex = -1;
  menu.focus();
  fireEvent.keyDown(menu, { key: "ArrowUp" });
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Last action" }));
});


it("preserves modified navigation keys and a child's explicitly handled key", () => {
  const handled = vi.fn();
  render(<><button>Trigger</button><FloatingMenu className="options" label="Options" close={() => {}}>
    <button onKeyDown={event => { if (event.key === "Home" && !event.ctrlKey) { handled(); event.preventDefault(); } }}>First action</button>
    <button>Last action</button>
  </FloatingMenu></>);
  const first = screen.getByRole("button", { name: "First action" });
  const last = screen.getByRole("button", { name: "Last action" });
  for (const key of ["ArrowDown", "ArrowUp", "End", "Home"]) {
    for (const options of [{ altKey: true }, { ctrlKey: true }, { metaKey: true }, { shiftKey: true }, { isComposing: true }, { keyCode: 229 }]) {
      last.focus();
      expect(fireEvent.keyDown(last, { key, ...options })).toBe(true);
      expect(document.activeElement).toBe(last);
    }
  }
  first.focus();
  expect(fireEvent.keyDown(first, { key: "Home" })).toBe(false);
  expect(handled).toHaveBeenCalledOnce();
  expect(document.activeElement).toBe(first);
  // A plain, unhandled arrow still moves among the menu actions.
  expect(fireEvent.keyDown(first, { key: "ArrowDown" })).toBe(false);
  expect(document.activeElement).toBe(last);
});

it("does not hijack navigation on native or editable controls inside the menu", () => {
  render(<><button>Trigger</button><FloatingMenu className="options" label="Options" close={() => {}}>
    <button>First action</button>
    <label>Theme<select defaultValue="light"><option value="light">Light</option><option value="dark">Dark</option></select></label>
    <input aria-label="Query" defaultValue="text" />
    <textarea aria-label="Notes" />
    <div role="textbox" aria-label="Editable note" contentEditable suppressContentEditableWarning tabIndex={0}>draft</div>
    <a href="#details">Details link</a>
    <button>Last action</button>
  </FloatingMenu></>);
  for (const element of [
    screen.getByRole("combobox", { name: "Theme" }),
    screen.getByRole("textbox", { name: "Query" }),
    screen.getByRole("textbox", { name: "Notes" }),
    screen.getByRole("textbox", { name: "Editable note" }),
    screen.getByRole("link", { name: "Details link" }),
  ]) {
    element.focus();
    for (const key of ["ArrowDown", "ArrowUp", "Home", "End"]) {
      expect(fireEvent.keyDown(element, { key })).toBe(true);
      expect(document.activeElement).toBe(element);
    }
  }
});

it("does not override a button's handled arrow, but moves after the next unhandled arrow", () => {
  const handled = vi.fn();
  render(<><button>Trigger</button><FloatingMenu className="options" label="Options" close={() => {}}>
    <button onKeyDown={event => { if (event.key === "ArrowDown") { handled(); event.preventDefault(); } }}>First action</button>
    <button>Last action</button>
  </FloatingMenu></>);
  const first = screen.getByRole("button", { name: "First action" });
  const last = screen.getByRole("button", { name: "Last action" });
  expect(document.activeElement).toBe(first);
  expect(fireEvent.keyDown(first, { key: "ArrowDown" })).toBe(false);
  expect(handled).toHaveBeenCalledOnce();
  expect(document.activeElement).toBe(first);
  expect(fireEvent.keyDown(first, { key: "ArrowUp" })).toBe(false);
  expect(document.activeElement).toBe(last);
});
