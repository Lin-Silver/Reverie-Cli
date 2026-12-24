// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider, type UiLanguage } from "./i18n";
import TokenStatistics from "./TokenStatistics";
import type { TokenFilters, TokenStatisticsData } from "./types";

const projectRoot = "C:/fixture/current-project";
const project = { id:"project-a", name:"Fixture project A", path:projectRoot };
const request = vi.fn();
function report(filters:TokenFilters) {
  const statistics:TokenStatisticsData = {
    filters,totals:{calls:0,input_tokens:0,uncached_input_tokens:0,cached_input_tokens:0,output_tokens:0,total_tokens:0,
      api_calls:0,mixed_calls:0,local_calls:0,historical_calls:0,unknown_cache_calls:0,unpriced_calls:0,costs:{}},
    models:[],daily:[],prices:{},options:{projects:[project],sessions:[],models:[]},
    timezone:"UTC",excluded_historical_calls:0,warnings:[],
  };
  return {type:"token.statistics",statistics};
}
afterEach(()=>{cleanup();request.mockReset();Reflect.deleteProperty(window,"reverie");});
it.each([
  ["en-US","Project","Only requests recorded for the current project are included. Other local projects are not included.","Current project (all matching records)","All projects"],
  ["zh-CN","统计项目","仅统计当前项目已记录的请求与预估费用，不包含本机其他项目。","当前项目（全部符合条件的记录）","所有项目"],
] as const)("describes the actual current-workspace ledger scope in %s without changing request ownership", async(language:UiLanguage,label,hint,defaultLabel,oldLabel)=>{
  request.mockImplementation(async(action,payload)=>{
    expect(action).toBe("getTokenStatistics");
    return report(payload.filters);
  });
  Object.defineProperty(window,"reverie",{configurable:true,value:{request}});
  render(<I18nProvider language={language}><TokenStatistics projectRoot={projectRoot}/></I18nProvider>);
  await screen.findByRole("option",{name:project.name});
  expect(screen.getByText(hint)).toBeTruthy();
  const picker=screen.getByRole("combobox",{name:label,description:hint}) as HTMLSelectElement;
  expect(picker.selectedOptions[0]?.textContent).toBe(defaultLabel);
  expect(screen.queryByRole("option",{name:oldLabel})).toBeNull();
  await act(async()=>{fireEvent.change(picker,{target:{value:project.id}})});
  expect(picker.value).toBe(project.id);
  expect(picker.selectedOptions[0]?.textContent).toBe(project.name);
  await act(async()=>{fireEvent.change(picker,{target:{value:""}})});
  expect(picker.value).toBe("");
  expect(picker.selectedOptions[0]?.textContent).toBe(defaultLabel);
  expect(request.mock.calls).toEqual([
    ["getTokenStatistics",{projectRoot,filters:{}}],
    ["getTokenStatistics",{projectRoot,filters:{project:project.id}}],
    ["getTokenStatistics",{projectRoot,filters:{}}],
  ]);
});
