// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { SkillReader } from "./SkillReader";
import { I18nProvider, type UiLanguage } from "./i18n";
import type { SkillRecord } from "./types";

const skill:SkillRecord={key:"fixture-skill",name:"fixture-skill",description:"Fixture",summary:"Fixture",path:"C:/synthetic/SKILL.md",scope:"Plugin",root:"C:/synthetic",plugin_id:"fixture-plugin",allow_implicit_invocation:false,pinned:false,shadowed:false};
const owner={projectRoot:"C:/synthetic-project",sessionId:"fixture-session"};
const close=()=>{};
const view=(language:UiLanguage)=><I18nProvider language={language}><SkillReader skill={skill} owner={owner} close={close}/></I18nProvider>;
const page=(body:string,offset=0,total=Array.from(body).length,next:number|null=null)=>({type:"skill.lookup",data:{...skill,operation:"inspect",content_hash:"a".repeat(64),body,body_offset:offset,total_body_chars:total,complete:next===null,next_body_offset:next}});
afterEach(()=>{cleanup();vi.unstubAllGlobals();});

it("preserves the loaded body and keyboard focus through a locale change without re-reading",async()=>{
  const request=vi.fn().mockResolvedValueOnce(page("甲😀",0,4,2)).mockResolvedValueOnce(page("乙丁",2,4));
  vi.stubGlobal("reverie",{request});
  const mounted=render(view("zh-CN"));
  await screen.findByText("甲😀");
  fireEvent.click(screen.getByRole("button",{name:"继续读取"}));
  const body=await screen.findByText("甲😀乙丁");
  body.focus();
  expect(request).toHaveBeenCalledTimes(2);
  mounted.rerender(view("en-US"));
  expect(request).toHaveBeenCalledTimes(2);
  expect(screen.getByRole("dialog",{name:"Skill body · fixture-skill"})).toBeTruthy();
  expect(screen.getByText("甲😀乙丁")).toBe(body);
  expect(document.activeElement).toBe(body);
  expect(screen.getByRole("status").textContent).toContain("Complete body loaded");
  expect(screen.queryByRole("button",{name:"Read more"})).toBeNull();
});

it("retains an in-flight read and uses the current locale for local response validation",async()=>{
  let finish!:(value:unknown)=>void;
  const request=vi.fn(()=>new Promise<unknown>(resolve=>{finish=resolve;}));
  vi.stubGlobal("reverie",{request});
  const mounted=render(view("zh-CN"));
  await waitFor(()=>expect(request).toHaveBeenCalledTimes(1));
  mounted.rerender(view("en-US"));
  expect(request).toHaveBeenCalledTimes(1);
  expect(screen.getByRole("status").textContent).toContain("Reading skill body");
  await act(async()=>finish({type:"skill.lookup",data:{body:null}}));
  expect(screen.getByRole("alert").textContent).toBe("Invalid skill-body response. Read it again.");
  expect(request).toHaveBeenCalledTimes(1);
  mounted.rerender(view("zh-CN"));
  expect(screen.getByRole("alert").textContent).toBe("技能正文返回格式无效。请重新读取。");
  expect(request).toHaveBeenCalledTimes(1);
});

it("preserves a native read error verbatim across locale changes and permits explicit retry",async()=>{
  const request=vi.fn().mockRejectedValueOnce(Error("Fixture read denied")).mockResolvedValueOnce(page("恢复文本"));
  vi.stubGlobal("reverie",{request});
  const mounted=render(view("zh-CN"));
  expect((await screen.findByRole("alert")).textContent).toBe("Fixture read denied");
  mounted.rerender(view("en-US"));
  expect(request).toHaveBeenCalledTimes(1);
  expect(screen.getByRole("alert").textContent).toBe("Fixture read denied");
  fireEvent.click(screen.getByRole("button",{name:"Read again"}));
  await screen.findByText("恢复文本");
  expect(request).toHaveBeenCalledTimes(2);
  expect(screen.queryByRole("alert")).toBeNull();
});
