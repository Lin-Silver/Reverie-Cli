import { describe, expect, it } from "vitest";
import { formatDesktopBuildProvenance } from "./desktop-build-provenance";

const sha = "a".repeat(40);
describe("already returned desktop build provenance", () => {
  it("shows the exact SHA and reported dirty build state, not a current runtime claim", () => {
    expect(formatDesktopBuildProvenance({source_sha:sha,source_dirty:true},"en-US")).toEqual({
      label:"Desktop build recorded source",
      source:sha,
      state:"Uncommitted changes recorded at build",
    });
  });
  it("keeps a clean report and a SHA-256 object name without asserting kernel identity", () => {
    const source = "B".repeat(64);
    expect(formatDesktopBuildProvenance({source_sha:source,source_dirty:false},"en-US")).toEqual({
      label:"Desktop build recorded source",
      source,
      state:"No uncommitted changes recorded at build",
    });
  });
  it.each([undefined,null,{},[],{source_sha:"bad",source_dirty:"false"},{source_sha:" "+sha,source_dirty:0}])("keeps missing or malformed provenance explicitly unknown", input => {
    expect(formatDesktopBuildProvenance(input,"en-US")).toEqual({
      label:"Desktop build recorded source",
      source:"Unknown",
      state:"Build-time source state unknown",
    });
  });
  it("preserves independently reported build state when source identity is absent", () => {
    expect(formatDesktopBuildProvenance({source_sha:null,source_dirty:true},"en-US").state).toBe("Uncommitted changes recorded at build");
    expect(formatDesktopBuildProvenance({source_sha:sha,source_dirty:null},"en-US")).toMatchObject({source:sha,state:"Build-time source state unknown"});
  });
  it("localizes the recorded identity and all three states without changing the SHA", () => {
    const dirty = formatDesktopBuildProvenance({source_sha:sha,source_dirty:true},"zh-CN");
    const clean = formatDesktopBuildProvenance({source_sha:sha,source_dirty:false},"zh-CN");
    const unknown = formatDesktopBuildProvenance({},"zh-CN");
    expect(dirty).toEqual({label:"界面构建记录的源码",source:sha,state:"构建时记录存在未提交修改"});
    expect(clean).toEqual({label:dirty.label,source:sha,state:"构建时记录无未提交修改"});
    expect(unknown).toEqual({label:dirty.label,source:"未知",state:"构建时源码状态未知"});
  });
});