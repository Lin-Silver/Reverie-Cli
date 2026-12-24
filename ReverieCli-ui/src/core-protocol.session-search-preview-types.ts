import type { CorePayload, CoreResponse, SessionSearchResult } from "./core-protocol";

type Assert<T extends true> = T;
type ReplyItem = CoreResponse<"searchSessions">["results"][number];
type Identity = { session_id: string; session_name: string; message_index: number };
type Reading<A, B> = [A, B] extends [B, A] ? true : false;

export type PublicResponseShape = Assert<Reading<ReplyItem, SessionSearchResult>>;
export type NativeBothAliases = Assert<Identity & { text: string; preview: string } extends ReplyItem ? true : false>;
export type LegacyPythonPreviewOnly = Assert<Identity & { preview: string } extends ReplyItem ? true : false>;
export type LegacyTextOnly = Assert<Identity & { text: string } extends ReplyItem ? true : false>;
export type KnownAliasTypes = Assert<Reading<Pick<ReplyItem, "text" | "preview">, { text?: string; preview?: string }>>;
export type AtLeastOneAlias = Assert<Identity extends ReplyItem ? false : true>;
export type NonTextPreviewRejected = Assert<Identity & { preview: number } extends ReplyItem ? false : true>;
export type NullTextRejected = Assert<Identity & { text: null; preview: string } extends ReplyItem ? false : true>;
export type CursorPayloadUnchanged = Assert<Reading<Pick<CorePayload<"searchSessions">, "query" | "limit" | "offset">,
  { query: string; limit?: number; offset?: number }>>;
