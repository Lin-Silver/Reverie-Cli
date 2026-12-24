import type { CoreResponse } from "./core-protocol";
import type { PluginCandidate, PluginRecord as NativePluginRecord } from "./generated/core-types";
import type { PluginRecord } from "./types";

type Equal<A, B> = (<T>() => T extends A ? 1 : 2) extends (<T>() => T extends B ? 1 : 2) ? true : false;
type Assert<T extends true> = T;
type ListRow = CoreResponse<"listPlugins">["plugins"]["records"][number];
type InspectRow = CoreResponse<"inspectPlugin">["record"];

export type ListUsesPublicRecord = Assert<Equal<ListRow, PluginRecord>>;
export type InspectUsesPublicRecord = Assert<Equal<InspectRow, PluginRecord>>;
export type NativeDescription = Assert<Equal<NativePluginRecord["description"], string | undefined>>;
export type ListDescription = Assert<Equal<ListRow["description"], string | undefined>>;
export type InspectDescription = Assert<Equal<InspectRow["description"], string | undefined>>;
export type OlderRowsAreValid = Assert<Omit<ListRow, "description"> extends ListRow ? true : false>;
export type NonstringIsNotADeclaredDescription = Assert<Equal<Omit<ListRow, "description"> & { description: number } extends ListRow ? true : false, false>>;
export type NullIsNotADeclaredDescription = Assert<Equal<Omit<InspectRow, "description"> & { description: null } extends InspectRow ? true : false, false>>;
export type CandidateDescriptionWasNotAdded = Assert<Equal<"description" extends keyof PluginCandidate ? true : false, false>>;
export type ActiveCandidateRemainsNullable = Assert<Equal<CoreResponse<"inspectPlugin">["active"], PluginCandidate | null>>;
