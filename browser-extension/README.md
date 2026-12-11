# MooshieUI Browser Extension (Chromium & Firefox)

Standalone WebExtension companion for MooshieUI, targeting Manifest V3 on Chromium (Chrome, Edge, Brave, Vivaldi) and Firefox (128+).

## Build & Verify

```bash
npm install
npm run check
```

Individual scripts:

- `npm run typecheck`: strict TypeScript check
- `npm run test`: unit tests for recipe inspection and site parsers
- `npm run build:chromium`: builds unpacked Chromium MV3 extension in `dist/chromium`
- `npm run build:firefox`: builds unpacked Firefox MV3 extension in `dist/firefox`

## Local Unpacked Install

### Chromium (Chrome / Edge / Brave)
1. Run `npm run build:chromium`.
2. Open `chrome://extensions`, turn on **Developer mode**, and click **Load unpacked**.
3. Select `browser-extension/dist/chromium`.

### Firefox
1. Run `npm run build:firefox`.
2. Open `about:debugging#/runtime/this-firefox` and click **Load Temporary Add-on...**.
3. Select `browser-extension/dist/firefox/manifest.json`.

## Pairing with MooshieUI

1. Open MooshieUI **Settings -> Browser extension**.
2. Turn on **Enable extension bridge** and copy the **Pairing JSON**.
3. Click the MooshieUI extension icon, switch to **Settings**, paste the JSON under **Quick Pairing**, and click **Apply Pairing & Test**.
