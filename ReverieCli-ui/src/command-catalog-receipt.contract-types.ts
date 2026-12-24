// Compile-time only: existing native command catalog receipts retain their reported status.
// These describe a native terminal/CLI help inventory, never Desktop execution authority.
import type { CoreResponse } from "./core-protocol";
import type { CommandRecord, CommandsState, DesktopState } from "./types";
type Expect<T extends true> = T;
type Equal<A,B> = (<T>()=>T extends A ? 1 : 2) extends (<T>()=>T extends B ? 1 : 2) ? true : false;
type Catalog = CoreResponse<"listCommands">["commands"];
type Item = Catalog["items"][number];
export type NativeAvailability = Expect<Equal<Item["available"],boolean | undefined>>;
export type NativeStatus = Expect<Equal<Item["status"],"native" | "migration_pending" | undefined>>;
export type NativeSurface = Expect<Equal<Item["surface"],"terminal" | "cli" | undefined>>;
export type CatalogAvailability = Expect<Equal<Catalog["available"],boolean | undefined>>;
export type CatalogStatus = Expect<Equal<Catalog["status"],"partial" | undefined>>;
export type CatalogMode = Expect<Equal<Catalog["mode"],string | null | undefined>>;
export type CatalogCounts = Expect<Equal<Catalog["legacy_topics"],{total:number; native:number; migration_pending:number} | undefined>>;
export type StateCatalog = Expect<Equal<DesktopState["commands"],Catalog>>;
export type LegacyItemAccepted = Expect<Omit<CommandRecord,"available"|"status"|"surface"> extends Item ? true : false>;
export type LegacyCatalogAccepted = Expect<Omit<CommandsState,"available"|"status"|"mode"|"legacy_topics"> extends Catalog ? true : false>;
