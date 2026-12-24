import type { CorePayload, CoreResponse, WorkspaceMention } from "./core-protocol";

type Equal<A, B> = (<T>() => T extends A ? 1 : 2) extends (<T>() => T extends B ? 1 : 2) ? true : false;
type Assert<T extends true> = T;
type Reply = CoreResponse<"workspaceMentions">;
type Base = {
  type: "workspace.mentions";
  items: WorkspaceMention[];
  context_engine: Reply["context_engine"];
};
type NativeReply = Base & { mentions: WorkspaceMention[] };
type PythonReply = Base & { query: string; elapsed_ms: number };

export type MinimumReceipt = Assert<Base extends Reply ? true : false>;
export type CurrentRustReceipt = Assert<NativeReply extends Reply ? true : false>;
export type HistoricalPythonReceipt = Assert<PythonReply extends Reply ? true : false>;
export type RustAlias = Assert<Equal<Reply["mentions"], WorkspaceMention[] | undefined>>;
export type TimingNotGuaranteed = Assert<Equal<Reply["elapsed_ms"], number | undefined>>;
export type QueryNotGuaranteed = Assert<Equal<Reply["query"], string | undefined>>;
export type MissingCanonicalItems = Assert<Omit<NativeReply, "items"> extends Reply ? false : true>;
export type MissingContextStatus = Assert<Omit<NativeReply, "context_engine"> extends Reply ? false : true>;
export type MalformedTiming = Assert<Base & { elapsed_ms: string } extends Reply ? false : true>;
export type MalformedAlias = Assert<Base & { mentions: { path: string }[] } extends Reply ? false : true>;
export type NullEcho = Assert<Base & { query: null } extends Reply ? false : true>;
export type NoRequestChange = Assert<Equal<Pick<CorePayload<"workspaceMentions">, "query" | "limit">, { query: string; limit: number }>>;
