// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { AvatarEditor } from "./AvatarEditor";
import { I18nProvider } from "./i18n";

const oldPhoto = "data:image/png;base64,Yg==";
const modal = Object.getOwnPropertyDescriptor(HTMLDialogElement.prototype, "showModal");
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  if (modal) Object.defineProperty(HTMLDialogElement.prototype, "showModal", modal);
  else Reflect.deleteProperty(HTMLDialogElement.prototype, "showModal");
});

function heldDecoder() {
  class HeldImage {
    width = 600;
    height = 300;
    onload?: () => void;
    onerror?: () => void;
    src = "";
    constructor() { images.push(this); }
  }
  const images: HeldImage[] = [];
  const revoke = vi.fn();
  const create = vi.fn(() => "blob:local-synthetic");
  vi.stubGlobal("URL", { createObjectURL: create, revokeObjectURL: revoke });
  vi.stubGlobal("Image", HeldImage);
  Object.defineProperty(HTMLDialogElement.prototype, "showModal", {
    configurable: true, value: function(this: HTMLDialogElement) { this.open = true; },
  });
  return { images, create, revoke };
}

function fixture() {
  const save = vi.fn(async (_url: string) => true);
  const { images, create, revoke } = heldDecoder();
  render(<I18nProvider language="en-US"><AvatarEditor name="Synthetic" url={oldPhoto} save={save}/></I18nProvider>);
  const upload = () => fireEvent.change(screen.getByLabelText("Choose an avatar image"), {
    target: { files: [new File(["fixture"], "avatar.png", { type: "image/png" })] },
  });
  return { save, images, create, revoke, upload };
}

it("keeps a pending image decode and avatar removal mutually exclusive until the user cancels or saves the crop", async () => {
  const { save, images, revoke, upload } = fixture();
  upload();
  const remove = screen.getByRole("button", { name: "Remove avatar" });
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "Reading image" }).disabled).toBe(true);
  expect(images).toHaveLength(1);

  fireEvent.click(remove);
  expect(save).not.toHaveBeenCalled();
  expect(remove.getAttribute("aria-disabled")).toBe("true");

  await act(async () => images[0].onload?.());
  const crop = await screen.findByRole("dialog", { name: "Crop avatar" });
  expect(crop).toBeTruthy();
  fireEvent.click(remove);
  expect(save).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(revoke).toHaveBeenCalledExactlyOnceWith("blob:local-synthetic"));

  expect(remove.getAttribute("aria-disabled")).not.toBe("true");
  fireEvent.click(remove);
  expect(save).toHaveBeenCalledExactlyOnceWith("");
});

it("releases the decode lock after an unreadable image and allows a fresh explicit retry", async () => {
  const { save, images, revoke, upload } = fixture();
  upload();
  await act(async () => images[0].onerror?.());
  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "Upload avatar" }).disabled).toBe(false);
  expect(screen.getByRole("button", { name: "Remove avatar" }).getAttribute("aria-disabled")).not.toBe("true");
  expect(revoke).toHaveBeenCalledTimes(1);

  upload();
  await act(async () => images[1].onload?.());
  expect(await screen.findByRole("dialog", { name: "Crop avatar" })).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(save).not.toHaveBeenCalled();
});

it("does not start another decoder or lose its owner if the input changes during the first read", async () => {
  const { save, images, create, revoke, upload } = fixture();
  upload();
  upload();
  expect(images).toHaveLength(1);
  expect(create).toHaveBeenCalledTimes(1);
  await act(async () => images[0].onload?.());
  expect(await screen.findByRole("dialog", { name: "Crop avatar" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(revoke).toHaveBeenCalledTimes(1));
  expect(save).not.toHaveBeenCalled();
});

it("recovers cleanly when preview allocation fails instead of leaving the upload action busy", async () => {
  const { create, save, images, upload } = fixture();
  create.mockImplementationOnce(() => { throw new Error("synthetic preview allocation failure"); });
  upload();
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("synthetic preview allocation failure");
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "Upload avatar" }).disabled).toBe(false);
  expect(images).toHaveLength(0);
  expect(save).not.toHaveBeenCalled();
  upload();
  await act(async () => images[0].onload?.());
  expect(await screen.findByRole("dialog", { name: "Crop avatar" })).toBeTruthy();
});
