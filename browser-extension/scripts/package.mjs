import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { writeDirectoryZip } from "./zip.mjs";

const __dirname = dirname(fileURLToPath(import.meta.url));
const rootDir = resolve(__dirname, "..");
const pkg = JSON.parse(readFileSync(join(rootDir, "package.json"), "utf8"));
const version = pkg.version;

function assert(cond, message) {
  if (!cond) {
    throw new Error(`Extension validation failed: ${message}`);
  }
}

function validateBuildOutput(target) {
  const dir = join(rootDir, "dist", target);
  const manifestPath = join(dir, "manifest.json");
  assert(existsSync(manifestPath), `${target}/manifest.json missing`);
  const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
  assert(manifest.manifest_version === 3, `${target} manifest_version must be 3`);
  assert(
    typeof manifest.content_security_policy?.extension_pages === "string" &&
      manifest.content_security_policy.extension_pages.includes("'wasm-unsafe-eval'"),
    `${target} CSP missing 'wasm-unsafe-eval'`,
  );

  assert(existsSync(join(dir, "background.js")), `${target}/background.js missing`);
  assert(existsSync(join(dir, "content.js")), `${target}/content.js missing`);
  assert(existsSync(join(dir, "popup.js")), `${target}/popup.js missing`);
  assert(existsSync(join(dir, "popup.html")), `${target}/popup.html missing`);
  assert(
    existsSync(join(dir, "ort", "ort-wasm-simd-threaded.wasm")),
    `${target}/ort/ort-wasm-simd-threaded.wasm missing`,
  );
  assert(
    existsSync(join(dir, "ort", "ort-wasm-simd-threaded.mjs")),
    `${target}/ort/ort-wasm-simd-threaded.mjs missing`,
  );

  if (target === "chromium") {
    assert(manifest.permissions?.includes("offscreen"), "chromium missing offscreen permission");
    assert(existsSync(join(dir, "offscreen.html")), "chromium/offscreen.html missing");
    assert(existsSync(join(dir, "offscreen.js")), "chromium/offscreen.js missing");
  } else {
    assert(!manifest.permissions?.includes("offscreen"), "firefox must not request offscreen");
    assert(
      manifest.browser_specific_settings?.gecko?.id === "mooshieui-companion@mooshieblob.com",
      "firefox gecko id missing",
    );
  }
}

execFileSync(process.execPath, [join(__dirname, "build.mjs"), "--target=all"], {
  stdio: "inherit",
});

validateBuildOutput("chromium");
validateBuildOutput("firefox");

const releaseDir = join(rootDir, "release");
rmSync(releaseDir, { recursive: true, force: true });
mkdirSync(releaseDir, { recursive: true });

const chromiumZip = join(releaseDir, `mooshieui-companion-v${version}-chromium.zip`);
const firefoxZip = join(releaseDir, `mooshieui-companion-v${version}-firefox.zip`);
const sourceZip = join(releaseDir, `mooshieui-companion-v${version}-firefox-source.zip`);

const chRes = writeDirectoryZip(join(rootDir, "dist", "chromium"), chromiumZip);
const ffRes = writeDirectoryZip(join(rootDir, "dist", "firefox"), firefoxZip);
const srcRes = writeDirectoryZip(rootDir, sourceZip, {
  excludeTopDirs: ["node_modules", "dist", "release", ".git"],
});

for (const [label, path, stats] of [
  ["Chromium ZIP", chromiumZip, chRes],
  ["Firefox ZIP", firefoxZip, ffRes],
  ["AMO Source ZIP", sourceZip, srcRes],
]) {
  const mb = (stats.bytes / (1024 * 1024)).toFixed(2);
  console.log(`${label}: ${path} (${stats.entryCount} files, ${mb} MB)`);
}
