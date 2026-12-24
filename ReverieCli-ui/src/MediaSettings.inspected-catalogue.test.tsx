// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";
afterEach(cleanup);
const warning = "媒体模型目录与当前连接不一致，请重新读取配置。";
const reads = ["listSettings", "getImageModelSources", "getVideoModelSources"];
const snapshot = native.images.imageModels;
const sample = snapshot.sources[0];
function catalogue(format: string, selected: string, id: string) {
  return { active_source:format, active_model:selected ? {source:format,id:selected,display_name:selected,supports_edit:false}:null,
    sources:[{...sample,id:format,selected_model_id:selected,models:[{...sample.models[0],id,display_name:id}]}]};
}
function fixture(kind: "default" | "format" | "empty-legacy" | "blank-source") {
  let reads = 0;
  const request = vi.fn(async (action: string) => {
    if (action === "listSettings") {reads++; const settings = structuredClone(native.settings.settings);
      settings.media.text_to_video.default_model = "video-stable"; return { type:"settings",settings };}
    if (action === "getVideoModelSources") return {type:"video-models",videoModels:catalogue("openai","video-stable","video-stable")};
    if (action === "getImageModelSources") {
      const imageModels = reads > 1 ? catalogue("openai","image-fixture","image-fixture") :
        kind === "blank-source" ? { ...catalogue("openai","image-fixture","image-fixture"),active_model:{source:"",id:"image-fixture",display_name:"image-fixture",supports_edit:false} } :
        kind === "empty-legacy" ? {active_source:"openai",active_model:null,sources:[]} :
        kind === "format" ? catalogue("agnes","image-fixture","wrong-source") : catalogue("openai","other-default","other-default");
      return { type:"image-models",imageModels };
    }
    throw Error("Unexpected synthetic action: " + action);
  });
  Object.defineProperty(window,"reverie",{configurable:true,value:{request}});
  render(<MediaSettings projectRoot="C:/fixture" />);
  return request;
}
const ready = async () => waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button",{ name:"重新读取配置" }).disabled).toBe(false));
it.each([["default","other-default"],["format","wrong-source"]] as const)("does not present a %s-mismatched catalogue as belonging to the settings it accompanies",async(kind,badId)=>{
  const request=fixture(kind);await ready();
  const image=within(screen.getByRole("tabpanel",{name:"图片连接"}));
  expect(image.getByText(warning)).toBeTruthy();
  expect(image.queryByRole("button",{name:"选择模型 "+badId})).toBeNull();
  expect(image.queryByText(/当前目录未返回模型条目/)).toBeNull();
  fireEvent.click(screen.getByRole("tab",{name:"视频连接"}));
  expect(within(screen.getByRole("tabpanel",{name:"视频连接"})).getByRole("button",{name:"选择模型 video-stable"})).toBeTruthy();
  expect(request.mock.calls.map(([name])=>name)).toEqual(reads);
  fireEvent.click(screen.getByRole("button",{name:"重新读取配置"}));await ready();
  fireEvent.click(screen.getByRole("tab",{name:"图片连接"}));
  expect(screen.queryByText(warning)).toBeNull();
  expect(screen.getByRole("button",{name:"选择模型 image-fixture"})).toBeTruthy();
  expect(request.mock.calls.map(([name])=>name)).toEqual([...reads,...reads]);
});
it("leaves a legacy empty catalogue without a positive competing selection visible as empty",async()=>{
  const request=fixture("empty-legacy");await ready();
  const image=within(screen.getByRole("tabpanel",{name:"图片连接"}));
  expect(image.queryByText(warning)).toBeNull();
  expect(image.getByText(/当前目录未返回模型条目/)).toBeTruthy();
  expect(request.mock.calls.map(([name])=>name)).toEqual(reads);
});

it("does not infer a competing source from a legacy active-model receipt with a blank source",async()=>{
  const request=fixture("blank-source");await ready();
  const image=within(screen.getByRole("tabpanel",{name:"图片连接"}));
  expect(image.queryByText(warning)).toBeNull();
  expect(image.getByRole("button",{name:"选择模型 image-fixture"})).toBeTruthy();
  expect(request.mock.calls.map(([name])=>name)).toEqual(reads);
});
