import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import * as esbuild from "esbuild";
import { createManifest } from "./manifest.mjs";

const __dirname = dirname(fileURLToPath(import.meta.url));
const rootDir = resolve(__dirname, "..");
const pkg = JSON.parse(readFileSync(join(rootDir, "package.json"), "utf8"));

const argTarget = process.argv
  .find((a) => a.startsWith("--target="))
  ?.split("=")[1];
const targets =
  !argTarget || argTarget === "all" ? ["chromium", "firefox"] : [argTarget];

for (const target of targets) {
  if (target !== "chromium" && target !== "firefox") {
    throw new Error(`Unknown build target: ${target}`);
  }
  const outDir = join(rootDir, "dist", target);
  rmSync(outDir, { recursive: true, force: true });
  mkdirSync(outDir, { recursive: true });
  mkdirSync(join(outDir, "icons"), { recursive: true });
  mkdirSync(join(outDir, "ort"), { recursive: true });

  const backgroundPlugins =
    target === "chromium"
      ? [
          {
            name: "chromium-trustmark-runner",
            setup(build) {
              build.onResolve({ filter: /^\.\/trustmarkRunner\.ts$/ }, () => ({
                path: join(rootDir, "src", "background", "trustmarkRunner.chromium.ts"),
              }));
            },
          },
        ]
      : [];

  await esbuild.build({
    entryPoints: [join(rootDir, "src", "background", "index.ts")],
    outfile: join(outDir, "background.js"),
    bundle: true,
    platform: "browser",
    target: target === "firefox" ? "firefox128" : "chrome114",
    format: target === "firefox" ? "iife" : "esm",
    define: {
      __EXT_TARGET__: JSON.stringify(target),
    },
    plugins: backgroundPlugins,
    logLevel: "warning",
  });

  if (target === "chromium") {
    await esbuild.build({
      entryPoints: [join(rootDir, "src", "offscreen", "offscreen.ts")],
      outfile: join(outDir, "offscreen.js"),
      bundle: true,
      platform: "browser",
      target: "chrome114",
      format: "esm",
      define: {
        __EXT_TARGET__: JSON.stringify(target),
      },
      logLevel: "warning",
    });
    cpSync(
      join(rootDir, "src", "offscreen", "offscreen.html"),
      join(outDir, "offscreen.html"),
    );
  }

  await esbuild.build({
    entryPoints: [join(rootDir, "src", "content", "index.ts")],
    outfile: join(outDir, "content.js"),
    bundle: true,
    platform: "browser",
    target: target === "firefox" ? "firefox128" : "chrome114",
    format: "iife",
    define: {
      __EXT_TARGET__: JSON.stringify(target),
    },
    logLevel: "warning",
  });

  await esbuild.build({
    entryPoints: [join(rootDir, "src", "popup", "popup.ts")],
    outfile: join(outDir, "popup.js"),
    bundle: true,
    platform: "browser",
    target: target === "firefox" ? "firefox128" : "chrome114",
    format: "iife",
    define: {
      __EXT_TARGET__: JSON.stringify(target),
    },
    logLevel: "warning",
  });

  cpSync(join(rootDir, "src", "popup", "popup.html"), join(outDir, "popup.html"));
  cpSync(join(rootDir, "src", "popup", "popup.css"), join(outDir, "popup.css"));
  cpSync(join(rootDir, "assets", "icons"), join(outDir, "icons"), {
    recursive: true,
  });

  const ortDistDir = join(rootDir, "node_modules", "onnxruntime-web", "dist");
  for (const file of [
    "ort-wasm-simd-threaded.wasm",
    "ort-wasm-simd-threaded.mjs",
  ]) {
    cpSync(join(ortDistDir, file), join(outDir, "ort", file));
  }

  const manifest = createManifest(target, pkg.version);
  writeFileSync(
    join(outDir, "manifest.json"),
    `${JSON.stringify(manifest, null, 2)}\n`,
    "utf8",
  );
  console.log(`Built ${target} extension -> dist/${target}`);
}
