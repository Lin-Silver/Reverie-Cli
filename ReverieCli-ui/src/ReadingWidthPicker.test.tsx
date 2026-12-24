/** @vitest-environment jsdom */
import { useState } from "react";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import type { MessageWidthPreference } from "./preferences";
import { ReadingWidthPicker } from "./ReadingWidthPicker";

const options = [{id:"focused",label:"聚焦"},{id:"balanced",label:"平衡"},{id:"wide",label:"宽屏"}] as const;
function Harness({change,language="en-US"}: {change: (v: MessageWidthPreference) => void; language?: "zh-CN" | "en-US"}) {
  const [value,setValue] = useState<MessageWidthPreference>("balanced");
  return <I18nProvider language={language}><button>Before</button>
    <ReadingWidthPicker options={options} value={value} onChange={v=>{change(v);setValue(v);}} />
    <button>After</button></I18nProvider>;
}
afterEach(cleanup);

it.each([["en-US","Response width","Balanced"],["zh-CN","回答宽度","平衡"]] as const)(
  "names the width group and exposes the current selection in %s", (language,name,current) => {
    const cb=vi.fn();render(<Harness change={cb} language={language}/>);
    const group=within(screen.getByRole("radiogroup",{name}));
    expect(group.getByRole("radio",{checked:true,name:current}).tabIndex).toBe(0);
    expect(group.getAllByRole("radio",{checked:false}).map(r=>r.tabIndex)).toEqual([-1,-1]);
    expect(cb).not.toHaveBeenCalled();
  });

it("uses one tab stop, wraps arrow choices and restores tab order in both directions", async()=>{
  const cb=vi.fn(),user=userEvent.setup();render(<Harness change={cb}/>);
  await user.tab();await user.tab();
  expect(document.activeElement).toBe(screen.getByRole("radio",{name:"Balanced"}));
  await user.keyboard("{ArrowRight}{ArrowDown}{ArrowLeft}{ArrowUp}");
  expect(cb.mock.calls).toEqual([["wide"],["focused"],["wide"],["balanced"]]);
  expect(document.activeElement).toBe(screen.getByRole("radio",{checked:true,name:"Balanced"}));
  await user.tab();expect(document.activeElement).toBe(screen.getByRole("button",{name:"After"}));
  await user.tab({shift:true});expect(document.activeElement).toBe(screen.getByRole("radio",{checked:true}));
  await user.tab({shift:true});expect(document.activeElement).toBe(screen.getByRole("button",{name:"Before"}));
});

it("supports Home and End without writing on a boundary or a held movement",async()=>{
  const cb=vi.fn(),user=userEvent.setup();render(<Harness change={cb}/>);
  screen.getByRole("radio",{name:"Balanced"}).focus();
  await user.keyboard("{End}{End}{Home}{Home}");
  expect(cb.mock.calls).toEqual([["wide"],["focused"]]);
  const item=screen.getByRole("radio",{name:"Focused",checked:true});
  expect(document.activeElement).toBe(item);
  expect(fireEvent.keyDown(item,{key:"ArrowRight",repeat:true})).toBe(false);
  expect(cb).toHaveBeenCalledTimes(2);
});

it("passes modified or IME keys through without writing or moving focus",()=>{
  const cb=vi.fn();render(<Harness change={cb}/>);
  const item=screen.getByRole("radio",{name:"Balanced"});item.focus();
  for (const flags of [{ctrlKey:true},{metaKey:true},{altKey:true},{shiftKey:true},{isComposing:true},{keyCode:229}]) {
    expect(fireEvent.keyDown(item,{key:"ArrowRight",...flags})).toBe(true);
  }
  expect(cb).not.toHaveBeenCalled();expect(document.activeElement).toBe(item);
});

it("keeps explicit Space, Enter and pointer selection available",async()=>{
  const cb=vi.fn(),user=userEvent.setup();render(<Harness change={cb}/>);
  const focused=screen.getByRole("radio",{name:"Focused"});focused.focus();
  await user.keyboard(" ");await user.keyboard("{Enter}");await user.click(screen.getByRole("radio",{name:"Wide"}));
  expect(cb.mock.calls).toEqual([["focused"],["focused"],["wide"]]);
  expect(screen.getByRole("radio",{checked:true}).textContent).toBe("Wide");
});

it("does not manufacture a selection when the caller withholds an acknowledgement", async()=>{
  const cb=vi.fn(),user=userEvent.setup();
  const view=(value:MessageWidthPreference)=><I18nProvider language="en-US"><ReadingWidthPicker options={options} value={value} onChange={cb}/></I18nProvider>;
  const {rerender}=render(view("balanced"));screen.getByRole("radio",{name:"Balanced"}).focus();
  await user.keyboard("{ArrowRight}");
  expect(cb.mock.calls).toEqual([["wide"]]);
  expect(screen.getByRole("radio",{checked:true}).textContent).toBe("Balanced");
  rerender(view("wide"));
  expect(screen.getByRole("radio",{checked:true})).toBe(document.activeElement);
  expect(cb).toHaveBeenCalledTimes(1);
});
