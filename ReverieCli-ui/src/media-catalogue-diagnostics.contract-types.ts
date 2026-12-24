/** Public fields of the already returned native migration diagnostic, never the old config value. */
import type { CoreResponse } from "./core-protocol";
import type { ImageModelSourcesState } from "./types";
type Equal<A, B> = (<T>() => T extends A ? 1 : 2) extends (<T>() => T extends B ? 1 : 2) ? true : false;
type Expect<T extends true> = T;
type Wire = { field: string; code: string }[] | undefined;
type Result<K extends "getImageModelSources" | "refreshImageModelSources" | "selectImageModel" |
  "getVideoModelSources" | "refreshVideoModelSources" | "selectVideoModel"> =
  CoreResponse<K> extends {imageModels: infer S} | {videoModels: infer S} ? S : never;
export type GetImage = Expect<Equal<Result<"getImageModelSources">["diagnostics"], Wire>>;
export type RefreshImage = Expect<Equal<Result<"refreshImageModelSources">["diagnostics"], Wire>>;
export type SelectImage = Expect<Equal<Result<"selectImageModel">["diagnostics"], Wire>>;
export type GetVideo = Expect<Equal<Result<"getVideoModelSources">["diagnostics"], Wire>>;
export type RefreshVideo = Expect<Equal<Result<"refreshVideoModelSources">["diagnostics"], Wire>>;
export type SelectVideo = Expect<Equal<Result<"selectVideoModel">["diagnostics"], Wire>>;
export type Legacy = Expect<Omit<ImageModelSourcesState,"diagnostics"> extends ImageModelSourcesState ? true : false>;
export type NoKeyOrRawValue = Expect<Equal<keyof NonNullable<ImageModelSourcesState["diagnostics"]>[number], "field" | "code">>;
