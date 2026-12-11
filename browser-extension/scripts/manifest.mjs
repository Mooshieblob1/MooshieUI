export function createManifest(target, version) {
  const isFirefox = target === "firefox";
  const base = {
    manifest_version: 3,
    name: "MooshieUI Companion",
    version,
    description:
      "Send web images, prompts, booru tags, and models straight to MooshieUI, inspect AI generation recipes inline, and monitor your local queue.",
    icons: {
      "16": "icons/16.png",
      "32": "icons/32.png",
      "48": "icons/48.png",
      "128": "icons/128.png",
    },
    action: {
      default_title: "MooshieUI Companion",
      default_popup: "popup.html",
      default_icon: {
        "16": "icons/16.png",
        "32": "icons/32.png",
        "48": "icons/48.png",
      },
    },
    permissions: [
      "contextMenus",
      "storage",
      "activeTab",
      "alarms",
      "notifications",
      "clipboardWrite",
    ],
    host_permissions: [
      "http://127.0.0.1/*",
      "http://localhost/*",
      "<all_urls>",
    ],
    content_scripts: [
      {
        matches: ["http://*/*", "https://*/*"],
        js: ["content.js"],
        run_at: "document_idle",
      },
    ],
    commands: {
      "region-snip": {
        suggested_key: {
          default: "Alt+Shift+M",
        },
        description: "Snip a screen region and send it to MooshieUI",
      },
    },
    content_security_policy: {
      extension_pages: "script-src 'self' 'wasm-unsafe-eval'; object-src 'self'",
    },
  };

  if (isFirefox) {
    return {
      ...base,
      background: {
        scripts: ["background.js"],
      },
      browser_specific_settings: {
        gecko: {
          id: "mooshieui-companion@mooshieblob.com",
          strict_min_version: "128.0",
        },
      },
    };
  }

  return {
    ...base,
    permissions: [...base.permissions, "offscreen"],
    minimum_chrome_version: "114",
    background: {
      service_worker: "background.js",
      type: "module",
    },
  };
}
