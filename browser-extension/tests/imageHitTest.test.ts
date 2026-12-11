import assert from "node:assert/strict";
import test from "node:test";
import {
  extractCssBackgroundUrl,
  isOpaqueBackground,
  parseCssAlpha,
  pickVisibleImageFromStack,
  type HitStackCandidate,
} from "../src/content/imageHitTest.ts";
import { ext } from "../src/shared/webext.ts";

function makeCandidate(overrides: Partial<HitStackCandidate> = {}): HitStackCandidate {
  return {
    tag: "div",
    visible: true,
    isExtensionHost: false,
    opaqueBg: false,
    isRoot: false,
    imageUrl: null,
    bgImageUrl: null,
    ...overrides,
  };
}

test("parseCssAlpha and isOpaqueBackground handle transparent, rgba, rgb, and slash alpha", () => {
  assert.equal(parseCssAlpha("transparent"), 0);
  assert.equal(parseCssAlpha("rgba(0, 0, 0, 0)"), 0);
  assert.equal(isOpaqueBackground("rgba(0, 0, 0, 0)"), false);

  assert.equal(parseCssAlpha("rgb(0, 0, 0)"), 1);
  assert.equal(isOpaqueBackground("rgb(0, 0, 0)"), true);

  assert.equal(parseCssAlpha("rgba(0, 0, 0, 0.95)"), 0.95);
  assert.equal(isOpaqueBackground("rgba(0, 0, 0, 0.95)"), true);

  assert.equal(parseCssAlpha("rgb(15 16 22 / 90%)"), 0.9);
  assert.equal(isOpaqueBackground("rgb(15 16 22 / 90%)"), true);

  assert.equal(parseCssAlpha("rgb(15 16 22 / 0.5)"), 0.5);
  assert.equal(isOpaqueBackground("rgb(15 16 22 / 0.5)"), false);
});

test("extractCssBackgroundUrl extracts http/https background image URLs", () => {
  assert.equal(
    extractCssBackgroundUrl('url("https://lh3.googleusercontent.com/pw/abc=w400")'),
    "https://lh3.googleusercontent.com/pw/abc=w400",
  );
  assert.equal(extractCssBackgroundUrl("none"), null);
  assert.equal(extractCssBackgroundUrl("linear-gradient(#000, #111)"), null);
});

test("pickVisibleImageFromStack picks active visible image and ignores occluded/hidden stacked images", () => {
  const carouselStack: HitStackCandidate[] = [
    makeCandidate({ isExtensionHost: true, tag: "div" }),
    makeCandidate({ tag: "div", visible: true, opaqueBg: false }),
    makeCandidate({
      tag: "img",
      visible: false,
      imageUrl: "https://example.com/hidden-prev.png",
    }),
    makeCandidate({
      tag: "img",
      visible: true,
      imageUrl: "https://example.com/active-current.png",
    }),
    makeCandidate({
      tag: "div",
      visible: true,
      opaqueBg: true,
    }),
    makeCandidate({
      tag: "img",
      visible: true,
      imageUrl: "https://example.com/behind-lightbox-grid.png",
    }),
  ];
  assert.equal(
    pickVisibleImageFromStack(carouselStack),
    "https://example.com/active-current.png",
  );

  // When an opaque lightbox covers an empty backdrop area, never pierce into grid images behind it.
  const emptyLightboxStack: HitStackCandidate[] = [
    makeCandidate({ tag: "div", visible: true, opaqueBg: true }),
    makeCandidate({
      tag: "img",
      visible: true,
      imageUrl: "https://example.com/covered-grid-photo.png",
    }),
  ];
  assert.equal(pickVisibleImageFromStack(emptyLightboxStack), null);

  // Google Photos grid tile with CSS background-image and no <img> above it.
  const bgTileStack: HitStackCandidate[] = [
    makeCandidate({
      tag: "div",
      visible: true,
      bgImageUrl: "https://lh3.googleusercontent.com/pw/tile123=w400",
    }),
    makeCandidate({ tag: "body", visible: true, isRoot: true, opaqueBg: true }),
  ];
  assert.equal(
    pickVisibleImageFromStack(bgTileStack),
    "https://lh3.googleusercontent.com/pw/tile123=w400",
  );
});

test("ext.runtime.sendMessage invokes Firefox promise API once without callback and Chromium callback API once", async () => {
  const g = globalThis as { browser?: unknown; chrome?: unknown };
  const prevBrowser = g.browser;
  const prevChrome = g.chrome;

  try {
    let firefoxCalls = 0;
    let firefoxArgCounts: number[] = [];
    g.chrome = undefined;
    g.browser = {
      runtime: {
        sendMessage(...args: unknown[]) {
          firefoxCalls += 1;
          firefoxArgCounts.push(args.length);
          return Promise.resolve({ ok: true, from: "firefox" });
        },
      },
    };

    const ffRes = await ext.runtime.sendMessage<{ ok: boolean; from: string }>({
      type: "GET_SETTINGS",
    });
    assert.deepEqual(ffRes, { ok: true, from: "firefox" });
    assert.equal(firefoxCalls, 1);
    assert.deepEqual(firefoxArgCounts, [1]);

    let chromeCalls = 0;
    let chromeArgCounts: number[] = [];
    g.browser = undefined;
    g.chrome = {
      runtime: {
        lastError: undefined,
        sendMessage(...args: unknown[]) {
          chromeCalls += 1;
          chromeArgCounts.push(args.length);
          const cb = args[1] as ((resp: unknown) => void) | undefined;
          cb?.({ ok: true, from: "chromium" });
        },
      },
    };

    const chRes = await ext.runtime.sendMessage<{ ok: boolean; from: string }>({
      type: "GET_SETTINGS",
    });
    assert.deepEqual(chRes, { ok: true, from: "chromium" });
    assert.equal(chromeCalls, 1);
    assert.deepEqual(chromeArgCounts, [2]);
  } finally {
    g.browser = prevBrowser;
    g.chrome = prevChrome;
  }
});
