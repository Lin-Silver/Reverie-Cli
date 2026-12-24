import type {CoreResponse, SessionSearchResult} from "./core-protocol";

type Equal<A,B> = (<T>() => T extends A ? 1 : 2) extends (<T>() => T extends B ? 1 : 2) ? true : false;
type Assert<T extends true> = T;
type SearchResult = CoreResponse<"searchSessions">["results"][number];
type ExportReply = CoreResponse<"exportTokenStatistics">;

// Existing native preview and provenance values are optional so an older
// response with only the original text fields remains compatible.
export type SearchPreview = Assert<Equal<SearchResult["preview"], string | undefined>>;
export type SearchOwner = Assert<Equal<SearchResult["owner_provenance"], "metadata" | "database_scope" | undefined>>;
export type SearchType = Assert<Equal<SearchResult, SessionSearchResult>>;
type LegacyRow = {session_id: string; session_name: string; message_index: number; text: string};
export type LegacySearchStillReadable = Assert<LegacyRow extends SearchResult ? true : false>;
export type NativeSearchReadable = Assert<LegacyRow & {preview: string; owner_provenance: "database_scope"} extends SearchResult ? true : false>;
export type BadOwnerNotValid = Assert<LegacyRow & {owner_provenance: "other"} extends SearchResult ? false : true>;
export type NullPreviewNotValid = Assert<LegacyRow & {preview: null} extends SearchResult ? false : true>;

// Optional one-based CSV data-row indices (header excluded) are already
// emitted by native export; they are not a new export or request operation.
export type ExportSamplingRows = Assert<Equal<ExportReply["mcp_sampling_rows"], number[] | undefined>>;
type LegacyExport = {type: "token.csv"; filename: string; content: string};
export type LegacyExportStillReadable = Assert<LegacyExport extends ExportReply ? true : false>;
export type NativeExportReadable = Assert<LegacyExport & {mcp_sampling_rows: number[]} extends ExportReply ? true : false>;
export type NullSamplingRowsNotValid = Assert<LegacyExport & {mcp_sampling_rows: null} extends ExportReply ? false : true>;
export type TextSamplingRowsNotValid = Assert<LegacyExport & {mcp_sampling_rows: string[]} extends ExportReply ? false : true>;