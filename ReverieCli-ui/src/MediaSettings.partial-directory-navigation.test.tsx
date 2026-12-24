// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import native from "./fixtures/native-c06-media-settings.json";
import { MediaSettings } from "./MediaSettings";
afterEach(cleanup);
const reads = ["listSettings","getImageModelSources","getVideoModelSources"];
function deferred() {let finish!: () => void; const pending = new Promise<void>(resolve => { finish=resolve; }); return {pending,finish};}
function setup(delayReloadSettings=false) {
  const settingsGate=deferred(),imageGate=deferred();let generation=0;
  const settings=structuredClone(native.settings.settings);settings.media.text_to_video.default_model="video-data";
  const images=native.images.imageModels, source=images.sources[0];
  const video={...images,active_model:{...images.active_model,id:"video-data",source:"openai",display_name:"Video data",supports_edit:false},
    sources:[{...source,selected_model_id:"video-data", models:[{...source.models[0],id:"video-data",display_name:"Video data"}]}]};
  const api=vi.fn(async (action:string) => {
    if(action==="listSettings"){generation++;if(delayReloadSettings && generation===2)await settingsGate.pending;return {type:"settings",settings};}
    if(action==="getImageModelSources"){if(generation===(delayReloadSettings?2:1))await imageGate.pending;return structuredClone(native.images);}
    if(action==="getVideoModelSources")return {type:"video-models",videoModels:structuredClone(video)};
    throw Error("Unexpected synthetic action: "+action);
  });
  Object.defineProperty(window,"reverie",{configurable:true,value:{request:api}});
  render(<MediaSettings projectRoot="C:/fixture" />);
  return {api,settingsGate,imageGate};
}
const tab=(name:string)=>screen.getByRole<HTMLButtonElement>("tab",{name});
const reload=()=>screen.getByRole<HTMLButtonElement>("button",{name:"重新读取配置"});
const actions=(api:ReturnType<typeof setup>["api"])=>api.mock.calls.map(([action])=>action);
async function settled(gate:ReturnType<typeof deferred>) {await act(async()=>{gate.finish();await gate.pending;});}
it("can use the keyboard to read a returned video directory while image is pending, without enabling a mutation or fetch",async()=>{
  const {api,imageGate}=setup();
  await screen.findByText("Video data"); // DOM is loaded, independent of which tab is active.
  try {
    expect(tab("视频连接").disabled).toBe(false);
    tab("图片连接").focus();fireEvent.keyDown(tab("图片连接"),{key:"ArrowRight"});
    expect(document.activeElement).toBe(tab("视频连接"));
    const video=within(screen.getByRole("tabpanel",{name:"视频连接"}));
    const model=video.getByRole<HTMLButtonElement>("button",{name:"选择模型 Video data (video-data)"});
    expect(model.disabled).toBe(true);
    expect(video.getByRole<HTMLButtonElement>("button",{name:"刷新目录"}).disabled).toBe(true);
    expect(video.getByRole("button",{name:"保存连接"}).matches(":disabled")).toBe(true);
    expect(reload().disabled).toBe(true);
    fireEvent.click(model);fireEvent.click(video.getByRole("button",{name:"刷新目录"}));
    expect(actions(api)).toEqual(reads);
    await settled(imageGate);
    await waitFor(()=>expect(model.disabled).toBe(false));
    expect(tab("视频连接").getAttribute("aria-selected")).toBe("true");
    expect(actions(api)).toEqual(reads);
  } finally {await settled(imageGate);}
});
it("keeps old tabs locked until new settings arrive, then permits a pointer-only view switch while the slow sibling reads",async()=>{
  const {api,imageGate,settingsGate}=setup(true);
  await waitFor(()=>expect(reload().disabled).toBe(false));
  fireEvent.click(reload());
  try {
    await waitFor(()=>expect(actions(api)).toEqual([...reads,"listSettings"]));
    expect(tab("视频连接").disabled).toBe(true);
    fireEvent.click(tab("视频连接"));expect(tab("图片连接").getAttribute("aria-selected")).toBe("true");
    await settled(settingsGate);
    await screen.findByText("Video data");
    expect(tab("视频连接").disabled).toBe(false);fireEvent.click(tab("视频连接"));
    expect(screen.getByRole("tabpanel",{name:"视频连接"})).toBeTruthy();
    expect(actions(api)).toEqual([...reads,...reads]);expect(reload().disabled).toBe(true);
  } finally {await settled(settingsGate);await settled(imageGate);}
});
