// @vitest-environment jsdom
import { cleanup, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
vi.mock("./execution-state", () => ({ ownerKey: vi.fn() }));
import { useSidebarOrganization } from "./sidebar-organization";

const KEY = "reverie.sidebar.v1";
const empty = { projects: [], sessions: [], order: {} };
afterEach(() => { cleanup(); localStorage.clear(); vi.restoreAllMocks(); });
function readFixture(raw: string | null) {
  if (raw !== null) localStorage.setItem(KEY, raw);
  const storageWrite = vi.spyOn(Storage.prototype, "setItem");
  const storageDelete = vi.spyOn(Storage.prototype, "removeItem");
  const {result} = renderHook(useSidebarOrganization);
  expect(storageWrite).not.toHaveBeenCalled();
  expect(storageDelete).not.toHaveBeenCalled();
  expect(localStorage.getItem(KEY)).toBe(raw);
  return result.current.value;
}

describe("saved ordinary sidebar layout", () => {
  it.each([["not present",null],["invalid JSON","{"],["null","null"],["array","[]"],["scalar","42"]])("opens a usable default sidebar for %s", (_, raw) => {
    const value = readFixture(raw);
    expect(value).toEqual(empty);
    expect(value.projects.includes("P")).toBe(false);
    expect(value.sessions.includes("S")).toBe(false);
  });
  it("preserves valid project pins, existing order and unknown legacy metadata when the session field is absent", () => {
    const value = readFixture(JSON.stringify({projects:["P2","P1"],order:{P1:["S2","S1"]},futureField:"preserved"}));
    expect(value).toEqual({projects:["P2","P1"],sessions:[],order:{P1:["S2","S1"]},futureField:"preserved"});
  });
  it("preserves valid session pins when project data is malformed", () => {
    const value = readFixture(JSON.stringify({projects:5,sessions:["P1:S2","P1:S1"],order:null}));
    expect(value).toEqual({projects:[],sessions:["P1:S2","P1:S1"],order:{}});
  });
  it("retains string entries and their order without keeping malformed entries", () => {
    const value = readFixture(JSON.stringify({projects:[null,"P2","P1"],sessions:["S2",{},false,"S1"],order:{P2:["S3",42,"S4"],P1:"invalid"}}));
    expect(value).toEqual({projects:["P2","P1"],sessions:["S2","S1"],order:{P2:["S3","S4"]}});
  });
  it("leaves an entirely valid record unchanged", () => {
    const valid = {projects:["P2","P1"],sessions:["S2","S1"],order:{P2:["S4","S3"],P1:[]}};
    expect(readFixture(JSON.stringify(valid))).toEqual(valid);
  });
});
