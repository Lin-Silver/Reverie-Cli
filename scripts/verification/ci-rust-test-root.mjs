import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";

const FIXTURE_SOURCE = String.raw`using System;
using System.Reflection;
#if TERMINAL
[assembly: AssemblyProduct("Reverie Engine Terminal")]
#elif IMPOSTOR
[assembly: AssemblyProduct("Unrelated Fixture")]
#else
[assembly: AssemblyProduct("Reverie Engine")]
#endif
class IdentityFixture {
    static void Main() {
        Console.WriteLine("synthetic-rats-identity-ready");
        Console.ReadLine();
    }
}
`;

function realDirectory(parent, name) {
  const directory = path.join(parent, name);
  fs.mkdirSync(directory);
  return fs.realpathSync.native(directory);
}

function findCSharpCompiler() {
  const roots = [process.env.SystemRoot, process.env.WINDIR].filter(Boolean);
  const candidates = [];
  for (const root of [...new Set(roots)]) {
    candidates.push(
      path.join(root, "Microsoft.NET", "Framework64", "v4.0.30319", "csc.exe"),
      path.join(root, "Microsoft.NET", "Framework", "v4.0.30319", "csc.exe"),
    );
  }
  return candidates.find((candidate) => fs.existsSync(candidate));
}

function prepareWindowsPeFixtures(directory) {
  const compiler = findCSharpCompiler();
  if (!compiler) throw new Error("Windows .NET Framework csc.exe is required for RATS PE fixtures");

  const source = path.join(directory, "fixture.cs");
  fs.writeFileSync(source, FIXTURE_SOURCE, "utf8");
  const fixtures = [
    ["fixture-engine.exe", "ENGINE"],
    ["fixture-engine.terminal.exe", "TERMINAL"],
    ["fixture-impostor.exe", "IMPOSTOR"],
  ];
  try {
    for (const [name, define] of fixtures) {
      const output = path.join(directory, name);
      const result = spawnSync(compiler, ["/nologo", "/target:exe", "/define:" + define, "/out:" + output, source], {
        encoding: "utf8",
        windowsHide: true,
      });
      if (result.error || result.status !== 0) {
        const details = [result.error?.message, result.stdout, result.stderr].filter(Boolean).join(String.fromCharCode(10));
        throw new Error("Failed to compile " + name + ": " + details);
      }
      const stat = fs.statSync(output);
      if (!stat.isFile() || stat.size === 0) throw new Error("Invalid compiled fixture: " + name);
    }
  } finally {
    fs.rmSync(source, { force: true });
  }
}

// Use the physical runner directory, not the platform default alias.
// Containment and link-rejection behavior in the runtime remains unchanged.
const { RUNNER_TEMP, GITHUB_ENV } = process.env;
if (!RUNNER_TEMP || !GITHUB_ENV) throw new Error("RUNNER_TEMP and GITHUB_ENV are required");
const runnerTemp = fs.realpathSync.native(RUNNER_TEMP);
const root = fs.realpathSync.native(fs.mkdtempSync(path.join(runnerTemp, "rv-")));
if (root.includes(String.fromCharCode(10)) || root.includes(String.fromCharCode(13))) {
  throw new Error("Runner path must fit on one GitHub environment line");
}
const ratsTestRoot = realDirectory(root, "rats-data");
const ratsPeFixtureRoot = realDirectory(root, "rats-pe");
if (process.platform === "win32") prepareWindowsPeFixtures(ratsPeFixtureRoot);

fs.appendFileSync(GITHUB_ENV, [
  ["TMP", root],
  ["TEMP", root],
  ["TMPDIR", root],
  ["REVERIE_PLUGIN_RUNTIME_TEST_ROOT", root],
  ["REVERIE_TEST_TEMP", root],
  ["REVERIE_MEMORY_TEST_ROOT", root],
  ["REVERIE_RATS_TEST_ROOT", ratsTestRoot],
  ["REVERIE_RATS_PE_FIXTURE_ROOT", ratsPeFixtureRoot],
].map(([key, value]) => key + "=" + value + String.fromCharCode(10)).join(""), "utf8");
