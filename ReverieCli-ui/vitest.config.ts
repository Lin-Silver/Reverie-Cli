import { defineConfig } from "vitest/config";
import { mkdirSync } from "node:fs";
import path from "node:path";

// The Windows long-path fixture needs a short physical root on deeply nested checkouts.
const testTemp = process.env.REVERIE_TEST_TEMP
  ? path.resolve(process.env.REVERIE_TEST_TEMP)
  : path.resolve(__dirname, ".runtime", "test-temp");
mkdirSync(testTemp, { recursive: true });
process.env.TEMP = process.env.TMP = testTemp;
// A timed-out fixture may finish after cleanup; never discover the user's repo.
process.env.GIT_CEILING_DIRECTORIES = [testTemp, process.env.GIT_CEILING_DIRECTORIES].filter(Boolean).join(path.delimiter);

export default defineConfig({
  test: {
    include: ["src/**/*.test.{ts,tsx}", "electron/**/*.test.ts"],
    // Real Git/PTY fixtures need room on Windows; avoid spawning a worker per core.
    maxWorkers: 2,
    testTimeout: 15_000,
  },
});
