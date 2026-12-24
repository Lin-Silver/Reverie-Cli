// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { I18nProvider } from "./i18n";
import TokenStatistics from "./TokenStatistics";
import type { TokenPrice, TokenStatisticsData } from "./types";

const projectRoot = "C:/fixture/price-ack-only";
const a = "fixture::a", b = "fixture::b";
const initialA: TokenPrice = { currency: "USD", input: 1, cached_input: 0, output: 3, updated_at: "fixture-old" };
const newA: TokenPrice = { currency: "USD", input: 9, cached_input: 0, output: 3, updated_at: "fixture-new" };
const untouchedB: TokenPrice = { currency: "USD", input: 6, cached_input: 1, output: 7 };
const request = vi.fn();

function report(priceA = initialA) {
  const statistics: TokenStatisticsData = {
    filters: {},
    totals: { calls: 0, input_tokens: 0, uncached_input_tokens: 0, cached_input_tokens: 0,
      output_tokens: 0, total_tokens: 0, api_calls: 0, mixed_calls: 0, local_calls: 0,
      historical_calls: 0, unknown_cache_calls: 0, unpriced_calls: 0, costs: {} },
    models: [], daily: [], prices: { [a]: priceA, [b]: untouchedB },
    options: { projects: [], sessions: [], models: [
      { id: a, name: "Fixture A", provider: "fixture" }, { id: b, name: "Fixture B", provider: "fixture" },
    ] },
    timezone: "UTC", excluded_historical_calls: 0, warnings: [],
  };
  return { type: "token.statistics", statistics };
}
const ack = { type: "token.price", model_key: a, price: { ...newA, per_tokens: 1_000_000 } };
function deferred() {
  let resolve!: (value: typeof ack) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<typeof ack>((yes, no) => { resolve = yes; reject = no; });
  return { resolve, reject, promise };
}
afterEach(() => { cleanup(); request.mockReset(); Reflect.deleteProperty(window, "reverie"); });

const field = () => {
  const field = (screen.getByRole("form", { name: "Model token prices" }) as HTMLFormElement).elements.namedItem("input");
  if (!(field instanceof HTMLInputElement)) throw new Error("missing fixture price field");
  return field;
};
const choose = async () => (await screen.findByRole("combobox", { name: "Model to price" })) as HTMLSelectElement;
async function mount(authoritativePrice = newA) {
  const pending = deferred();
  const calls: string[] = [];
  request.mockImplementation((action: string) => {
    calls.push(action);
    if (action === "getTokenStatistics") return Promise.resolve(report(calls.length === 1 ? initialA : authoritativePrice));
    if (action === "setTokenPrice" && calls.length === 2) return pending.promise;
    throw new Error("Unexpected synthetic price action: " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  render(<I18nProvider language="en-US"><TokenStatistics projectRoot={projectRoot} /></I18nProvider>);
  const model = await choose();
  expect(model.value).toBe(a);
  expect(field().value).toBe("1");
  fireEvent.change(field(), { target: { value: "9" } });
  fireEvent.click(within(screen.getByRole("form", { name: "Model token prices" })).getByRole("button", { name: "Save prices" }));
  expect(request.mock.calls).toEqual([
    ["getTokenStatistics", { projectRoot, filters: {} }],
    ["setTokenPrice", { modelKey: a, price: { currency: "USD", input: 9, cached_input: 0, output: 3 } }],
  ]);
  return { model, pending, calls };
}

it("does not place deferred model A price success under B, but refreshes authoritative A", async () => {
  const { model, pending, calls } = await mount();
  fireEvent.change(model, { target: { value: b } });
  expect(model.value).toBe(b);
  expect(field().value).toBe("6");
  await act(async () => { pending.resolve(ack); });
  expect(calls).toEqual(["getTokenStatistics", "setTokenPrice", "getTokenStatistics"]);
  expect(model.value).toBe(b);
  expect(field().value).toBe("6");
  expect(screen.queryByText("Prices saved.")).toBeNull();
  fireEvent.change(model, { target: { value: a } });
  expect(field().value).toBe("9");
  expect(calls).toHaveLength(3);
});

it("does not place deferred model A price rejection under B", async () => {
  const { model, pending, calls } = await mount();
  fireEvent.change(model, { target: { value: b } });
  expect(model.value).toBe(b);
  expect(field().value).toBe("6");
  await act(async () => { pending.reject(new Error("Synthetic model A price rejection")); });
  expect(calls).toEqual(["getTokenStatistics", "setTokenPrice"]);
  expect(model.value).toBe(b);
  expect(field().value).toBe("6");
  expect(screen.queryByText(/Synthetic model A price rejection/)).toBeNull();
});

it("acknowledges a same-model price save and reads it from the fresh report", async () => {
  const { model, pending, calls } = await mount();
  await act(async () => { pending.resolve(ack); });
  expect(calls).toEqual(["getTokenStatistics", "setTokenPrice", "getTokenStatistics"]);
  expect(model.value).toBe(a);
  expect(screen.getByText("Prices saved.")).toBeDefined();
  expect(field().value).toBe("9");
  fireEvent.change(model, { target: { value: b } });
  expect(field().value).toBe("6");
  fireEvent.change(model, { target: { value: a } });
  expect(field().value).toBe("9");
  expect(calls).toHaveLength(3);
});


it("does not revive the earlier A acknowledgment after A to B to A", async () => {
  const { model, pending, calls } = await mount();
  fireEvent.change(model, { target: { value: b } });
  expect(model.value).toBe(b);
  fireEvent.change(model, { target: { value: a } });
  expect(model.value).toBe(a);
  expect(field().value).toBe("1");
  await act(async () => { pending.resolve(ack); });
  expect(calls).toEqual(["getTokenStatistics", "setTokenPrice", "getTokenStatistics"]);
  expect(field().value).toBe("9");
  expect(screen.queryByText("Prices saved.")).toBeNull();
});

it("keeps a new model A draft and focus when the earlier A save refresh returns", async () => {
  const { model, pending, calls } = await mount();
  fireEvent.change(model, { target: { value: b } });
  expect(model.value).toBe(b);
  expect(field().value).toBe("6");
  fireEvent.change(model, { target: { value: a } });
  expect(model.value).toBe(a);
  expect(field().value).toBe("1");
  expect(screen.getByRole("button", { name: "Save prices" })).toHaveProperty("disabled", true);
  field().focus();
  fireEvent.change(field(), { target: { value: "17" } });
  expect(field().value).toBe("17");

  await act(async () => { pending.resolve(ack); });

  expect(calls).toEqual(["getTokenStatistics", "setTokenPrice", "getTokenStatistics"]);
  expect(model.value).toBe(a);
  expect(screen.queryByText("Prices saved.")).toBeNull();
  expect(field().value).toBe("17");
  expect(document.activeElement).toBe(field());
  expect(screen.getByRole("button", { name: "Save prices" })).toHaveProperty("disabled", false);
});

it("rehydrates an unedited submitted form from the authoritative price without replacing focus", async () => {
  const { pending, calls } = await mount({ ...newA, input: 8 });
  field().focus();
  const input = field();
  await act(async () => { pending.resolve(ack); });
  expect(calls).toEqual(["getTokenStatistics", "setTokenPrice", "getTokenStatistics"]);
  expect(screen.getByText("Prices saved.")).toBeDefined();
  expect(field()).toBe(input);
  expect(field().value).toBe("8");
  expect(document.activeElement).toBe(input);
});

it("preserves an edit made after submitting the current model, without another save", async () => {
  const { pending, calls } = await mount({ ...newA, input: 8 });
  field().focus();
  fireEvent.change(field(), { target: { value: "17" } });
  await act(async () => { pending.resolve(ack); });
  expect(calls).toEqual(["getTokenStatistics", "setTokenPrice", "getTokenStatistics"]);
  expect(field().value).toBe("17");
  expect(document.activeElement).toBe(field());
});

it("distinguishes same-provider model labels and saves only the chosen raw model", async () => {
  const provider = "openai-chat";
  const idA = provider + "::fixture-alpha", idB = provider + "::fixture-beta", idC = provider + "::fixture-gamma";
  const fixture = report();
  fixture.statistics.options.models = [
    { id: idA, name: "Shared label", provider },
    { id: idB, name: "Shared label", provider },
    { id: idC, name: "Unique label", provider },
  ];
  fixture.statistics.prices = { [idA]: initialA, [idB]: untouchedB };
  request.mockImplementation(async (action: string) => {
    if (action === "getTokenStatistics") return fixture;
    if (action === "setTokenPrice") return { type: "token.price", model_key: idB, price: { ...untouchedB, input: 19, per_tokens: 1_000_000 } };
    throw new Error("Unexpected synthetic model action: " + action);
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { request } });
  render(<I18nProvider language="en-US"><TokenStatistics projectRoot={projectRoot} /></I18nProvider>);
  const picker = await choose();
  const filter = screen.getByRole("combobox", { name: "Model" });
  const distinctiveB = /(?=.*Shared label)(?=.*openai-chat)(?=.*fixture-beta)/;
  for (const control of [picker, filter]) {
    expect(within(control).getByRole("option", { name: /(?=.*Shared label)(?=.*openai-chat)(?=.*fixture-alpha)/ }))
      .toHaveProperty("value", idA);
    expect(within(control).getByRole("option", { name: distinctiveB })).toHaveProperty("value", idB);
    expect(within(control).getByRole("option", { name: /Unique label.*openai-chat/ }).textContent)
      .not.toContain("fixture-gamma");
  }
  const chosen = within(picker).getByRole("option", { name: distinctiveB }) as HTMLOptionElement;
  fireEvent.change(picker, { target: { value: chosen.value } });
  expect(field().value).toBe("6");
  fireEvent.change(field(), { target: { value: "19" } });
  fireEvent.click(screen.getByRole("button", { name: "Save prices" }));
  await screen.findByText("Prices saved.");
  expect(request.mock.calls.filter(([action]) => action === "setTokenPrice")).toEqual([
    ["setTokenPrice", { modelKey: idB, price: { currency: "USD", input: 19, cached_input: 1, output: 7 } }],
  ]);
  fireEvent.change(picker, { target: { value: idA } });
  expect(field().value).toBe("1");
});


// The modern native response includes the exact model and all persisted rates.
it.each([
  ["wrong model", { ...ack, model_key: b }],
  ["wrong rate", { ...ack, price: { ...ack.price, input: 8 } }],
  ["wrong cached input rate", { ...ack, price: { ...ack.price, cached_input: 2 } }],
  ["wrong output rate", { ...ack, price: { ...ack.price, output: 4 } }],
  ["wrong currency", { ...ack, price: { ...ack.price, currency: "CNY" } }],
  ["wrong unit", { ...ack, price: { ...newA, per_tokens: 1000 } }],
  ["missing unit", { ...ack, price: newA }],
  ["wrong type", { ...ack, type: "token.statistics" }],
  ["missing price", { type: "token.price", model_key: a }],
  ["empty response", null],
])("keeps the edited draft and reports an unconfirmed save on %s", async (_label, response) => {
  const { pending, calls } = await mount({ ...newA, input: 8 });
  field().focus();
  await act(async () => { pending.resolve(response as typeof ack); });
  expect(screen.queryByText("Prices saved.")).toBeNull();
  expect(screen.getByRole("alert").textContent).toContain("Price save could not be confirmed.");
  expect(field().value).toBe("9");
  expect(document.activeElement).toBe(field());
  expect(screen.getByRole("button", { name: "Save prices" })).toHaveProperty("disabled", false);
  expect(calls.filter(action=>action==="setTokenPrice")).toHaveLength(1);
});
it("does not surface an unconfirmed old save under a different selected model", async () => {
  const { model, pending, calls } = await mount();
  fireEvent.change(model, { target: { value: b } });
  await act(async () => { pending.resolve({ ...ack, model_key:b }); });
  expect(screen.queryByText("Prices saved.")).toBeNull();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(field().value).toBe("6");
  expect(calls.filter(action=>action==="setTokenPrice")).toHaveLength(1);
});
