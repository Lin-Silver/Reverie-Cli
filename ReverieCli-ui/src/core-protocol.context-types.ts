import type { CoreResponse } from "./core-protocol";

type ContextReply = CoreResponse<"queryContext">;
type Matches<Reply extends ContextReply> = Reply;

// Plain dispatch returns the result and engine state; only a job attaches metadata.
type DirectReply = {
  type: "context.results";
  results: ContextReply["results"];
  context_engine: ContextReply["context_engine"];
};

export type DirectContextReplyContract = Matches<DirectReply>;
export type JobContextReplyContract = Matches<DirectReply & {
  retrieval: { strategy: string };
  operation_id: string;
}>;

// @ts-expect-error Successful replies cannot omit their results.
export type IncompleteContextReplyContract = Matches<Omit<DirectReply, "results">>;
// @ts-expect-error Present job metadata still needs a string operation ID.
export type BadContextOperationContract = Matches<DirectReply & { operation_id: number }>;
// @ts-expect-error Present retrieval metadata must still be an object.
export type BadContextRetrievalContract = Matches<DirectReply & { retrieval: string }>;
