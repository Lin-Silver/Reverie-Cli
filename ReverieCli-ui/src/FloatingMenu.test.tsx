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
