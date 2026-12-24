import { JSDOM } from "jsdom";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FOCUS_ELEMENT_FUNCTION, OBSERVE_FUNCTION, RESOLVE_ELEMENT_FUNCTION, VERIFY_FOCUSED_ELEMENT_FUNCTION, VERIFY_KEY_FUNCTION, VERIFY_OBSERVATION_FUNCTION } from "./browser-observation";

const doms: JSDOM[] = [];
function fixture(html = '<button>Save</button><input aria-label="Name"><input type="password" value="private">') {
  const dom = new JSDOM(html, { url: "https://fixture.test", runScripts: "outside-only", pretendToBeVisual: true }); doms.push(dom);
  const win = dom.window;
  Object.defineProperty(win.HTMLElement.prototype, "innerText", { get() { return this.textContent ?? ""; }, configurable: true });
  const rectangles = new Map<Element, { x: number; y: number; width: number; height: number }>();
  const rect = (node: Element, x = 10, y = 20, width = 120, height = 40) => {
    rectangles.set(node, { x, y, width, height });
    Object.defineProperties(node, { clientWidth: { value: width, configurable: true }, clientHeight: { value: height, configurable: true }, clientLeft: { value: 0, configurable: true }, clientTop: { value: 0, configurable: true } });
    (node as HTMLElement).style.visibility = "visible"; (node as HTMLElement).style.opacity = "1";
    node.getBoundingClientRect = () => ({ x, y, width, height, left: x, top: y, right: x + width, bottom: y + height, toJSON() { return {}; } });
  };
  rect(win.document.documentElement, 0, 0, 1024, 768); rect(win.document.body, 0, 0, 1024, 768);
  for (const [i, node] of Array.from(win.document.body.querySelectorAll("*")).entries()) rect(node, 10, 20 + i * 60);
  win.document.elementFromPoint = (x: number, y: number) => Array.from(rectangles).reverse().find(([node, r]) => node.isConnected && x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)?.[0] ?? null;
  const invalidated = vi.fn(); (win as unknown as Record<string, unknown>).notify = invalidated;
  const run = (script: string, args: unknown[] = [], receiver?: Element) => win.eval(`(${script})`).apply(receiver ?? win, args);
  const observe = (id = "observe-1") => run(OBSERVE_FUNCTION, [id, "notify"]) as { elements: { element_id: string; role: string; name: string; text: string; editable: boolean }[] };
  return { dom, win, rect, rectangles, run, observe, invalidated };
}
afterEach(() => { for (const dom of doms.splice(0)) dom.window.close(); });

describe("fixed isolated browser observation functions", () => {
  it("only resolves a reviewed, same-origin POST export control", () => {
    const { observe, run, win } = fixture('<form method="post" action="/export"><button>Export</button></form>');
    observe();
    const resolve = (origin: string, url: string) =>
      run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", "e0", "download_post", origin, false, url]);
    expect(resolve(win.location.origin, win.location.origin + "/export")).toBe(win.document.querySelector("button"));
    expect(resolve(win.location.origin, win.location.origin + "/wrong")).toBeNull();
    expect(resolve("https://outside.test", "https://outside.test/export")).toBeNull();
    win.document.querySelector("form")!.setAttribute("action", "/moved");
    expect(resolve(win.location.origin, win.location.origin + "/export")).toBeNull();
    expect(resolve(win.location.origin, win.location.origin + "/moved")).toBeNull();
  });

  it("never exposes form values and rejects a silent hidden-parameter replacement", () => {
    const { observe, run, win } = fixture('<form method="post" action="/export"><button>Export</button><input type="hidden" name="key" value="synthetic-private"></form>');
    const result = observe();
    expect(JSON.stringify(result)).not.toContain("synthetic-private");
    expect(result.elements[0]).toMatchObject({post_download_url: "https://fixture.test/export"});
    const hidden = win.document.querySelector("input")!;
    hidden.value = "changed-synthetic";
    expect(run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", "e0", "download_post", win.location.origin, false, win.location.origin + "/export"])).toBeNull();
  });

  it.each([
    '<form method="get" action="/export"><button>Export</button></form>',
    '<form method="post" action="//outside.test/export"><button>Export</button></form>',
    '<form method="post" target="_blank" action="/export"><button>Export</button></form>',
    '<base target="_blank"><form method="post" action="/export"><button>Export</button></form>',
    '<form method="post" action="/export"><button formaction="/elsewhere">Export</button></form>',
    '<form method="post" action="/export"><button type="button">Export</button></form>',
    '<form method="post" action="/export"><fieldset disabled><button>Export</button></fieldset></form>',
    '<form method="post" action="/export"><button>Export</button><input name="secret" type="password"></form>',
    '<form method="post" action="/export"><button>Export</button><input name="upload" type="file"></form>',
    '<form method="post" enctype="multipart/form-data" action="/export"><button>Export</button></form>',
    '<form method="post" action="/export?token=synthetic"><button>Export</button></form>',
  ])("rejects unreviewed or unsupported submission controls: %s", (html) => {
    const { observe, run, win } = fixture(html);
    const target = observe().elements.find(element => element.name === "Export")!;
    expect(target).toBeDefined();
    expect(run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", target.element_id, "download_post", win.location.origin, false, win.location.origin + "/export"])).toBeNull();
  });

  it("keeps Unicode scalar boundaries in clipped observation names, roles and text", () => {
    const prefix = "文".repeat(127);
    const text = "x".repeat(511);
    const role = "t".repeat(31);
    const { observe } = fixture(
      '<button role="' + role + '🌙" aria-label="' + prefix + '🌙">' + text + '🌙</button>' +
      '<button aria-label="' + prefix.slice(1) + '🌙!">' + text.slice(1) + '🌙!</button>'
    );
    const [clipped, exact] = observe().elements;
    expect(clipped).toMatchObject({ role, name: prefix, text });
    expect(exact).toMatchObject({ name: prefix.slice(1) + "🌙", text: text.slice(1) + "🌙" });
  });

  it("uses rendered file labels when aria text is empty or references are missing", () => {
    const { observe } = fixture(
      '<label for="upload">选择文件</label><input id="upload" type="file" aria-label="   " aria-labelledby="none missing">' +
      '<span id="a">项目</span><span id="b">目录</span>' +
      '<input type="file" webkitdirectory aria-labelledby=" a missing b ">'
    );
    const [file, folder] = observe().elements;
    expect(file).toMatchObject({ name: "选择文件", upload_directory: false });
    expect(folder).toMatchObject({ name: "项目 目录", upload_directory: true });
  });

  it("prefers available file label references in their given order, keeping the fallback and Unicode limit", () => {
    const prefix = "文".repeat(127);
    const { observe } = fixture(
      '<span id="first">本机附件</span><span id="second">待核对🌙</span><span id="empty">   </span>' +
      '<span id="long">' + prefix + '🌙</span>' +
      '<input type="file" aria-label="Choose a file" aria-labelledby="second missing first">' +
      '<input type="file" aria-label="Fallback" aria-labelledby="missing empty">' +
      '<input type="file" aria-label="Fallback without refs">' +
      '<input type="file" aria-label="Truncated fallback" aria-labelledby="long">'
    );
    expect(observe().elements).toMatchObject([
      { name: "待核对🌙 本机附件", role: "button", editable: false, upload_directory: false },
      { name: "Fallback", upload_directory: false },
      { name: "Fallback without refs", upload_directory: false },
      { name: prefix, upload_directory: false },
    ]);
  });

  it("requires matching file or directory scope and origin", () => {
    const { observe, run, win } = fixture('<input type="file" webkitdirectory><input type="file">');
    observe();
    const resolve = (id: string, directory: boolean, origin = win.location.origin) =>
      run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", id, "upload", origin, directory]);
    expect(resolve("e0", true)).toBe(win.document.querySelector("input"));
    expect(resolve("e0", false)).toBeNull();
    expect(resolve("e1", true)).toBeNull();
    expect(resolve("e1", false)).toBe(win.document.querySelectorAll("input")[1]);
    expect(resolve("e0", true, "https://other.test")).toBeNull();
  });

  it("returns visible actionable nodes and never publishes password values", () => {
    const { observe, run } = fixture(); const result = observe("o".repeat(256));
    expect(result.elements.map(e => e.role)).toEqual(["button", "textbox", "textbox"]);
    expect(result.elements[2].text).toBe(""); expect(result.elements[0].element_id).toBe("e0");
    expect(run(VERIFY_OBSERVATION_FUNCTION, ["o".repeat(256)])).toBe(true);
    expect(run(RESOLVE_ELEMENT_FUNCTION, ["different", "e0"])).toBeNull();
  });

  it("refuses hidden, clipped and occluded targets instead of relying on stale rectangles", () => {
    const { win, rect, observe, run } = fixture('<div aria-hidden="true"><button>Hidden</button></div><button>Visible</button>');
    const buttons = win.document.querySelectorAll("button"); rect(buttons[1], 10, 200);
    const result = observe(); expect(result.elements.map(e => e.name)).toEqual(["Visible"]);
    rect(buttons[1], 600, 200); expect(run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", result.elements[0].element_id])).toBeNull();
    rect(buttons[1], 1100, 200); expect(observe("next").elements).toHaveLength(0);
  });

  it("invalidates DOM changes and observes mutations inside open shadow roots", async () => {
    const { win, rect, observe, run, invalidated } = fixture('<div id="host"></div>');
    const host = win.document.getElementById("host")!; rect(host, 10, 20, 160, 60);
    const shadow = host.attachShadow({ mode: "open" }); shadow.innerHTML = "<button>Shadow save</button>";
    const button = shadow.querySelector("button")!; rect(button, 20, 30, 120, 40);
    (shadow as ShadowRoot & { elementFromPoint(x: number, y: number): Element }).elementFromPoint = () => button;
    win.document.elementFromPoint = () => host;
    const result = observe(); expect(result.elements[0].name).toBe("Shadow save");
    expect(run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", "e0"])).toBe(button);
    button.textContent = "Replaced"; await Promise.resolve();
    expect(run(VERIFY_OBSERVATION_FUNCTION, ["observe-1"])).toBe(false);
    expect(invalidated).toHaveBeenCalledOnce();
  });

  it("observes native plain-text and empty-attribute editors without mistaking read-only regions for editors", () => {
    const { win, observe, run } = fixture(
      '<div contenteditable="plaintext-only" aria-label="Plain notes">草稿</div>' +
      '<div contenteditable aria-label="Quick note">Quick draft</div>' +
      '<div contenteditable="TRUE" aria-label="Rich notes">Rich draft</div>' +
      '<div contenteditable="false" aria-label="Read-only notes">Final</div>'
    );
    const editors = Array.from(win.document.querySelectorAll("div"));
    // JSDOM lacks editing-host reflection; Chromium supplies this in the native fixture.
    editors.forEach((node, index) => Object.defineProperty(node, "isContentEditable", { value: index < 3 }));
    const state = observe();
    expect(state.elements).toHaveLength(3);
    expect(state.elements).toEqual([
      expect.objectContaining({ role:"textbox", name:"Plain notes", text:"草稿", editable:true }),
      expect.objectContaining({ role:"textbox", name:"Quick note", text:"Quick draft", editable:true }),
      expect.objectContaining({ role:"textbox", name:"Rich notes", text:"Rich draft", editable:true }),
    ]);
    expect(run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", state.elements[0].element_id, "type"])).toBe(editors[0]);
    editors[0].dispatchEvent(new win.Event("input", { bubbles:true }));
    expect(run(VERIFY_OBSERVATION_FUNCTION, ["observe-1"])).toBe(false);
    expect(run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", state.elements[0].element_id, "type"])).toBeNull();
  });

  it("keeps a resolved node anchored across its own focus event and rejects changed input", () => {
    const { win, observe, run } = fixture('<input aria-label="Name" value="old">');
    observe(); const node = run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", "e0"]) as Element;
    expect(run(FOCUS_ELEMENT_FUNCTION, [true], node)).toBe(true);
    expect(run(VERIFY_OBSERVATION_FUNCTION, ["observe-1"])).toBe(false);
    expect(run(VERIFY_FOCUSED_ELEMENT_FUNCTION, ["e0"], node)).toBe(true);
    (win.document.querySelector("input") as HTMLInputElement).value = "changed";
    expect(run(VERIFY_FOCUSED_ELEMENT_FUNCTION, ["e0"], node)).toBe(false);
  });

  it("does not advertise a parent control when its entire hit area is a child frame", () => {
    const { win, rect, observe } = fixture('<div role="button" aria-label="Container"><iframe title="Other site"></iframe></div>');
    rect(win.document.querySelector("iframe")!, 10, 20);
    const elements = observe().elements;
    expect(elements.some(item => item.name === "Container")).toBe(false);
    expect(elements.some(item => item.name === "Other site")).toBe(true);
  });

  it("rejects the old hit when a nested frame slides over it without changing the parent geometry", () => {
    const { win, observe, run } = fixture('<div role="button" aria-label="Container"><iframe title="Other site"></iframe></div>');
    const parent = win.document.querySelector("div")!;
    const frame = win.document.querySelector("iframe")!;
    const target = observe().elements.find(item => item.name === "Container")!;
    expect(run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", target.element_id, "click"])).toBe(parent);
    // No MutationObserver callback: model a compositor-only move of the child.
    frame.getBoundingClientRect = parent.getBoundingClientRect;
    win.document.elementFromPoint = () => frame;
    expect(run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", target.element_id, "click"])).toBeNull();
  });

  it("keeps ordinary child content clickable without routing through an embedded document", () => {
    const { win, rect, observe, run } = fixture('<button aria-label="Parent"><span>Label</span></button>');
    rect(win.document.querySelector("span")!, 10, 20);
    const target = observe().elements.find(item => item.name === "Parent")!;
    expect(run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", target.element_id, "click"])).toBe(win.document.querySelector("button"));
  });

  it("rejects disabled, file upload and iframe actions explicitly", () => {
    const { win, observe, run } = fixture('<button disabled>Disabled</button><input type="file" aria-label="Upload"><iframe title="External frame"></iframe>');
    const result = observe();
    for (const element of result.elements) expect(run(RESOLVE_ELEMENT_FUNCTION, ["observe-1", element.element_id])).toBeNull();
    const file = win.document.querySelector("input")!; file.focus(); observe("file-focused");
    expect(run(VERIFY_KEY_FUNCTION, ["file-focused"])).toBe(false);
    const frame = win.document.querySelector("iframe")!; frame.focus(); observe("frame-focused");
    expect(run(VERIFY_KEY_FUNCTION, ["frame-focused"])).toBe(false);
  });
});
