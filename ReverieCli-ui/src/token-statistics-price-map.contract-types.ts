import type { CoreResponse } from "./core-protocol";
import type { TokenPrice, TokenStatisticsData } from "./types";

type Equal<A, B> = (<T>() => T extends A ? 1 : 2) extends (<T>() => T extends B ? 1 : 2) ? true : false;
type Assert<T extends true> = T;
type Report = CoreResponse<"getTokenStatistics">["statistics"];
type PriceMap = Report["prices"];
type ZeroUsd = { currency: "USD"; input: 0; cached_input: 0; output: 0 };
type CnyPrice = { currency: "CNY"; input: number; cached_input: number; output: number; per_tokens: 1_000_000 };

export type ReadReturnsPublicReport = Assert<Equal<Report, TokenStatisticsData>>;
export type MissingModelPriceIsPossible = Assert<Equal<PriceMap[string], TokenPrice | undefined>>;
export type PriceCannotBeDereferencedUnchecked = Assert<Equal<PriceMap[string] extends TokenPrice ? true : false, false>>;
export type PresentPriceHasOriginalCurrency = Assert<Equal<NonNullable<PriceMap[string]>["currency"], "USD" | "CNY">>;
export type EmptyPriceMapIsValid = Assert<{} extends PriceMap ? true : false>;
export type ExplicitZeroPriceIsValid = Assert<{ "example:model": ZeroUsd } extends PriceMap ? true : false>;
export type ExistingCnyPriceIsValid = Assert<{ "example:model": CnyPrice } extends PriceMap ? true : false>;
export type NullIsNotAConfiguredPrice = Assert<Equal<{ "example:model": null } extends PriceMap ? true : false, false>>;
export type ModelTotalsKeepNullablePrice = Assert<Equal<Report["models"][number]["price"], TokenPrice | null>>;
export type SetPriceResponseUnchanged = Assert<Equal<CoreResponse<"setTokenPrice">["price"], TokenPrice>>;
