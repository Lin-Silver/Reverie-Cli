// @vitest-environment jsdom
import { cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { I18nProvider, type UiLanguage } from "./i18n";
import { RichAnswer } from "./RichAnswer";
import type { AnswerBlock } from "./answer-blocks";

afterEach(cleanup);
type Table = Extract<AnswerBlock, {type:"table"}>;
const block = (overrides:Partial<Table>):Table => ({type:"table",columns:["Item"],rows:[["Contents"]],...overrides});
const view=(props:Partial<Table>,language:UiLanguage="en-US")=><I18nProvider language={language}><RichAnswer block={block(props)}/></I18nProvider>;

it("uses the real caption when the optional heading is only whitespace",()=>{
  render(view({title:" \t\n ",caption:"Quarterly results"}));
  const region=screen.getByRole("region",{name:"Quarterly results"});
  expect(screen.queryByRole("heading")).toBeNull();
  const caption=within(region).getByText("Quarterly results");
  expect(caption.tagName).toBe("CAPTION");
  expect(region.getAttribute("aria-labelledby")).toBe(caption.id);
  expect(within(region).getByRole("cell",{name:"Contents"})).toBeTruthy();
});

it.each([["en-US","Table"],["zh-CN","表格"]] as const)("preserves a localized neutral scroll-region name when both optional labels are blank (%s)",(language,label)=>{
  const {container}=render(view({title:" \u00a0 ",caption:" \u3000\t"},language));
  const region=screen.getByRole("region",{name:label});
  expect(region.getAttribute("aria-labelledby")).toBeNull();
  expect(region.tabIndex).toBe(0);
  expect(container.querySelector("h3, caption")).toBeNull();
  expect(within(region).getByRole("columnheader",{name:"Item"}).getAttribute("scope")).toBe("col");
});

it("preserves the exact nonblank title and caption, with the title still taking precedence",()=>{
  const title="  Keep the\nheading  ",caption="  Keep the caption\n ";
  const {container}=render(view({title,caption}));
  // The accessible name can retain a single line break in jsdom.
  const region=screen.getByRole("region",{name:name=>name.replace(/\s+/g," ")==="Keep the heading"});
  expect(container.querySelector("h3")?.textContent).toBe(title);
  expect(container.querySelector("caption")?.textContent).toBe(caption);
  expect(region.getAttribute("aria-labelledby")).toBe(container.querySelector("h3")?.id);
});

it("does not manufacture a caption when the real title is present and the optional caption is blank",()=>{
  render(view({title:"A real title",caption:" \t "}));
  const region=screen.getByRole("region",{name:"A real title"});
  expect(within(region).getByRole("table").querySelector("caption")).toBeNull();
});

it("keeps a real empty-table description independent of the caption fallback",()=>{
  render(view({title:" \t",caption:"Empty result",columns:[],rows:[]}));
  const region=screen.getByRole("region",{name:"Empty result",description:"No data"});
  expect(region.getAttribute("aria-describedby")).toBe(within(region).getByText("No data").id);
  expect(within(region).queryAllByRole("row")).toHaveLength(0);
});