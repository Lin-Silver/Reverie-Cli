// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { RequestHeadersEditor } from "./RequestHeadersEditor";

afterEach(cleanup);

it("does not submit or expose stored values when mounted in keep mode", () => {
  const change = vi.fn(); render(<RequestHeadersEditor change={change} />);
  expect((screen.getByLabelText("请求头操作") as HTMLSelectElement).value).toBe("keep");
  expect(change).not.toHaveBeenCalled();
  expect(screen.queryByLabelText("请求头值 1")).toBeNull();
});

it("requires a valid named row before replacement and masks its value", () => {
  const change = vi.fn(); render(<RequestHeadersEditor change={change} />);
  fireEvent.change(screen.getByLabelText("请求头操作"), { target: { value: "replace" } });
  expect(change.mock.lastCall?.[1]).toBe(false);
  fireEvent.change(screen.getByLabelText("请求头名称 1"), { target: { value: "X-Tenant" } });
  fireEvent.change(screen.getByLabelText("请求头值 1"), { target: { value: "synthetic-secret" } });
  expect(change).toHaveBeenLastCalledWith({ "X-Tenant": "synthetic-secret" }, true);
  expect((screen.getByLabelText("请求头值 1") as HTMLInputElement).type).toBe("password");
  expect(screen.queryByText("synthetic-secret")).toBeNull();
  fireEvent.click(screen.getByLabelText("显示刚输入的值"));
  expect((screen.getByLabelText("请求头值 1") as HTMLInputElement).type).toBe("text");
});

it("blocks case-insensitive duplicates and invalid names without applying source policy", () => {
  const change = vi.fn(); render(<RequestHeadersEditor change={change} />);
  fireEvent.change(screen.getByLabelText("请求头操作"), { target: { value: "replace" } });
  fireEvent.change(screen.getByLabelText("请求头名称 1"), { target: { value: "Authorization" } });
  expect(change).toHaveBeenLastCalledWith({ Authorization: "" }, true);
  fireEvent.click(screen.getByRole("button", { name: "添加请求头" }));
  fireEvent.change(screen.getByLabelText("请求头名称 2"), { target: { value: "authorization" } });
  expect(change.mock.lastCall?.[1]).toBe(false);
  fireEvent.change(screen.getByLabelText("请求头名称 2"), { target: { value: "bad:name" } });
  expect(change.mock.lastCall?.[1]).toBe(false);
  fireEvent.change(screen.getByLabelText("请求头名称 2"), { target: { value: "X-Other" } });
  expect(change).toHaveBeenLastCalledWith({ Authorization: "", "X-Other": "" }, true);
});

it("removing all rows never silently changes replacement into clearing", () => {
  const change = vi.fn(); render(<RequestHeadersEditor change={change} />);
  fireEvent.change(screen.getByLabelText("请求头操作"), { target: { value: "replace" } });
  fireEvent.click(screen.getByRole("button", { name: "移除请求头 1" }));
  expect(change).toHaveBeenLastCalledWith({}, false);
  expect(screen.getByRole("alert")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("请求头操作"), { target: { value: "clear" } });
  expect(change).toHaveBeenLastCalledWith({}, true);
});

it("returning to keep drops unsaved secret drafts and the outgoing patch", () => {
  const change = vi.fn(); render(<RequestHeadersEditor change={change} />);
  fireEvent.change(screen.getByLabelText("请求头操作"), { target: { value: "replace" } });
  fireEvent.change(screen.getByLabelText("请求头名称 1"), { target: { value: "X-Private" } });
  fireEvent.change(screen.getByLabelText("请求头值 1"), { target: { value: "discard-me" } });
  fireEvent.click(screen.getByLabelText("显示刚输入的值"));
  fireEvent.change(screen.getByLabelText("请求头操作"), { target: { value: "keep" } });
  expect(change).toHaveBeenLastCalledWith(undefined, true);
  fireEvent.change(screen.getByLabelText("请求头操作"), { target: { value: "replace" } });
  expect((screen.getByLabelText("请求头值 1") as HTMLInputElement).value).toBe("");
  expect((screen.getByLabelText("请求头值 1") as HTMLInputElement).type).toBe("password");
});
