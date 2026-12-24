// @vitest-environment jsdom
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { I18nProvider } from "./i18n";
import { MediaSettings } from "./MediaSettings";

afterEach(cleanup);

it.each([
  ["en-US", "Choose model", "Image connection", "Reload configuration"],
  ["zh-CN", "选择模型", "图片连接", "重新读取配置"],
] as const)("keeps the visible model name in the model-card accessible label in %s without changing read-only selection state", async (language, verb, panelName, reloadName) => {
  const settings=structuredClone(native.settings.settings);
  settings.media.diagnostics=[];
  settings.media.text_to_image.default_model="studio-v1";
  const source=native.images.imageModels.sources[0], template=source.models[0];
  const models=[
    { ...template, id:"studio-v1", display_name:"星河 Studio" },
    { ...template, id:"studio-v2", display_name:"星河 Studio" },
    { ...template, id:"literal-id", display_name:"literal-id" },
    { ...template, id:"legacy-id", display_name:"\t " },
  ];
  const request=vi.fn(async(action:string)=>{
    if(action==="listSettings") return {type:"settings",settings};
    if(action==="getImageModelSources") return {type:"image-models",imageModels:{
      active_source:"openai",active_model:{id:"studio-v1",display_name:"星河 Studio",source:"openai",supports_edit:false},
      sources:[{...source,selected_model_id:"studio-v1",models}],
    }};
    if(action==="getVideoModelSources") return {type:"video-models",videoModels:{active_source:"openai",active_model:null,sources:[]}};
    throw Error("Unexpected non-inventory action: "+action);
  });
  Object.defineProperty(window,"reverie",{configurable:true,value:{request}});
  render(<I18nProvider language={language}><MediaSettings projectRoot="C:/fixture"/></I18nProvider>);
  await waitFor(()=>expect(screen.getByRole<HTMLButtonElement>("button",{name:reloadName}).disabled).toBe(false));
  const panel=within(screen.getByRole("tabpanel",{name:panelName}));
  const active=panel.getByRole("button",{name:verb+" 星河 Studio (studio-v1)",pressed:true});
  expect(within(active).getByText("星河 Studio")).toBeTruthy();
  expect(within(active).getByText("studio-v1")).toBeTruthy();
  expect(panel.getByRole("button",{name:verb+" 星河 Studio (studio-v2)",pressed:false})).toBeTruthy();
  expect(panel.getByRole("button",{name:verb+" literal-id"})).toBeTruthy();
  expect(panel.getByRole("button",{name:verb+" legacy-id"})).toBeTruthy();
  expect(request.mock.calls.map(([action])=>action)).toEqual(["listSettings","getImageModelSources","getVideoModelSources"]);
});