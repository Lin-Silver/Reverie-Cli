import type { CorePayload, CoreResponse } from "./core-protocol";
import type { InterruptedSessionStream } from "./types";

type Equal<A, B> = (<T>() => T extends A ? 1 : 2) extends (<T>() => T extends B ? 1 : 2) ? true : false;
type Assert<T extends true> = T;
type Page = CoreResponse<"getSession">["session"];
type Row = NonNullable<Page["interrupted_streams"]>[number];
type Wired = { session_id: string; run_id: string; kind: string; content: string; updated_at: string; interrupted: true };

export type OptionalArchivedList = Assert<Equal<Page["interrupted_streams"], InterruptedSessionStream[] | undefined>>;
export type PreSQLitePageStillReadable = Assert<Omit<Page, "interrupted_streams"> extends Page ? true : false>;
export type SqlitePageStillReadable = Assert<Wired extends Row ? true : false>;
export type FragmentOwnership = Assert<Equal<Row["session_id"], string>>;
export type FragmentTimestamp = Assert<Equal<Row["updated_at"], string>>;
export type NeverComplete = Assert<Equal<Row["interrupted"], true>>;
export type OriginalFields = Assert<Equal<Pick<Row, "run_id" | "kind" | "content">, { run_id: string; kind: string; content: string }>>;
export type OwnerRequiredInSqliteRow = Assert<Omit<Wired, "session_id"> extends Row ? false : true>;
export type TimestampRequiredInSqliteRow = Assert<Omit<Wired, "updated_at"> extends Row ? false : true>;
export type FalseFlagRejected = Assert<Omit<Wired, "interrupted"> & { interrupted: false } extends Row ? false : true>;
export type NonTextTimestampRejected = Assert<Omit<Wired, "updated_at"> & { updated_at: number } extends Row ? false : true>;
export type NoNullPlaceholders = Assert<null extends Page["interrupted_streams"] ? false : true>;
export type NoRequestChange = Assert<Equal<Pick<CorePayload<"getSession">, "sessionId" | "select" | "markRead">,
  { sessionId: string; select?: boolean; markRead?: boolean }>>;
