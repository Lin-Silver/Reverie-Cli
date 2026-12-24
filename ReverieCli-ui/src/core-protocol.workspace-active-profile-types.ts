import type { CoreResponse } from "./core-protocol";

type Equal<A, B> = (<T>() => T extends A ? 1 : 2) extends (<T>() => T extends B ? 1 : 2) ? true : false;
type Assert<T extends true> = T;
type WorkspaceModel = NonNullable<CoreResponse<"getState">["state"]["workspace"]["active_model"]>;
type CatalogModel = NonNullable<CoreResponse<"getModelSources">["models"]["active_model"]>;
type OldModel = { id: string; display_name: string; provider: string };

export type WorkspaceProfileWireType = Assert<Equal<WorkspaceModel["profile_id"], string | null | undefined>>;
export type ModelsProfileWireType = Assert<Equal<CatalogModel["profile_id"], string | null | undefined>>;
export type NativeNonProfileWorkspace = Assert<OldModel & { profile_id: null } extends WorkspaceModel ? true : false>;
export type NativeNonProfileCatalog = Assert<OldModel & { profile_id: null } extends CatalogModel ? true : false>;
export type NativeProfileWorkspace = Assert<OldModel & { profile_id: string } extends WorkspaceModel ? true : false>;
export type LegacyWorkspace = Assert<OldModel extends WorkspaceModel ? true : false>;
export type LegacyCatalog = Assert<OldModel extends CatalogModel ? true : false>;
export type WorkspaceConfigConsistent = Assert<Equal<CoreResponse<"getWorkspaceConfig">["workspace"]["active_model"], WorkspaceModel | null>>;
export type CatalogWorkspaceConsistent = Assert<Equal<CatalogModel, WorkspaceModel>>;
export type NoActiveModelIsDifferent = Assert<null extends CoreResponse<"getState">["state"]["workspace"]["active_model"] ? true : false>;
export type NumericProfileRejected = Assert<OldModel & { profile_id: number } extends WorkspaceModel ? false : true>;
