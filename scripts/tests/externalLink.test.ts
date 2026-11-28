import assert from "node:assert/strict";
import test from "node:test";
import {
  externalLinkTarget,
  handleExternalLinkClick,
  type ExternalLinkClickEvent,
} from "../../src/lib/utils/externalLink.ts";

const APP = "http://tauri.localhost";

function link(href: string, target = "", attrs: string[] = []) {
  return { href, target, hasAttribute: (name: string) => attrs.includes(name) };
}

function makeClickEvent(opts: {
  type?: string;
  button?: number;
  defaultPrevented?: boolean;
  anchor?: ReturnType<typeof link> | null;
}) {
  let prevented = opts.defaultPrevented ?? false;
  let stopped = false;
  let immediateStopped = false;
  const event: ExternalLinkClickEvent = {
    type: opts.type ?? "click",
    button: opts.button ?? 0,
    get defaultPrevented() {
      return prevented;
    },
    target:
      opts.anchor === undefined
        ? null
        : {
            closest: (selector: string) => (selector === "a[href]" ? opts.anchor! : null),
          },
    preventDefault() {
      prevented = true;
    },
    stopPropagation() {
      stopped = true;
    },
    stopImmediatePropagation() {
      immediateStopped = true;
    },
  };
  return {
    event,
    state: () => ({ prevented, stopped, immediateStopped }),
  };
}

test("new-tab links open in the OS browser", () => {
  const url = "https://civitai.com/models/123";
  assert.equal(externalLinkTarget(link(url, "_blank"), APP), url);
  assert.equal(externalLinkTarget(link("https://civitai.red/models/9", "_blank"), APP), "https://civitai.red/models/9");
});

test("web links without a target still leave the app window alone", () => {
  assert.equal(externalLinkTarget(link("https://huggingface.co/x"), APP), "https://huggingface.co/x");
  assert.equal(externalLinkTarget(link("mailto:blob@example.com"), APP), "mailto:blob@example.com");
});

test("in-app, custom-scheme and download links stay with the webview", () => {
  assert.equal(externalLinkTarget(link(`${APP}/settings`), APP), null);
  assert.equal(externalLinkTarget(link("gallery://localhost/a.png", "_blank"), APP), null);
  assert.equal(externalLinkTarget(link("javascript:void(0)", "_blank"), APP), null);
  assert.equal(externalLinkTarget(link("https://example.com/f.png", "_blank", ["download"]), APP), null);
  assert.equal(externalLinkTarget(link("", "_blank"), APP), null);
});

test("left-clicking an external _blank link opens once and stops propagation to body listeners", () => {
  const url = "https://civitai.com/models/123";
  const { event, state } = makeClickEvent({ anchor: link(url, "_blank") });
  const opened: string[] = [];

  const handled = handleExternalLinkClick(event, APP, (u) => opened.push(u));
  // Simulate downstream document.body bubble listener (like tauri-plugin-shell init-iife.js)
  if (!state().stopped) opened.push(`bubble:${url}`);

  assert.equal(handled, true);
  assert.deepEqual(opened, [url]);
  assert.deepEqual(state(), { prevented: true, stopped: true, immediateStopped: true });
});

test("middle-click opens once while right-click and mismatched auxclick do nothing", () => {
  const url = "https://civitai.red/models/9";
  const opened: string[] = [];

  const mid = makeClickEvent({ type: "auxclick", button: 1, anchor: link(url, "_blank") });
  assert.equal(handleExternalLinkClick(mid.event, APP, (u) => opened.push(u)), true);
  assert.deepEqual(mid.state(), { prevented: true, stopped: true, immediateStopped: true });

  const right = makeClickEvent({ type: "click", button: 2, anchor: link(url, "_blank") });
  assert.equal(handleExternalLinkClick(right.event, APP, (u) => opened.push(u)), false);
  assert.deepEqual(right.state(), { prevented: false, stopped: false, immediateStopped: false });

  const auxLeft = makeClickEvent({ type: "auxclick", button: 0, anchor: link(url, "_blank") });
  assert.equal(handleExternalLinkClick(auxLeft.event, APP, (u) => opened.push(u)), false);
  assert.deepEqual(auxLeft.state(), { prevented: false, stopped: false, immediateStopped: false });

  assert.deepEqual(opened, [url]);
});

test("defaultPrevented, non-anchor, in-app, and download clicks pass through untouched", () => {
  const opened: string[] = [];
  const cases = [
    makeClickEvent({ defaultPrevented: true, anchor: link("https://civitai.com/models/1", "_blank") }),
    makeClickEvent({ anchor: null }),
    makeClickEvent({ anchor: link(`${APP}/settings`) }),
    makeClickEvent({ anchor: link("https://example.com/f.png", "_blank", ["download"]) }),
  ];

  for (const { event, state } of cases) {
    assert.equal(handleExternalLinkClick(event, APP, (u) => opened.push(u)), false);
    assert.equal(state().stopped, false);
    assert.equal(state().immediateStopped, false);
  }
  assert.deepEqual(opened, []);
});
