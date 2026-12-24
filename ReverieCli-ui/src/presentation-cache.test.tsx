/** @vitest-environment jsdom */
import { StrictMode, useEffect, useState } from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { normalizeSidebarCollapsed, SIDEBAR_COLLAPSED_STORAGE_KEY } from "./layout";
import { applyTheme, normalizeTheme, THEME_STORAGE_KEY, type ThemePreference } from "./theme";
import { readPresentationCache, usePresentationCacheMirror } from "./presentation-cache";

// Only display state: no desktop bridge, project/session storage or provider.
function Display({systemDark = false}: {systemDark?: boolean}) {
  const [theme,setTheme] = useState<ThemePreference>(()=>normalizeTheme(readPresentationCache(THEME_STORAGE_KEY)));
  const [fold,setFold] = useState(()=>normalizeSidebarCollapsed(readPresentationCache(SIDEBAR_COLLAPSED_STORAGE_KEY)));
  useEffect(()=>{applyTheme(theme,systemDark);},[theme,systemDark]);
  usePresentationCacheMirror(THEME_STORAGE_KEY,theme);
  usePresentationCacheMirror(SIDEBAR_COLLAPSED_STORAGE_KEY,String(fold));
  return <><button aria-label="Dark" aria-pressed={theme==="dark"} onClick={()=>setTheme("dark")}>Dark</button>
    <button aria-label="Collapse" aria-pressed={fold} onClick={()=>setFold(v=>!v)}>Collapse</button></>;
}
const startTheme=(systemDark:boolean)=>applyTheme(normalizeTheme(readPresentationCache(THEME_STORAGE_KEY)),systemDark);
function mockCache(seed: Record<string,string>={}) {
  const data=new Map(Object.entries(seed));
  const getItem=vi.fn((key:string)=>data.get(key)??null);
  const setItem=vi.fn((key:string,value:string)=>{data.set(key,value);});
  vi.spyOn(window,"localStorage","get").mockReturnValue({getItem,setItem} as unknown as Storage);
  return {data,getItem,setItem};
}
afterEach(()=>{cleanup();vi.restoreAllMocks();delete document.documentElement.dataset.theme;document.documentElement.style.colorScheme="";});

it("keeps the pre-root theme readable using system appearance when the Storage getter itself is refused",()=>{
  vi.spyOn(window,"localStorage","get").mockImplementation(()=>{throw new DOMException("denied","SecurityError");});
  expect(startTheme(true)).toBe("dark");expect(startTheme(false)).toBe("light");
  render(<Display/>);
  fireEvent.click(screen.getByRole("button",{name:"Dark"}));
  fireEvent.click(screen.getByRole("button",{name:"Collapse"}));
  expect(document.documentElement.dataset.theme).toBe("dark");
  expect(screen.getByRole("button",{name:"Collapse",pressed:true})).toBeTruthy();
});

it("does not overwrite an unread preference with the fallback on mount, StrictMode replay or system color changes",()=>{
  const cache=mockCache({[THEME_STORAGE_KEY]:"light",[SIDEBAR_COLLAPSED_STORAGE_KEY]:"true"});
  cache.getItem.mockImplementation(()=>{throw new Error("reads refused");});
  const tree=(dark:boolean)=><StrictMode><Display systemDark={dark}/></StrictMode>;
  const {rerender}=render(tree(false));rerender(tree(true));
  expect(document.documentElement.dataset.theme).toBe("dark");
  expect(screen.getByRole("button",{name:"Collapse",pressed:false})).toBeTruthy();
  expect(cache.setItem).not.toHaveBeenCalled();
  expect([...cache.data.values()]).toEqual(["light","true"]);
});

it("keeps theme and sidebar interactive following a write quota failure, without retries on unrelated renders",()=>{
  const cache=mockCache();
  cache.setItem.mockImplementation(()=>{throw new DOMException("cache full","QuotaExceededError");});
  const {rerender}=render(<Display/>);
  fireEvent.click(screen.getByRole("button",{name:"Dark"}));fireEvent.click(screen.getByRole("button",{name:"Collapse"}));
  expect(screen.getByRole("button",{name:"Dark",pressed:true})).toBeTruthy();
  expect(screen.getByRole("button",{name:"Collapse",pressed:true})).toBeTruthy();
  rerender(<Display systemDark/>);
  expect(cache.data.size).toBe(0);
  expect(cache.setItem.mock.calls).toEqual([[THEME_STORAGE_KEY,"dark"],[SIDEBAR_COLLAPSED_STORAGE_KEY,"true"]]);
  cache.setItem.mockImplementation((k,v)=>{cache.data.set(k,v);});
  fireEvent.click(screen.getByRole("button",{name:"Collapse"}));
  expect(cache.data.get(SIDEBAR_COLLAPSED_STORAGE_KEY)).toBe("false");
});

it("keeps healthy saved display values and updates only the changed key",()=>{
  const cache=mockCache({[THEME_STORAGE_KEY]:"light",[SIDEBAR_COLLAPSED_STORAGE_KEY]:"true",other:"untouched"});
  expect(startTheme(true)).toBe("light");render(<Display systemDark/>);
  expect(screen.getByRole("button",{name:"Collapse",pressed:true})).toBeTruthy();
  expect(document.documentElement.dataset.theme).toBe("light");expect(cache.setItem).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button",{name:"Collapse"}));fireEvent.click(screen.getByRole("button",{name:"Dark"}));
  expect(cache.setItem.mock.calls).toEqual([[SIDEBAR_COLLAPSED_STORAGE_KEY,"false"],[THEME_STORAGE_KEY,"dark"]]);
  expect(cache.data.get("other")).toBe("untouched");
});
