# Store Listing Metadata - MooshieUI Companion

## Short Description (under 132 chars)
Send images, prompts, booru tags, audio/video links, and models to local MooshieUI, inspect AI recipes inline, and scan watermarks.

## Category
Productivity / Workflow & Planning (CWS) / Other (Firefox AMO)

## Detailed Description
MooshieUI Companion connects Chromium and Firefox directly to your local MooshieUI app over its loopback token-protected bridge (`127.0.0.1:3220`).

### Features
- **Send Anything to MooshieUI**: Right-click any web image (Send to Load Recipe, Img2Img, Image Edit, Inpaint, Outpaint, ControlNet, Character/Style Reference, Video Start/End/Reference, Image to 3D, Comic Cast, Interrogator, Image Editor, or Save to Gallery), right-click selected text to append/replace prompts or save presets/wildcards, or press `Alt+Shift+M` to snip a screen region.
- **Floating Drag-to-Send Dock**: Drag any image onto the sleek edge dock to send it to Load Recipe, Image Edit, Reference, or Tag Image without leaving your browser tab.
- **Inline AI Provenance Badges & Recipe Inspector**: Automatically detects MooshieUI PNG/WebP/JXL/AVIF metadata, A1111/ComfyUI recipes, NovelAI Stealth Alpha LSB watermarks, IPTC Digital Source Type disclosures, and C2PA manifests right on web images.
- **Local TrustMark Watermark Verification**: Optional WebAssembly TrustMark decoder (verified SHA-256 model cached in browser) recovers invisible MooshieUI watermarks even after social-media recompression and matches them back to your MooshieUI Gallery.
- **CivitAI & Hugging Face Check + 1-Click Download**: See whether a checkpoint or LoRA on `civitai.com`, `civitai.red`, or Hugging Face is already installed in your MooshieUI setup, or download it directly in one click.
- **Booru Tag Bar**: One-click clean tag copying and prompt sending on Danbooru, Gelbooru, Safebooru, and Animadex.
- **Media Clip Handoff**: Send audio links (Suno, Udio, YouTube, SoundCloud, Bandcamp, Spotify), audio files, or video clips into MooshieUI Music or Scene workflows.
- **Popup Dashboard**: Live queue progress badge, quick prompt generation against your saved MooshieUI setups, recent gallery thumbnails with Copy PNG, and per-site toggles.

## Firefox AMO Source Build Instructions
Reproducing the Firefox extension bundle from `mooshieui-companion-vX.Y.Z-firefox-source.zip`:
1. Node.js 22+ and npm required.
2. Inside the extracted `browser-extension` source directory:
   ```bash
   npm ci
   npm run build:firefox
   ```
3. Output is written to `dist/firefox/` and matches the submitted XPI/ZIP byte-for-byte.
