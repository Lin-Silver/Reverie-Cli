// Compile-time assertion only: historical build records may omit provenance.
import type { DesktopPaths } from "./types";
type Build = NonNullable<DesktopPaths["desktopBuild"]>;
type Expect<T extends true> = T;
type Equal<A,B> = (<T>()=>T extends A ? 1 : 2) extends (<T>()=>T extends B ? 1 : 2) ? true : false;
export type RecordedSource = Expect<Equal<Build["source_sha"],string | null | undefined>>;
export type RecordedDirty = Expect<Equal<Build["source_dirty"],boolean | null | undefined>>;
export type LegacyBuildAccepted = Expect<Omit<Build,"source_sha"|"source_dirty"> extends Build ? true : false>;