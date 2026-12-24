// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { ConversationDisplay } from "./ConversationDisplay";
import { I18nProvider } from "./i18n";
import { DEFAULT_UI_PREFERENCES, type UiPreferences } from "./preferences";

afterEach(cleanup);

const all={...DEFAULT_UI_PREFERENCES,showReasoning:true,showToolCalls:true,showToolResults:true,showLiveActivity:true};
const reasoning={...all,showToolCalls:false,showToolResults:false,showLiveActivity:false};
const reply={...reasoning,showReasoning:false};
const custom={...reply,showLiveActivity:true};
const wrap=(preferences:UiPreferences, update:()=>void)=><I18nProvider language="en-US"><ConversationDisplay preferences={preferences} update={update}/></I18nProvider>;

it.each([
  ["All content",all],["Reasoning and replies",reasoning],["Replies only",reply],["Custom display",custom],
] as const)("exposes the visible %s preset before opening the menu", (preset,preferences) => {
  const update=vi.fn();render(wrap(preferences,update));
  const trigger=screen.getByRole("button",{name:"Conversation display",description:preset});
  expect(trigger.textContent).toBe(preset);
  expect(trigger.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(update).not.toHaveBeenCalled();
});

it("retains one description target as preferences update, without writing a preference",()=>{
  const update=vi.fn();const view=render(wrap(all,update));
  const trigger=screen.getByRole("button",{name:"Conversation display",description:"All content"});
  const id=trigger.getAttribute("aria-describedby")!;
  const label=document.getElementById(id);
  view.rerender(wrap(reply,update));
  expect(screen.getByRole("button",{name:"Conversation display",description:"Replies only"})).toBe(trigger);
  expect(document.getElementById(id)).toBe(label);
  expect(trigger.contains(label)).toBe(true);
  expect(update).not.toHaveBeenCalled();
});

it("never resolves the active preset description against another conversation control",()=>{
  const update=vi.fn();
  render(<I18nProvider language="en-US">
    <ConversationDisplay preferences={all} update={update}/>
    <ConversationDisplay preferences={reply} update={update}/>
  </I18nProvider>);
  const items=["All content","Replies only"].map(description=>screen.getByRole("button",{name:"Conversation display",description}));
  const parts=items.map(item=>item.getAttribute("aria-describedby"));
  expect(new Set(parts).size).toBe(2);
  items.forEach((item,i)=>expect(item.contains(document.getElementById(parts[i]!))).toBe(true));
  expect(update).not.toHaveBeenCalled();
});