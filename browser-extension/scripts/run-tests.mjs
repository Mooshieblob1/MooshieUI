import { readdirSync, rmSync, mkdirSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { dirname, join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import * as esbuild from "esbuild";

const __dirname = dirname(fileURLToPath(import.meta.url));
const rootDir = resolve(__dirname, "..");
const testsDir = join(rootDir, "tests");
const tempDir = join(tmpdir(), `mooshieui-ext-tests-${process.pid}`);

mkdirSync(tempDir, { recursive: true });

try {
  const testFiles = readdirSync(testsDir)
    .filter((name) => name.endsWith(".test.ts"))
    .sort();
  if (testFiles.length === 0) {
    throw new Error("No *.test.ts files found in browser-extension/tests");
  }

  const outFiles = [];
  for (const file of testFiles) {
    const outFile = join(tempDir, file.replace(/\.ts$/, ".mjs"));
    await esbuild.build({
      entryPoints: [join(testsDir, file)],
      outfile: outFile,
      bundle: true,
      platform: "node",
      format: "esm",
      logLevel: "warning",
    });
    outFiles.push(outFile);
  }

  const result = spawnSync(process.execPath, ["--test", ...outFiles], {
    stdio: "inherit",
  });
  process.exitCode = result.status ?? 1;
} finally {
  rmSync(tempDir, { recursive: true, force: true });
}
