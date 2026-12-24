// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import { FileBrowser } from "./FileBrowser";
import { I18nProvider } from "./i18n";

afterEach(cleanup);
const folder = (name: string, path = name) => ({ name, path, directory: true });
const file = (name: string, path: string, outside = false) => ({ name, path, directory: false, outside });
const rows = {
  ".": [folder("source"), file("last.txt", "last.txt")],
  source: [
    file("unavailable.txt", "source/unavailable.txt", true),
    file("first.txt", "source/first.txt"),
    folder("nested", "source/nested"),
    folder("empty", "source/empty"),
  ],
  "source/nested": [file("child.txt", "source/nested/child.txt")],
  "source/empty": [],
} as const;
function tree(name: string) {
  return screen.getByRole<HTMLButtonElement>("treeitem", { name });
}
async function fixture() {
  const workbench = vi.fn(async (operation: string, payload: Record<string, unknown>) => {
    if (operation !== "list-directory") throw new Error("Unexpected non-navigation operation");
    const directory = String(payload.directory);
    return { directory, entries: rows[directory as keyof typeof rows] ?? [], truncated: false };
  });
  Object.defineProperty(window, "reverie", { configurable: true, value: { workbench } });
  render(<I18nProvider language="en-US"><FileBrowser root="C:/keyboard-tree-fixture" requested={null} running={false} onDraft={vi.fn()}/></I18nProvider>);
  await screen.findByRole("treeitem", { name: "source" });
  return { workbench };
}
async function expandSource(user: ReturnType<typeof userEvent.setup>) {
  tree("source").focus();
  await user.keyboard("{ArrowRight}");
  await screen.findByRole("treeitem", { name: "first.txt" });
  expect(tree("source").getAttribute("aria-expanded")).toBe("true");
  expect(document.activeElement).toBe(tree("source"));
}

it("enters the first enabled child from an expanded folder and returns from a file to its parent", async () => {
  const user = userEvent.setup();
  const { workbench } = await fixture();
  await expandSource(user);
  expect(tree("unavailable.txt").disabled).toBe(true);
  await user.keyboard("{ArrowRight}");
  expect(document.activeElement).toBe(tree("first.txt"));
  await user.keyboard("{ArrowLeft}");
  expect(document.activeElement).toBe(tree("source"));
  await user.keyboard("{ArrowLeft}");
  expect(tree("source").getAttribute("aria-expanded")).toBe("false");
  expect(document.activeElement).toBe(tree("source"));
  expect(screen.queryByRole("treeitem", { name: "first.txt" })).toBeNull();
  expect(workbench.mock.calls.map(([op]) => op)).toEqual(["list-directory", "list-directory"]);
});

it("supports Home and End across visible tree rows without opening a file or expanded subtree", async () => {
  const user = userEvent.setup();
  const { workbench } = await fixture();
  await expandSource(user);
  tree("first.txt").focus();
  await user.keyboard("{End}");
  expect(document.activeElement).toBe(tree("last.txt"));
  await user.keyboard("{Home}");
  expect(document.activeElement).toBe(tree("source"));
  await user.keyboard("{ArrowDown}");
  expect(document.activeElement).toBe(tree("first.txt"));
  expect(tree("nested").getAttribute("aria-expanded")).toBe("false");
  expect(workbench.mock.calls.map(([op]) => op)).toEqual(["list-directory", "list-directory"]);
});

it("handles nested and empty directories by using the already visible tree structure", async () => {
  const user = userEvent.setup();
  const { workbench } = await fixture();
  await expandSource(user);
  tree("nested").focus();
  await user.keyboard("{ArrowRight}");
  await screen.findByRole("treeitem", { name: "child.txt" });
  await user.keyboard("{ArrowRight}");
  expect(document.activeElement).toBe(tree("child.txt"));
  await user.keyboard("{ArrowLeft}");
  expect(document.activeElement).toBe(tree("nested"));
  await user.keyboard("{ArrowLeft}");
  expect(tree("nested").getAttribute("aria-expanded")).toBe("false");
  await user.keyboard("{ArrowLeft}");
  expect(document.activeElement).toBe(tree("source"));
  tree("empty").focus();
  await user.keyboard("{ArrowRight}");
  await waitFor(() => expect(workbench).toHaveBeenCalledWith("list-directory", expect.objectContaining({ directory: "source/empty" })));
  await user.keyboard("{ArrowRight}");
  expect(document.activeElement).toBe(tree("empty"));
  await user.keyboard("{ArrowLeft}");
  expect(tree("empty").getAttribute("aria-expanded")).toBe("false");
  expect(workbench.mock.calls.every(([op]) => op === "list-directory")).toBe(true);
});

it("leaves composing, legacy IME and modified keys untouched rather than navigating the tree", async () => {
  const { workbench } = await fixture();
  const source = tree("source");
  source.focus();
  expect(fireEvent.keyDown(source, { key: "ArrowRight", isComposing: true })).toBe(true);
  expect(fireEvent.keyDown(source, { key: "ArrowRight", keyCode: 229 })).toBe(true);
  expect(fireEvent.keyDown(source, { key: "ArrowRight", ctrlKey: true })).toBe(true);
  expect(source.getAttribute("aria-expanded")).toBe("false");
  expect(document.activeElement).toBe(source);
  expect(workbench.mock.calls.map(([op]) => op)).toEqual(["list-directory"]);
});
