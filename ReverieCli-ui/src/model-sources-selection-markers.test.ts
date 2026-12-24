import { describe, expect, it } from "vitest";
import { isSelectedModel, isUnambiguousCatalogSelection as marksCatalogSelection, modelReasoningForPicker } from "./model-sources";
import type { ModelRecord, ModelSource, ReasoningCapability } from "./types";

const none: ReasoningCapability = {control:"none",options:[],value:""};
const selectedReasoning: ReasoningCapability = {control:"effort",options:[{id:"high",label:"High"}],value:"high"};
function row(id: string, profile?: string): ModelRecord {
  return {id, display_name:profile ?? id, ...(profile===undefined?{}:{profile_id:profile}),
    description:"Synthetic catalogue row", vision:false, tool_calling:true, thinking:false, reasoning:none};
}
function catalogue(rows: ModelRecord[], selectedId="shared", profile?: string | null): ModelSource {
  return {id:"standard",display_name:"Manual Fixture",active:true,models:rows,
    selected_model_id:selectedId,selected_profile_id:profile,selected_reasoning:selectedReasoning};
}
const markers=(rows:ModelRecord[], selectedId="shared",profile?:string | null) =>
  rows.map(model=>marksCatalogSelection(catalogue(rows,selectedId,profile),model));

describe("catalogue selected marker ambiguity",()=>{
  it("does not paint any selected marker when old wire data identifies only an ambiguous raw ID",()=>{
    expect(markers([row("shared","first"),row("shared","second")],"shared",null)).toEqual([false,false]);
  });
  it("paints exactly the explicitly selected profile rather than a same-ID neighbor",()=>{
    expect(markers([row("shared","first"),row("shared","second")],"shared","second")).toEqual([false,true]);
  });
  it("does not paint two selected markers for a duplicated declared identity",()=>{
    expect(markers([row("shared","one"),row("shared","one")],"shared","one")).toEqual([false,false]);
  });
  it("preserves the check for a uniquely matching legacy row without profile metadata",()=>{
    expect(markers([row("shared"),row("other")])).toEqual([true,false]);
  });
  it("does not treat the empty unselected sentry as a selected row",()=>{
    expect(markers([row(""),row("other")],"")).toEqual([false,false]);
  });
  it("does not guess another profile when the explicit profile is absent",()=>{
    expect(markers([row("shared","first"),row("other","missing")],"shared","missing")).toEqual([false,false]);
  });
  it("keeps the existing identity and reasoning lookup untouched for runtime callers",()=>{
    const a=row("shared","first"), b=row("shared","second"), source=catalogue([a,b],"shared",null);
    expect(isSelectedModel(source,a)).toBe(true);
    expect(isSelectedModel(source,b)).toBe(true);
    expect(modelReasoningForPicker(source,a)).toBe(selectedReasoning);
    expect(modelReasoningForPicker(source,b)).toBe(selectedReasoning);
  });
});

