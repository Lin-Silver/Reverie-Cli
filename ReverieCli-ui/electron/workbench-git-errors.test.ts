import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { expect, it } from "vitest";
import { gitOutput } from "./workbench";

it("shows a native Git diagnostic once while retaining the failed command", async () => {
  const args = ["--reverie-invalid-option"];
  const native = await promisify(execFile)("git", args, { windowsHide: true }).catch(error => error as Error & { stderr: string });
  expect(native).toBeInstanceOf(Error);
  const detail = (native as Error & { stderr: string }).stderr;
  expect(detail.length).toBeGreaterThan(0);
  const actual = await gitOutput(process.cwd(), args).catch(error => error as Error);
  expect(actual).toBeInstanceOf(Error);
  const message = (actual as Error).message;
  expect(message).toContain("Command failed: git --reverie-invalid-option");
  expect(message.split(detail)).toHaveLength(2);
});
