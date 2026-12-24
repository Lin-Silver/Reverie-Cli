// Compile-time contract only. This module contains no runtime code.
import type { CoreResponse } from "./core-protocol";
import type { PromptResult } from "./types";
import type { PromptResult as NativePromptResult } from "./generated/core-types";

type Expect<T extends true> = T;
type Equal<A, B> = (<T>() => T extends A ? 1 : 2) extends
  (<T>() => T extends B ? 1 : 2) ? true : false;

type RunReceipt = CoreResponse<"runPrompt">["result"];
type ResumeReceipt = CoreResponse<"resumePrompt">["result"];

// Both public consumers expose the actual native field with legacy absence.
export type RunIdentity = Expect<Equal<RunReceipt["run_id"], NativePromptResult["run_id"] | undefined>>;
export type ResumeIdentity = Expect<Equal<ResumeReceipt["run_id"], NativePromptResult["run_id"] | undefined>>;
// A field supplied by the real native wire remains accepted; missing legacy receipts remain accepted.
export type NativeIdentityAccepted = Expect<Pick<NativePromptResult,"run_id"> extends Pick<PromptResult,"run_id"> ? true : false>;
export type LegacyIdentityAbsent = Expect<Omit<PromptResult,"run_id"> extends PromptResult ? true : false>;
// Existing state is intentionally optional for historical replies and remains unchanged.
export type LegacyStateAbsent = Expect<Equal<PromptResult["state"], string | undefined>>;