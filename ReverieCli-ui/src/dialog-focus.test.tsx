// @vitest-environment jsdom
import { useLayoutEffect, useRef } from "react";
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

it("handles Escape on the first paint before passive effects run", () => {
  const close = vi.fn();
  function FirstFrame() {
    useLayoutEffect(() => {
      fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    }, []);
    return <Dialog close={close} />;
  }
  render(<FirstFrame />);
  expect(close).toHaveBeenCalledOnce();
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

function StackedDialog({ kind, close }: { kind: string; close: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const backdrop = useRef<HTMLDivElement>(null);
  useDialogFocus(ref, close, backdrop);
  return <div ref={backdrop} data-testid={kind + ' backdrop'} style={{ zIndex: 100 }}>
    <div ref={ref} role="dialog" aria-modal="true" aria-label={kind} tabIndex={-1}>
      <button>{kind} first</button>
      <button>{kind} last</button>
    </div>
  </div>;
}

it.each([['Search','Command'], ['Command','Search']])(
  'keeps the latest %s / %s pair in ownership order instead of DOM order',
  (first, top) => {
    function Scene({ visible }: { visible: string[] }) {
      return <div><button>Origin</button>{['Command','Search'].map(kind => visible.includes(kind) && <StackedDialog
        kind={kind} key={kind} close={() => closed.push(kind)} />)}</div>;
    }
    const closed: string[] = [];
    const view = render(<Scene visible={[]} />);
    const origin = screen.getByRole('button', { name: 'Origin' });
    origin.focus();
    view.rerender(<Scene visible={[first]} />);
    const earlier = screen.getByRole('button', { name: first + ' last' });
    earlier.focus();
    view.rerender(<Scene visible={[first, top]} />);
    const under = screen.getByTestId(first + ' backdrop');
    const above = screen.getByTestId(top + ' backdrop');
    expect(under.hasAttribute('inert')).toBe(true);
    expect(above.hasAttribute('inert')).toBe(false);
    expect(Number(above.style.zIndex)).toBeGreaterThan(Number(under.style.zIndex));
    const topFirst = screen.getByRole('button', { name: top + ' first' });
    const topLast = screen.getByRole('button', { name: top + ' last' });
    expect(document.activeElement).toBe(topFirst);
    fireEvent.keyDown(topFirst, { key: 'Tab', shiftKey: true });
    expect(document.activeElement).toBe(topLast);
    fireEvent.keyDown(topLast, { key: 'Tab' });
    expect(document.activeElement).toBe(topFirst);
    fireEvent.keyDown(topFirst, { key: 'Escape', isComposing: true });
    expect(closed).toEqual([]);
    fireEvent.keyDown(topFirst, { key: 'Escape' });
    expect(closed).toEqual([top]);
    view.rerender(<Scene visible={[first]} />);
    expect(under.hasAttribute('inert')).toBe(false);
    expect(under.style.zIndex).toBe('100');
    expect(document.activeElement).toBe(earlier);
    fireEvent.keyDown(earlier, { key: 'Escape' });
    expect(closed).toEqual([top, first]);
    view.rerender(<Scene visible={[]} />);
    expect(document.activeElement).toBe(origin);
  });

it('does not take focus when a registered lower layer disappears first', () => {
  const close = () => {};
  function Scene({ showLower }: { showLower: boolean }) {
    return <>{showLower && <StackedDialog key="lower" kind="Lower" close={close} />}
      <StackedDialog key="top" kind="Top" close={close} /></>;
  }
  const view = render(<Scene showLower />);
  const top = screen.getByRole('button', { name: 'Top last' });
  top.focus();
  view.rerender(<Scene showLower={false} />);
  expect(document.activeElement).toBe(top);
  expect(screen.getByTestId('Top backdrop').style.zIndex).toBe('100');
});

it("lets a replacement page focus its heading while the old ordinary dialog is removed", () => {
  function Destination({ready}:{ready:boolean}) {
    const ref = useRef<HTMLHeadingElement>(null);
    useLayoutEffect(() => { if(ready) ref.current?.focus(); }, [ready]);
    return <h2 tabIndex={-1} ref={ref}>Appearance settings</h2>;
  }
  function Scene({showDialog,ready}:{showDialog:boolean;ready:boolean}) {
    return <><button>Open preferences</button>{showDialog&&<Dialog/>}<Destination ready={ready}/></>;
  }
  const view=render(<Scene showDialog={false} ready={false}/>);
  const trigger=screen.getByRole("button",{name:"Open preferences"});
  trigger.focus();
  view.rerender(<Scene showDialog={true} ready={false}/>);
  expect(document.activeElement).toBe(screen.getByRole("button",{name:"First action"}));
  view.rerender(<Scene showDialog={false} ready={true}/>);
  expect(document.activeElement).toBe(screen.getByRole("heading",{name:"Appearance settings"}));
});

it("does not steal focus from a newer ordinary dialog when an older dialog is removed", () => {
  function PlainDialog({kind}:{kind:string}) {
    const ref=useRef<HTMLDivElement>(null);
    useDialogFocus(ref);
    return <div ref={ref} role="dialog" aria-label={kind} tabIndex={-1}><button>{kind} choice</button></div>;
  }
  function Scene({old,next}:{old:boolean;next:boolean}) {
    return <><button>Original trigger</button>{old&&<PlainDialog key="old" kind="Old preferences"/>}{next&&<PlainDialog key="next" kind="New appearance"/>}</>;
  }
  const view=render(<Scene old={false} next={false}/>);
  screen.getByRole("button",{name:"Original trigger"}).focus();
  view.rerender(<Scene old={true} next={false}/>);
  expect(document.activeElement).toBe(screen.getByRole("button",{name:"Old preferences choice"}));
  view.rerender(<Scene old={true} next={true}/>);
  const newest=screen.getByRole("button",{name:"New appearance choice"});
  expect(document.activeElement).toBe(newest);
  view.rerender(<Scene old={false} next={true}/>);
  expect(document.activeElement).toBe(newest);
});
