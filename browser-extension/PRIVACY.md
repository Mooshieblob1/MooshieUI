# Privacy Policy - MooshieUI Companion Browser Extension

MooshieUI Companion is built for local-first AI workflows. It runs in your browser and talks only to the services required for the action you trigger.

## Data We Collect or Transmit

- **No telemetry, analytics, crash beacons, or advertising trackers.** The extension does not phone home to any analytics service.
- **Loopback Bridge (`http://127.0.0.1:3220` or `http://localhost`)**: When paired by you using your local bearer token, the extension sends only the images, selected prompts/tags, media links, model download requests, or generation requests you initiate directly to the MooshieUI instance running on your own machine.
- **Image Inspection & TrustMark Verification**: Image provenance checks (PNG chunks, JPEG/WebP/JXL EXIF/XMP/IPTC, NovelAI Stealth Alpha) run 100% locally in your browser without uploading your images.
- **Optional TrustMark WASM Model Download**: If you click "Scan Invisible Watermark" or enable auto-scan in Settings, the extension downloads Adobe's public TrustMark decoder model (`decoder_P.onnx`) once from `https://cai-watermark.adobe.net/watermarking/trustmark-models/decoder_P.onnx`, verifies its SHA-256 checksum locally, and caches it in browser storage so scans run locally in WebAssembly without uploading scanned images.
- **CivitAI Metadata Lookups**: When visiting CivitAI pages with model helper buttons enabled, metadata for the current model page is fetched from `civitai.com` solely to check whether you already have that model installed locally in MooshieUI.
- **Local Extension Settings**: Pairing URL, bearer token, and feature toggles are stored strictly in browser extension `storage.local`.

## Permissions Used

- `contextMenus`: Adds right-click actions for sending images, selected text, audio/video links, and snipped regions to MooshieUI.
- `storage`: Saves your pairing URL, bearer token, disabled hosts list, and feature preferences locally.
- `activeTab`: Captures the active visible tab when you trigger Region Snip (`Alt+Shift+M` or popup button).
- `alarms`: Polls your local MooshieUI queue badge periodically while paired.
- `notifications`: Shows desktop notifications when a queued model download starts.
- `clipboardWrite`: Copies PNG images and prompts when you click Copy PNG or Copy Prompt.
- `offscreen` (Chromium only): Hosts the local Canvas + ONNX Runtime WebAssembly runner for TrustMark watermark decoding outside the service worker.
- `<all_urls>` host permission: Allows fetching page images/audio/video bytes when you click Send/Inspect/Scan, reading local MooshieUI loopback endpoints, and injecting badges or the drag-to-send dock on websites.

## Contact

Source code and issue tracker: https://github.com/Mooshieblob1/MooshieUI
