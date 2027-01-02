# Changelog

## What's New in v2.4.34

### Characters & NovelAI
- **Stitch PR caching, frontal photo reuse, and canon skipping**: multi-character **Stitch PR** now caches per-character neutral shots in a dedicated **Stitch reference** slot under **References** (upload, paste, gallery picker, or clear without attaching them as regular Precise References) and saves position-ordered combined stitches in browser storage for instant reuse at 0 Anlas (use **Restitch** for a fresh pass). Existing frontal photos and portrait card images are also reused automatically, canon characters in mixed casts stitch prompt-only, and all-canon casts skip Stitch PR automatically.
- **NovelAI previews in Artist Gallery**: missing-preview artist cards (including **No-preview** filters) and the Artist Gallery lightbox now let you **Generate** previews using NovelAI Diffusion whenever a NovelAI model is selected, or when the local Anima files are missing and a NovelAI API key is set in Settings (`832 x 1216`, Standard quality and Heavy UC, with Opus free status or estimated Anlas cost in the tooltip and recipe details in **gen params**). Generated local previews now sync across cards, variant switching, the lightbox, and **Favourites**.

### Image Editor, Canvas & ControlNet
- **Editable ControlNet depth maps and 1-click extraction**: previewed ControlNet maps now include **Edit map**, **Save**, and **Use original** actions, while preserving the original un-preprocessed image so re-running never double-processes it. Editing a map opens it in the Image Editor with the source photo on a non-exported **Source Guide** layer (used for crisp Magic Select masks) and sends changes back with **Apply to ControlNet**. You can also extract a depth map in one click with **Extract depth map** from Gallery tile menus and lightbox toolbars, or insert a **Depth map** layer inside the Image Editor.
- **Automatic workspace recovery**: Image Editor and Canvas / Inpainting now autosave your active workspace per user in browser storage (layers, masks, guide layers, adjustments, text layers, and reference underlays) and show **Restore** or **Dismiss** prompts after a reload or unexpected close.

---

## What's New in v2.4.33

### Characters & NovelAI
- **Enhance multi-character Stitch PR**: added an opt-in **Stitch PR** toggle in NovelAI V5 Enhance (composer, 2+ character answer cards, and Review panel) that generates neutral full-body shots on white and stitches characters left to right into one temporary Character Precise Reference, with 1-to-1 saved character box binding, **Restitch**, and live progress with Cancel and Undo.
- **Queued NovelAI Enhance in Refiner**: added **NovelAI Enhance** as a Refiner method when a NovelAI model is active, chaining an automatic Enhance pass (**Upscale Amount** `1x`, `1.5x`, or `Max`, **Magnitude** 1 to 5 or **Show Advanced** **Strength** and **Noise**, and inline Anlas quotes) right after base generation and before any NovelAI or local Face Detailer pass.
- **Character + sheet options modal**: **Create character + sheet** and **Character + sheet** now keep scene, pose, and action text out of turnaround sheets, and open a modal to choose **3-view** (`1216 x 832`) or **4-view** (`1408 x 704`) layouts, prompt chunks, Artist Styles, artist tags, and optional Style Precise References.

### ComfyUI v0.50.0 Nodes & Upscaling
- **EasyCache, Torch Compile, and Seamless tiling**: added ComfyUI v0.50.0+ **EasyCache** (with **EasyCache reuse threshold**), **Torch Compile** (`inductor (default)` and `cudagraphs` backends), and **Seamless tiling** (`Off`, `Both`, `X`, `Y`) for image workflows, plus **EasyCache** and **Torch Compile** for local video workflows.
- **1-click local Remove background**: added **Remove background** in Gallery (tile menu and bulk **Process**), Image Editor top bar (undoable layer edit), and MCP (`remove_background`) using ComfyUI v0.50.0+ `RemoveBackground` / BiRefNet with in-app **Download BiRefNet**.
- **Multi-ControlNet stacking**: click **+ Add ControlNet** in the ControlNet panel to stack up to 4 independent ControlNet layers (**Layer 1** to **Layer 4**), each with its own toggle, intent/model/preprocessor, reference image or **Gallery** picker, strength slider, and start%/end% range.
- **Kandinsky ImageSR 2.0**: added **Kandinsky ImageSR 2.0** tiled diffusion super-resolution (1x to 4x) in the Refiner panel and Gallery bulk upscale with **Creativity** (0 to 8), **Tile size**, in-app **Download Kandinsky ImageSR 2.0 (~4.0 GB)**, and MCP `upscale_image` (`method: "kandinsky_sr"`).

### Video Generation
- **1-click Extend video and clip merge**: right-click a gallery video tile or open its player and pick **Extend video** to extract the final frame into Video mode and stitch the continuation via **Merge with previous clip**.
- **Context Windows**: added ComfyUI native **Context Windows** (**Window frames** and **Overlap frames**) on local **MiniMax H3**, **LTX-2.5**, and **Wan 2.2** so longer clips fit cleanly in VRAM.
- **Wan 2.2 Audio Lip-Sync (S2V)**: added local **Audio Lip-Sync (S2V)** mode under **Wan 2.2** (16 fps lip-synced video up to 15 s from **Lip-sync audio** and wav2vec2 **Audio encoder**) plus **Send voice to local Wan S2V** on voice takes in **Anime Scenes**.

### Music Generation
- **ACE Music V1 Flash and YuE2 bridge**: added local **ACE Music V1 Flash** (up to 600 s, Flash INT8 `6.44 GiB` download, ABC score planning, and **Source recording** SheetSage2 transcription) with an optional **Render with YuE2** bridge into a **YuE2 renderer checkpoint**.
- **ACE-Step 1.5 audio editing, timbre, and LoRAs**: added **Generation mode** (**Original**, **Cover**, **Repaint** with **Start (s)**/**End (s)**, and **Extend** with **Extend (+s)**), optional **Reference timbre**, and up to 10 **Music LoRAs**, plus full MCP `generate_music` parity.

### Gallery, UX & MCP
- **Gallery bulk Process**: added a **Process** menu to the Gallery multi-select bar for sequential **Upscale / Refine** (**SeedVR2**, **ImageSR 2.0**, or **Upscale model**), **Remove Background**, and **Tag Images** (with **Copy tags**).
- **Per-model parameter memory, Command palette, and Prompt Diff**: added **Remember parameters per model** (on by default in **Settings > Quality Tags**, 200-entry LRU with toast **Reset to defaults**), global **Command palette** (`Ctrl+K` / `Cmd+K`, bound as **Open command palette**), and the **Diff** toggle in the bottom panel **Prompts** tab.
- **MCP semantic search and interrogation**: added `semantic_search_gallery` (local CLIP search by query or reference image) and headless `interrogate_image` (`tags` / `describe`), alongside `seamless_tiling`, `remove_background`, `kandinsky_sr`, and `ace_music_flash`.

### Maintenance
- **Security dependency update**: updated `zbus` and `zbus_macros` to `5.19.3` to address RustSec advisory `RUSTSEC-2026-0752`.

---

## What's New in v2.4.32

### Characters & NovelAI
- **One-click character and turnaround sheet from Precise Reference**: added **Create character + sheet** in the **Precise Reference** panel (and a **Character + sheet** shortcut in the active Precise Reference bar above **Generate**) whenever at least one non-Style Precise Reference is active. One click creates a NovelAI character card and queues a 3-view turnaround sheet guided by your active references (preserving positioned Front / Side / Back turnaround slots even with no manual character prompt), then saves the completed sheet as the card picture and Precise Reference ready for **Use** and **Enhance**.

### Maintenance
- **Security dependency updates**: updated `zbus` to `5.19.2` and `zvariant` to `5.15.2` to address RustSec advisories (`RUSTSEC-2026-0724`, `RUSTSEC-2026-0740`, `RUSTSEC-2026-0741`).

---

## What's New in v2.4.31

### Video Generation
- **MiniMax H3 Reference Videos**: added native **Reference Videos** upload slots (`Video 1` to `Video 3`, resampled to 24 fps) and a **Use reference video audio** toggle in MiniMax H3 **References** mode.

### Anima Style Reference
- **SnapRef v3**: added **Style** and **Mix** modes, a **Two characters** toggle, per-slot **Slot role** selectors, and BF16/FP8 v3 weight downloads while keeping existing local v1/v2 weights selectable.
- **Role Ref KV**: added `Anima-Role-Ref-KV` as a Style Reference method with character image, optional **Pose reference (optional)**, dedicated strength slider, and v3.1 adapter downloads.
- **Pinned node pack sync**: managed ComfyUI automatically updates pinned third-party custom node packs on startup when their pinned revision changes, skipping Git LFS weight smudges on clone.

### UI & Usability
- **Unified loaders and instant tooltips**: standardized loading spinners and skeleton placeholders across pickers, modals, gallery grids, and the music library, and upgraded `InfoTip` tooltips to hover/focus/click popovers rendered above overflow containers.
- **Cleaner layout and zero nested overlays**: integrated the sidebar logo into the navigation column, replaced stacked section borders with hairline dividers, floated the generation progress bar over the preview pane, reserved stable heights for input previews and cancel slots, and moved gallery notification reading into an in-place detail view that no longer stacks behind mobile drawers.
- **Full-row clicks and streamlined badges**: made Gallery Details rows and manager list items clickable across the entire row with a `···` action menu, restricted badges to rare exceptions (`18+`, Beta, Recommended, Gated, comic warnings), and tightened Setup Wizard copy.

### ComfyUI v0.50.0
- **Pin updated to v0.50.0**: switches tokenization directly to `tokenizers`, updates `comfy-kitchen` to `0.2.45` with HIP mesh ops, prioritizes cuDNN attention on SM90/SM10X Windows GPUs, batches MiniMax H3 still tile rows, lowers solid remesh VRAM, adds `ForecastCache` and ACE Music audio-code routing to YuE2, plus upstream fixes and Partner node updates.

### Maintenance
- **Dependencies and contributor docs**: updated Rust (`windows-sys` 0.101.0, `rusqlite` 0.44.0, `if-addrs` 0.16.0, and minor/patch crates), npm packages, and `dtolnay/rust-toolchain`, and documented third-party node pinning, browser-mode command role tiers, and PR scope rules.

---

## What's New in v2.4.30

### Live Logs
- **Live terminal log drawer**: open it any time from the sidebar **Logs** button (`Ctrl+Shift+L`), **Settings → About → Troubleshooting → Open Live Logs**, the mobile **More** menu, or the **View logs** link on error toasts, notifications and preview banners. ComfyUI's full output now streams into the log, the drawer has **ComfyUI**, **App** and **Console** tabs with an **Errors** filter, and generation failures (execution errors, lost generations, OOM restarts) persist as a dismissible banner and notification history instead of disappearing with the toast.

### Prompt & Scene Handling
- **Requests pass through as written**: the enhance flows, Prompt Assistant and the scene pipeline no longer rewrite or filter requests for minor characters. Saved-character tags and keyframe tags go through unchanged, the SFW/explicit rating still steers the NovelAI vocabulary block, and provider refusals surface as they are. The **Minors rule** option and the scene's **This character is a minor** flag are gone from the UI.
- **NovelAI tag parentheses**: autocomplete, Related Tags and spellcheck now insert Danbooru tags with unescaped parentheses in NovelAI mode (`alien (movie)` instead of `alien \(movie\)`); ComfyUI and A1111 escaping is unchanged.

### ComfyUI v0.49.0
- **Pin updated to v0.49.0**: brings ACE Music V1 Flash, Seamless Tiling nodes (Flux, Ideogram, Krea, MOSS, Qwen Image, Z image and Minimax Image), Spark attention on 20/16-series GPUs, FLUX 3.1 video nodes, plus fixes and optimizations.

---

## What's New in v2.4.29

v2.4.28 was tagged but never published. Everything below ships in this release, including the changes from v2.4.28.

### Prompt Assistant & Content Safety
- **Fewer false-positive minor-character blocks**: stopped generic words and non-character descriptors (such as `star`, `poppy`, `guard`, `sun`, `red`, `elf`, `knight`, or `fox`), single-word prefix/color/flower fragments, `//` commented-out lines, and disabled NovelAI character boxes from falsely matching saved minor character cards during Enhance requests, and hardened sexual/minor keyword matching against false friends and negated phrases (`without`, `instead of`, `rather than`).
- **Clearer safety block messages**: when a saved minor card triggers a local block, the error message now names the matched prompt word and explicit term so unexpected triggers are easy to diagnose.

### Characters Workflow
- **Saved character sorting**: added persistent alphabetical (**Name A-Z**, **Name Z-A**) and date (**Newest first**, **Oldest first**) **Sort characters** controls across the Characters tab (including variant dropdowns), character picker modal, NovelAI character links, and Comic Cast picker.
- **Replace-first character actions**: defaulted character cards to **Replace** with a split-button menu for targeted replacement or adding another character, plus NovelAI character box swap.
- **Faster cleanup & browser extraction**: added 1-click **Delete** and multi-select bulk **Delete** with an **Undo** toast, and routed browser **Extract Character** imports through image-to-character extraction.

### Companion Browser Extension & Bridge
- **Chromium and Firefox companion extension**: added the MooshieUI MV3 browser extension alongside a token-protected loopback **Browser extension bridge** (`127.0.0.1`) under **Settings > Browser extension**.
- **Import image from browser**: send images, prompts, presets, wildcards, and audio/video clips directly from web pages into **Load Recipe**, **Image to Image**, **Image Edit**, **Inpaint**, **Outpaint**, **ControlNet**, **Reference**, **Style Ref**, **Extract Character**, **Video Start Frame**, **Video End Frame**, **Video Ref**, **Interrogator**, **Image Editor**, **Comic Cast**, **Image to 3D**, or save straight to the gallery.
- **Scanner, drag dock & quick generate**: added the Tier 3 TrustMark WASM scanner, floating drag-to-send dock, popup Quick Generate tab, improved SPA/lightbox image hit-testing, better modal button contrast, and fixed Firefox duplicate popups.

### New Models, Video, 3D & ComfyUI v0.48.2
- **Updated managed ComfyUI pin to v0.48.2**: brings upstream model, node, and runtime updates required by the new engines below.
- **PAN 2 and Fast PAN 2 local video engine**: added **PAN 2** (**PAN 2 Base INT8**, **PAN 2 Base BF16**, and 8-step **Fast PAN 2 INT8**) under **Local Engine**.
- **Ideogram 4.6**: added Ideogram 4.6 text-to-image, Image Edit, and **Preserve unchanged areas** (Snapback).
- **Direct3D-V3 surface refinement**: added optional **Surface refinement (Direct3D-V3)** (`Off`, `512`, `1024`, `1536`) to carve finer geometry on Pixal3D Image-to-3D meshes.
- **BlockSparseAttention**: wired ComfyUI BlockSparseAttention (`Spark`, `Sol`, and **VSA / VSA2 (trained models)**) for video and image generation.
- **Comfy Credits Partner models**: added **FLUX 3.1** (Image and Video) and **Nano Banana 3**, and fixed **Seedream 5.5 4K**.

### Linux, Downloads & Decoding Fixes
- **Linux ROCm, Intel XPU & CPU PyTorch setup fixed**: prioritized the selected PyTorch backend index (`--index`) over PyPI (`--default-index`) in `uv pip install` so fresh Linux AMD ROCm (as well as Intel XPU and CPU) setups install matching backend wheels instead of generic CUDA `torch`.
- **Linux desktop video playback fixed**: streamed `.mp4` gallery videos over a per-session, token-protected `127.0.0.1` loopback HTTP server with unclamped byte-range support to work around WebKitGTK rejecting custom `gallery://` video URLs.
- **Resumable downloads on slow connections**: added `.part` HTTP Range/`If-Range` resume and transient retries across model, ComfyUI, prompt assistant, and interrogator downloads.
- **Interrogator ONNX Runtime fallback mirror**: added a NuGet v3 fallback mirror when upstream GitHub ONNX Runtime release assets return 404.
- **Large JPEG XL decoding fixed**: replaced `jxl-oxide` with `jxl 0.8` so JPEG XL gallery images larger than 256 px decode reliably.

### Maintenance
- **Dependency updates**: migrated `sysinfo` to `0.40`, aligned `@tauri-apps/plugin-fs` and `@tauri-apps/plugin-dialog` with Rust `Cargo.lock`, and updated Rust, npm, and GitHub Actions dependencies.

---

## What's New in v2.4.27

### ComfyUI Updater, Startup Recovery & Shutdown Reliability
- **ComfyUI update lock race fixed**: separated explicit ComfyUI setup, update, and rollback runs from background Python tooling refreshes so starting an update right after launch waits cleanly instead of failing with an "already running" error, and added command timeouts and shared CUDA probe reuse to avoid stalled refreshes.
- **No false startup crash modal during updates**: tracked ComfyUI server launch generations so intentionally stopping or restarting ComfyUI during an update no longer triggers a stale **ComfyUI failed to start** modal.
- **Incomplete update status & live updater progress**: distinguished interrupted ComfyUI updates (**Incomplete ComfyUI update** / **Finish update**) from version upgrades in both the sidebar version badge and **Settings > Performance**, routed **Settings > Performance** updates through the shared updater store, and surfaced live update logs and dismissible progress across the badge, Settings, and crash modal.
- **Startup crash dialog & banner UX**: added **Copy diagnostics** (under **Technical details**) and **Report this error** to the **ComfyUI failed to start** dialog, removed duplicate technical detail sections, added Escape-to-close, and compacted the startup error banner with a **Details** button.
- **Window close shutdown hang fixed**: bounded media tool and exit shutdown cleanup with timeouts and non-blocking process-stop lock acquisition so closing the app window no longer stalls when background tasks are busy.

---

## What's New in v2.4.26

### Native INT8 & INT8-ConvRot Loading
- **Native ComfyUI INT8 model loading**: removed the obsolete, unmaintained `ComfyUI-INT8-Fast` (`OTUNetLoaderW8A8`) custom node loader and its install toggle/buttons. INT8 and INT8-ConvRot diffusion models now load natively through ComfyUI's built-in `UNETLoader`.
- **Legacy INT8 compatibility shim**: bundled `int8_compat.py` automatically upgrades legacy pre-June-2026 `ComfyUI-INT8-Fast` `.comfy_quant` metadata in memory on load so existing INT8 checkpoints keep working without re-downloading, and surfaces a clearer actionable error if a corrupt or incompatible quant header is encountered.

### ComfyUI v0.47.0
- **Updated managed ComfyUI pin to v0.47.0**: bumped the pinned ComfyUI version (and the Google Colab GPU worker notebook) from `v0.46.2` to `v0.47.0`, bringing `comfy-kitchen` `0.2.42`, GB300 INT8 linear compatibility, Wan 2.2 VAE Apple Silicon MPS crash fixes, `LoadImage` EXIF orientation fixes, reduced Flux UltraTex activation memory, and upstream model and node updates.

### Security
- **Rust dependency security update**: updated `serde_json` to `1.0.157` to resolve `RUSTSEC-2026-0649` and `RUSTSEC-2026-0650`.

---

## What's New in v2.4.25

### Video & Music Generation
- **Local LTX-2.5 and Wan 2.2 video engines**: added **LTX-2.5** and **Wan 2.2** under **Local Engine** alongside **MiniMax H3**. **LTX-2.5** supports text-to-video, image-to-video, and first/last-frame conditioning with synchronized stereo audio, GGUF/Hugging Face model presets, and optional **2-stage x2 spatial refinement** (`Latent Upscaler (2x)`). **Wan 2.2** supports **14B T2V**, **14B I2V** (including **Dual-expert 14B (High + Low noise)** with separate **High-Noise LoRAs** and **Low-Noise LoRAs**), and **TI2V-5B** with verified Comfy-Org weights and 4-step LightX2V LoRA downloads.
- **Local ACE-Step 1.5 and MiniMax Music 3 engines**: added **ACE-Step 1.5** (both **All-in-one checkpoints** and **Split diffusion models**) and **MiniMax Music 3** under **Music engine**, with **BPM**, **Key & scale**, **Time sig**, **Language**, **Generate audio codes**, and **DiT CFG** controls, tiled audio VAE decoding, verified Hugging Face downloads, and MCP parity (`generate_music` and `list_models`).

### New Image Models, Model Categories & Hugging Face Browser
- **Ming-Image 0.2 and HiDream-O1**: added **Ming-Image 0.2 Design** and **Ming-Image 0.2 Layer** (transparent RGBA and layer decomposition with Ling-mini 2.0 0.2 encoders) plus **HiDream-O1 Base** and **HiDream-O1 Dev** checkpoints (with Image Edit support for up to 10 reference images).
- **Live Hugging Face browser & hash deduplication**: added a **Hugging Face** tab in **Model Hub** (`Browse Popular`, repo search and `Inspect Repo` for `owner/repo` or URLs, **List** / **Folder Tree** views, **Model Patches** filter, **Installed (hash match)** badges, and pre-download SHA-256 skipping) plus optional **HF Token** / **Access Token** configuration for gated repositories.
- **Custom Model Categories**: added 10-color **Model Categories** across checkpoints, diffusion models, and LoRAs with filter pills (**All**, **Uncategorized**, custom categories), colored chips, `@category` search and `<lora:` autocomplete filtering, multi-select bulk **Set Categories** in Model Manager, and synced preference/backup storage.

### Gallery Search, Magic Select & ControlNet
- **Local CLIP Semantic Search & 2D Image Map**: added local CLIP ViT-B/32 indexing in the Gallery with a **Search mode** toggle (**Text / Metadata** vs **Semantic**), **Find Similar** image search, and an interactive clustered 2D **Gallery Image Map** (**Image Map**).
- **Magic Select (`W`) & type-first ControlNet**: added SAM3 click-to-select (`+`/`-` points) and optional text masking (**Magic Select**) powered by ComfyUI's built-in `SAM3_Detect` node across both the Inpaint Canvas (**Apply to Mask**) and the Image Editor (**Add Layer Mask**), with 1-click `sam3.1_multiplex_fp16.safetensors` download when missing. Added **Intent** pills (`Pose`, `Depth`, `Edges`, `Line Art`, `Soft Edge`, `Tile / Detail`, `Inpaint`) in ControlNet settings, **Use as Control** in the Gallery, and **Send to** (`Image to Image`, `Inpaint`, `ControlNet`) in the Image Editor.

### Generate Workspace, Performance & Linux Fixes
- **Generate workspace polish & declutter**: unified two-tier border contrast, added filled-rail range sliders and quieter passive badges/tooltips, added the **Active** prompt modifiers popover, moved dimension/output controls to compact segmented bars, and added live summaries to collapsed sections.
- **Split-model move, preview/VRAM/OOM controls & generation blockers**: added a one-click **Move to Diffusion Models** action for split-only models placed in `checkpoints/`, added **Live Preview Method** (`Auto`, `Latent2RGB (Fast)`, `TAESD (Sharp)`, `None`), **Reserve VRAM (GB)** (`--reserve-vram`), and **Auto-restart on CUDA OOM** (60s cooldown) in **Settings > Performance**, added a **Generation blocked** popover with **Start ComfyUI & Generate** and missing-component downloads, and added a quick CFG/steps chip for active Turbo/distilled LoRAs.
- **Comfy Kitchen INT8 attention & Triton backend**: added **Comfy Kitchen (INT8, Built-in)** (`--use-ck-attention`) and the **Comfy Kitchen Triton backend** toggle (`--enable-triton-backend`) in **Settings > Performance** and the Setup Wizard, probing active venv availability and falling back safely to PyTorch SDPA on unsupported GPUs.
- **Linux AppImage video playback**: bundled the GStreamer media framework plugins into the Linux AppImage so video playback works out of the box across distributions, isolated the AppImage GStreamer registry cache, stripped `GST_*` env vars from child processes, and added GStreamer runtime recommendations to `.deb` packages.

---

## What's New in v2.4.24

### NovelAI Parity & Clean Imports
- **Variety+ model parity**: gated **Variety+** (`skip_cfg_above_sigma`) off on V5 models (and hid the **Variety+** and **Disable Variety+ on crops** controls while a V5 model is selected), aligned V4.5 (`58.0`) and V4 (`19.0`) sigma scaling to NovelAI's `832x1216` reference area, and imported explicit `"skip_cfg_above_sigma": null` metadata as disabled instead of leaving Variety+ active.
- **V4.5 quality tags**: aligned V4.5 Full (`very aesthetic, masterpiece, no text`) and V4.5 Curated (`very aesthetic, masterpiece, no text, -0.8::feet::, rating:general`) **Quality tags** with `novelai.net` by removing the stale `location` prefix.
- **Lossless Clean Imports**: replaced global comma-splitting on NovelAI PNG imports with structure-preserving **Clean Imports** that keep line breaks, `Text:` blocks, and your own quality tags intact, skip stripping when `tag_hint_qt` is `0`, strip active **Undesired content preset** prefixes (and the automatic `nsfw` guard), and sync **Quality tags** and **Undesired content preset** toggles cleanly.

### Prompt Assistant & UI Fixes
- **Baked-in reasoning tiers & companion Enhance**: honored reasoning tiers baked into model IDs/names (such as Gemini Neon Low or `o3-mini-high`) instead of overriding them in Antigravity ACP, hid the redundant **Reasoning effort** dropdown for those models, skipped uncached companion skill round-trips on Enhance, added ACP model fallback and structural timing diagnostics, and fixed Markdown V5 section/heading labels (`**BASE:**`, `### BASE`, `**Text:**`) and `<thought>` block stripping.
- **Your Queue popup & artist pills**: restored the **Your Queue** panel popup as a portaled overlay anchored cleanly above the button so sidebars never clip it, and loaded the artist index on idle when a prompt is non-empty so artist heart pills appear even with the bottom drawer collapsed.

---

## What's New in v2.4.23

### Model Picker & Comfy Credits UI
- **Tabbed Model Picker**: replaced the checkpoint dropdown with a full **Model** picker modal organized into **All**, **Local**, **Download**, **Comfy**, and **NovelAI** tabs with live counts, multi-token search, **Local** folder chips (**All folders**), a **Pinned** / **Recent** strip, badges (**Split**, **Edit**, **Beta**), and keyboard navigation.
- **Always-visible Comfy Credits bar**: added a live **Comfy Credits** balance bar with **Refresh Comfy Credits balance** and **Top up** actions alongside the Generate button (and on the Music page) whenever any Comfy Credits image, video, music, or Prompt Assistant service is active, auto-refreshing after each Comfy request.

### Prompt Assistant & Provider Credentials
- **Persistent provider logins and API keys**: switching between Prompt Assistant providers now keeps each provider's saved API key, OAuth sign-in session (including refresh-token updates), custom base URL, and model/fallback list intact instead of clearing them on switch, with a connected indicator in the provider dropdown.
- **Searchable external model combobox**: replaced the broken external LLM model `<datalist>` with a searchable combobox so clicking **Load models** or **Show available models** always displays the full model list even when a model ID is already filled in, with loading status, result counts, and empty/error feedback.

### Fixes & Security
- **MiniMax H3 Video & Image payloads**: fixed MiniMax H3 Video under **Comfy Cloud (Partner Nodes)** sending the required `content` array (prompt text plus typed first-frame, last-frame, and reference-image entries), fixed MiniMax H3 Image parameters (`MiniMax-H3-Image`, uppercase `2K`/`4K`, `auto` aspect ratio), and improved missing-key messaging for Partner music.
- **Windows `env:` Comfy key lookup & UI polish**: added a Windows Registry (`HKCU` / `HKLM`) environment variable fallback when `env:NAME` is not yet visible to the running process, updated Comfy API key placeholders to `comfyui-...`, and added a manual refresh button plus automatic mount-time balance refresh in **Settings > Cloud voice and video**.
- **Broken local ComfyUI setup recovery**: when local ComfyUI's folder (`comfyui/main.py`) is missing or deleted, MooshieUI now clears stale `.setup_complete` markers automatically and reopens the Setup Wizard cleanly.
- **Anima model detection & startup retry**: expanded Anima GGUF and safetensors architecture detection (`anima`, `model.` prefix fallback, `llm_adapter.`) and retried metadata detection once ComfyUI connects so Anima `@artist` autocomplete works without manual architecture overrides.
- **Live preview flush & LoRA trigger order**: starting a new generation now clears the previous finished image immediately into the generating spinner until live preview frames arrive (while preserving the last output on cancel/error), and LoRA trigger words are now prepended at the start of the prompt in left-to-right order instead of appended at the end.
- **Dependency security update**: updated frontend packages including `dompurify` `3.5.0` (`GHSA-hrxw-jjj6-2g2j`).

---

## What's New in v2.4.22

### Comfy Credits Partner Nodes (Image, Video & Music)
- **Partner Image & Edit checkpoints (`Comfy` badge)**: added 13 cloud Partner image models to the **Checkpoint** selector (**Nano Banana 2.1**, **Nano Banana Pro**, **FLUX 3 Image**, **GPT Image 2.6**, **Seedream 5.5**, **Grok Image 2.0**, **MiniMax H3 Image**, **Qwen Image 3 Pro**, **Krea 3 Image**, **Comfy Cloud Flux 2 [Beta]**, **Comfy Cloud Z-Image Turbo [Beta]**, **Comfy Cloud Mage Flow [Beta]**, and **Comfy Cloud Mage Flow Turbo [Beta]**). Compatible models work in **Txt2Img** and **Image Edit** without local ComfyUI, with model-matched **Resolution**, **Aspect Ratio**, **Quality**, and inline credit estimates.
- **Comfy Cloud (Partner Nodes) video**: added **Comfy Cloud (Partner Nodes)** under **Target GPU** in **Video** mode with 12 **Cloud model** choices (**MiniMax H3**, **MiniMax H3 Max**, **MiniMax H3 Max Turbo**, **Comfy Cloud H3 [Beta]**, **Google Veo 3.1** / **Fast** / **Lite**, **Grok Video 1.5** / **Lite**, **LTX 2.5 Fast** / **Pro**, and **FLUX 3 Video**), supporting **First / Last Frame**, **Reference Images** (`@Image1`, `@Image2`, ...), `21:9` aspect ratios, **Generate audio**, and inline cost estimates.
- **Comfy Credits (Partner Nodes) music**: added **MiniMax Music 3 [Beta]** (10-240 s with lyrics) and **Sonilo Music 1.5** (10-360 s instrumental styles) to the **Music** **Checkpoint** selector, saving tracks as FLAC without requiring local ComfyUI.

### Comfy Credits Prompt Assistant & Key Management
- **Comfy Credits (Partner LLM)**: added **Comfy Credits (Partner LLM)** as an external Prompt Assistant provider and unified `ck_...` API key storage across **Settings > Cloud voice and video** and **Prompt Assistant**, automatically keeping the key in sync when saved, replaced, or cleared.
- **Paid credit & subscription gating**: unlocked Partner features when an account holds paid credit top-ups or paid Comfy Cloud subscriptions/invoices, with live balance checks and clear HTTP 402/409/429 recovery prompts.

---

## What's New in v2.4.21

### Tabs & Image Editor
- **Send to tab**: added a **Send to tab** submenu to the right-click menu on preview and session strip images (when more than one tab is open) so you can send an image straight into another tab's input while keeping that tab's own prompt and settings intact (inpainting and outpainting tabs keep their mode; other tabs switch to **Img2Img** and reveal the updated input preview thumbnail).
- **Direct selection move and resize in Image editor**: dragging inside a Marquee or Lasso selection with **Move / Resize (V)** (hold `Shift` to stretch) now lifts the selected pixels onto their own layer so you can move, shrink, or stretch them in place. Added **Move / Resize** (`Ctrl+Shift+J`) and **Copy to layer** (`Ctrl+J`) buttons to the selection action bar.

### NovelAI & Inpainting Clarity
- **Hide ComfyUI-only Smart Guidance on NovelAI**: hid the **Smart Guidance** toggle in **Sampler** settings when a NovelAI model is selected, since Smart Guidance only applies to ComfyUI workflows.
- **Tooltips and clearer status labels**: added info tooltips for **Guidance rescale** and **Undesired content strength**, updated the **Focused inpainting** tooltip to explain its automatic padded crop around the painted mask, added descriptive hover tooltips to **Inpaint Mask** and **Regular Inpaint**, and updated the **NovelAI Face Detailer** Auto tagger fallback label to **No tagger installed (using prompt tags only)** across all 12 locales.

---

## What's New in v2.4.20

### Google Colab Cloud GPU Workers
- **Connect Google Colab GPU**: added **Connect Colab GPU** under **Settings > GPU** with a guided **Connect Google Colab GPU** modal (**Open in Google Colab**, **Copy notebook URL**, paid Compute Units confirmation, one-paste **Pairing code**, **Manual URL & Bearer token** fallback, and **Test & Connect**) backed by the included `colab/mooshieui_colab_worker.ipynb` notebook and authenticated `colab/worker_proxy.py` reverse proxy.
- **Bearer auth, idle shutdown, and remote Model Hub downloads**: added **Bearer token** authentication across remote worker HTTP and WebSocket calls (stored securely and redacted in logs), **Idle shutdown** timers and **Stop Runtime** / **Confirm Stop** controls in **Settings > GPU** and GPU Status (with remaining idle countdown and **Drive** badge), and a **Target GPU** selector in **Model Hub** (`Local (this PC)` or any connected remote/Colab worker) to download checkpoints, LoRAs, and other models directly onto the remote runtime.

### Fixes
- **Video mode with NovelAI selected in Image mode**: fixed video generation failing with an invalid NovelAI model error when a NovelAI checkpoint, image model architecture, input image, or image LoRA was left over from Image mode.
- **On-demand remote worker reliability and diagnostics**: scaled prompt submission timeouts for cold-starting **On-demand** remote workers (up to 15 minutes for on-demand remotes, 5 minutes for always-on remotes, 2 minutes locally), made automatic local dispatch wait for starting local workers instead of falling back to an **On-demand** remote worker, surfaced plain JSON proxy error messages clearly, handled `localStorage` quota errors cleanly when saving characters, and added per-worker status (with redacted URLs) and worker stderr logs to exported diagnostics.

---

## What's New in v2.4.19

### Remote & On-Demand GPU Workers
- **Remote and on-demand ComfyUI workers**: added **Add Remote** under **Settings > GPU** so a local AutoLaunch install can register an external ComfyUI URL or lazy-wake proxy alongside local GPUs, with inline **Remote URL** validation, **On-demand** mode (default on for remote workers so automatic local jobs never wake paid or sleeping cloud GPUs), a live **Test** button (`/system_stats`), and remote VRAM/status cards in GPU Status.
- **Target GPU selector and remote parity**: added a compact **Target GPU** selector (`Auto (Local)` default, shown only when a remote or on-demand worker is enabled) that switches model, sampler, embedding, and node listings to the chosen worker, routes image/mask uploads and history/output/queue/interrupt calls to the owning worker, skips local disk model/LoRA validation and local auto-downloads for remote targets, and fails explicitly rather than silently falling back to a local GPU when an explicitly targeted worker is offline.

### Prompt Assistant & Easy AI Setup
- **3-path Easy AI Setup wizard**: replaced the local-only first-run assistant prompt with **Easy AI Setup** (**Set up Prompt Assistant**), offering three paths: **Use an AI subscription you already pay for** (ChatGPT, **SuperGrok (xAI)**, or **Google AI**), **Easy Cloud AI (OpenRouter)** with one-click **Sign in with OpenRouter** (or **Paste an API key instead**), and **Run privately on my PC (Local)**.
- **Curated OpenRouter presets and 402/429 recovery**: added live OpenRouter account/credit status readouts, three curated **Model preset** cards (**Free Starter**, **Everyday / Best Value**, and **Best Quality**) synced with a 24-hour cache and built-in fallback, collapsible **Advanced / Custom model** controls, and inline HTTP 402/429 recovery buttons (**Add credits**, **Switch preset**, **Switch to Local model**) across AI Settings, Enhance, Describe Image, and Comic Runner.

### Fixes
- **Enhance V5 saved-character roster priority**: prioritized saved characters explicitly referenced in the request when assembling the NovelAI V5 Enhance character roster so named cast members are not crowded out by unrelated cards.

---

## What's New in v2.4.18

### NovelAI Face Detailer
- **Masked inpaint, model controls, and higher-quality blending**: added **Repaint mode** (**img2img (crop)** or **Masked inpaint** using latent-quantized YOLO segmentation masks, with automatic `img2img` fallback on V5 Curated), **Use segmentation mask** blending (soft ellipse fallback for bbox detectors), **Match crop color** border RGB alignment, **Skip large faces** size guard, **Face effort** (**High** / **Medium**), **Disable Variety+ on crops**, and **Keep character reference** (stripping costume/style-only refs and vibes).
- **Multi-character matching, multi-family taggers, and local parity**: added Hungarian character-to-face assignment when **Custom** positions are off, matched character undesired-content merging, per-face auto prompting on the **Local checkpoint** engine, automatic fallback across all installed ONNX and Python taggers, artist/style tag preservation, and a compact one-click tagger status and **Download** widget under **Auto** in **NovelAI Face Detailer**.

### NovelAI Local Post-Processing & On-Demand Modal
- **Checkpoint-free refine, overrides, batches, and alpha preservation**: **SeedVR2** restoration and pure pixel upscales (`denoise = 0.00`) now run with no local checkpoint selected. Added **Custom refiner sampling** (Sampler, Scheduler, CFG), **Refiner prompt** (**Scene prompt (translated)**, **Quality tags only**, or **Custom**), **Refiner LoRAs**, **Pass order** (**Local refine -> NovelAI faces** or **NovelAI faces -> Local refine**), **Save pre-face-detail image**, multi-image batch support (`batch_size > 1`), real PNG alpha preservation across ComfyUI passes, and enriched post-processing PNG metadata.
- **On-demand Local Refine & Detail Faces**: added **Local Refine** and **Detail Faces** tabs to the NovelAI image action modal (alongside **Enhance**, **Upscale 2x**, and **Variations**) plus quick triggers in the preview hover bar, gallery cards, lightbox toolbar, batch tiles, and right-click menu. Local passes run without requiring a NovelAI API key.

### Fixes
- **Enhance Genericise & Apply sync**: fixed **Genericise** to genericise non-empty composer text directly when **Include current prompt** is unticked (and keep that resolved source on Retry), cleared pending prompt debounce timers when applying Enhance results to character or extra prompt boxes, and moved saved-character `prefs.json` sync outside the `localStorage` quota catch block.

---

## What's New in v2.4.17

### Local Image Tagger
- **Dedicated Tagger tab**: added a standalone **Tagger** (**Image Tagger**) tab across desktop, mobile, and browser mode (plus **Open in Tagger** in gallery and lightbox menus) with 15 built-in taggers across **WD / PixAI** (5 WD Tagger v3 ONNX models with **WD EVA02 Large v3** default, **EVA02 Canary (2026)**, **PixAI v0.9**, and **PixAI v1.0**), **Animetimm** (**MobileNetV4**, **SwinV2 Base**, **CAFormer B36**, **EVA02 Large**, and **ConvNeXtV2 Huge**), **Camie v2**, and **OppaiOracle X1.1** (`Edu Only`), plus **Custom** WD v3 ONNX models and **Artist Similarity (Kaloscope 3.0)**.
- **Hybrid ONNX and PyTorch runtime**: 13 taggers and Kaloscope 3.0 run natively via ONNX Runtime with no Python or ComfyUI required, while safetensors-only models (**EVA02 Canary (2026)** and **Animetimm ConvNeXtV2 Huge**) run in a persistent ComfyUI **PyTorch venv** worker with one-click **Install timm**, 180-second idle VRAM auto-unload, and manual **Unload Models**.
- **Full tagger controls and batch export**: added drag-and-drop, file picker, clipboard paste, and **From Gallery** multi-select queues; **Simple** and **Advanced** per-category thresholds with **Keep my thresholds**; **Output Format** controls (**Booru format**, **Remove underscores**, **Escape parentheses ()**, **Include confidence scores**, **Randomize order**, **Max tags**, **Whitelist**, **Blacklist**, and interactive tag pills); Kaloscope Safebooru/Danbooru artist counts, hover previews, and links; **Send to Positive**, **Append Positive**, **Send to Negative**, and Describe with AI; **Save PNG** with embedded NovelAI-compatible tag chunks; and batch **Export .zip** of `.txt` caption files.

### NovelAI Outpainting & Inpainting
- **3 MP max-resolution solver and zero-distortion outpainting**: replaced hard `1536x2048` side caps with NovelAI's true 3 MP area ceiling (`<= 3,145,728` px in 64 px multiples), fixing HTTP 400 resolution-limit errors on wide or oversized outpaint and non-focused inpaint canvases while preserving original source aspect ratios and full-resolution compositing of untouched pixels. Added an independent **Target ratio / size** (`W x H` + presets) bar, **Max resolution (~3 MP)** toggle, `NAI: WxH` outgoing resolution readout, and fixed `box_blur_f32` feathering drift.
- **Single-button Outpaint + 2x Upscale**: added a one-click **Outpaint + 2x Upscale** workflow button that chains NovelAI `/ai/upscale` directly after outpainting, shows the combined Anlas estimate (`~gen + 4 Anlas`), and prompts with an **Are you sure?** confirmation dialog when total cost exceeds 70 Anlas.

---

## What's New in v2.4.16

### Prompt Assistant & Enhance Chat
- **Include current prompt & live prompt visibility**: renamed and repurposed **Edit current prompt** in **Enhance** (**Enhance**, **Enhance for V5**, and **Enhance for H3**) to a per-tab one-shot **Include current prompt** toggle that disables on empty boxes, resets after sending, and automatically re-enables whenever you hand-edit the prompt boxes after applying an answer. Even when unticked, Enhance now sees non-empty live prompt boxes as loose context so direct tweaks apply to the current scene while unrelated requests start fresh, with full multi-turn revision parity across General and H3 flows.
- **No more placeholder text in prompt boxes**: stripped empty-field LLM placeholders such as `(empty)`, `(none)`, `N/A`, `[empty]`, dashes, and `no custom uc` across NovelAI V5, General Enhance, Character Chat, Character Extract/Merge, and Concept Recipes while protecting real tags like `empty room` and `no humans`.

### Precise Reference
- **Prune unrelated character Precise References automatically**: applying or replacing a prompt in **Enhance** (or inserting a character into a blank prompt from **Characters**) now removes unrelated saved-character **Precise References** regardless of whether they were auto-attached, toggled via a card's **PR** pill, imported, or backfilled, and stops matching replaced or removed characters in requests like "replace A with B" or "without A". Pure **Style** and unlinked **Outfit** references, **Genericise**, **Isolate outfits**, **Append**, and unticked V5 review boxes stay intact, and **Undo** restores any removed references.

---

## What's New in v2.4.15

### Artist Gallery & Deep Links
- **One-click `mooshieui://` deep links from Anima Style Gallery**: desktop builds now register the `mooshieui://` URI scheme (with single-instance window focusing) so external links from `https://anima.mooshieblob.com` (`mooshieui://artist?tags=...`) can send single artist tags and weighted Style Mixes straight into your positive prompt. Incoming links are strictly draft-only (never auto-generating or changing settings), automatically format tags and weights for either ComfyUI (`@artist`, `(@artist:1.3)`) or NovelAI (`artist`, `1.3::artist::`), and open the native Replace / Add alongside dialog when artist tags are already in the prompt.

---

## What's New in v2.4.14

### Prompt Assistant & Precise Reference
- **Genericise button in Enhance**: added a **Genericise** button in the **Enhance** composer bar and on individual answer cards (for NovelAI and general image prompts) to strip character identity, appearance, and outfit details while preserving the scene, pose, expression, camera framing, lighting, background, style, artist tags, and `Text:` blocks for swapping **Precise Reference** characters without rewriting the prompt. Genericised turns bypass saved-character injection, memory notes, opposite-outfit UC, and automatic character PR re-attachment, keep currently active Precise References intact on Apply/Replace, and clear omitted V5 character UCs.

### Characters & PNG Export
- **PNG export for portraits, sheets, and Precise References**: added **Export** buttons across saved character **References**, **Card picture** fallback, the thumbnail menu, the **Portrait** / **Generate reference** dialog header and guide reference list, zoomed reference/character lightboxes, and portrait/reference completion toasts (alongside **Undo**). Exports prefer full-resolution gallery PNG bytes when available, fall back to stored reference or thumbnail image data, and save via the native Save dialog on desktop or browser download in web mode.

### Fixes
- **External links in desktop mode**: fixed clicking **Open on CivitAI** and other external links (`target="_blank"`) opening two identical browser tabs in the desktop app.

---

## What's New in v2.4.13

### NovelAI Inpainting & Outpainting
- **Focused inpainting**: added **Focused inpainting** under **Image settings** (enabled by default in **Inpainting** mode). Small masked edits are cropped with surrounding context, upscaled to ~1 MP (capped to 4 MP on upload), generated at crisp resolution, and blended back into the full canvas with feathered edges; masks covering 75% or more of the canvas automatically run full-canvas.
- **1:1 NovelAI web inpainting parity**: dedicated inpainting **Strength** (default `1.00`) now uses NovelAI's full infill model at `1.00` and color-corrected `img2img` below `1.00`, sends 8x8 latent-grid snapped binary masks with `noise: 0.0` and opaque RGB infill uploads, preserves original non-64-multiple canvas dimensions, clamps outpainting seam feathering, and keeps **Keep the area outside the mask** (`overlay`) accurate without alpha haloing on opaque images.
- **Canvas, V5 Curated & offline polish**: **Inpaint Mask** is now the default brush target in the Canvas Editor, **Regular Inpaint** brush strokes composite onto the uploaded image before sending to NovelAI, NovelAI inpainting and outpainting now work even when ComfyUI is offline, V5 Curated infill automatically resolves V4.5 Curated model capabilities/presets/Anlas cost, and saved PNG metadata round-trips full `NativeInfillingRequest` parameters.

### Prompt Assistant
- **Persistent model setup & desktop fallback**: fixed Settings autosave wiping your configured **Prompt Assistant** model and setup state, added automatic fallback to an already-installed local assistant model on desktop when the saved model ID is unset or missing (skipping caption-only models), synced config on startup and model deletion, refreshed the Settings view immediately after installs/deletes, and added installed assistant models to diagnostic log exports.

---

## What's New in v2.4.12

### Prompt Assistant & Model Grounding
- **Local & opt-in online Danbooru RAG**: Enhance and character chat now pull canonical Danbooru character tags, copyrights/series, artists, and general tags offline from the bundled corpus so smaller and mid-sized models hallucinate fewer character details. Enable **Online Danbooru character & tag lookup** under **Settings > Prompt Assistant** to fetch unknown character tags, series, and wiki summaries on demand (never sending your prompts) with a 30-day local SQLite cache.
- **Prompt detail tiering & sliced rules**: added **Prompt detail tier** under **Settings > Prompt Assistant** (**Auto**, **Compact (4B-14B / local)**, **Standard (27B-35B / mini)**, and **Full (frontier models)**). Compact and Standard tiers slice NovelAI V5 and MiniMax H3 system instructions down to only the rules each request triggers and rank character memory notes by relevance to the current request, while Full preserves the complete prompt-cached specification.
- **Structured JSON mode, Nous parity, and cleanup**: local and OpenAI-compatible external endpoints now use structured JSON output on Compact and Standard tiers (with automatic fallback if a server rejects `response_format`), **Nous Research** adds **Reasoning effort** and vision detection parity, reasoning `<think>` tags are stripped cleanly, unmatched emphasis brackets and post-retry restated character tags in `BASE` are repaired automatically, and provider HTTP 400/403/200 safety refusals report clearly.

---

## What's New in v2.4.11

### NovelAI Precise Reference & Characters
- **Experimental multi-character Precise Reference isolation**: enable **Experimental: Multi-character Precise Reference isolation** under **Settings > Appearance** to show **Isolate character references (Experimental)** in the NovelAI **Precise Reference** panel. Supports **Combined sheet (1-pass)** with an interactive drag-and-resize **Sheet layout** preview plus **Auto-cutout opaque references** / **Cut out BG** using local YOLO person segmentation, **Separate passes (img2img)** via **Auto detect (YOLO)** or **Coordinates (Voronoi)** per-character repaint passes, and **Hybrid (sheet + img2img)**.
- **V5 turnaround character sheets**: **Generate reference** (**Sheet** framing) now offers **3-view** (`Front / Side / Back`) and **4-view** (`Front / Left / Back / Right`) positioned character slots with back-view facial and gaze tag scrubbing so front and side views stop repeating.
- **PR-aware portrait prompts**: generating a **Portrait** (or **Portrait** framing in **Generate reference**) while a **Character** or **Character and style** Guide Precise Reference is active moves unnecessary clothing, hair length, single eye color, body, and character name tags into clickable **Left out** chips while keeping accessories, heterochromia + mismatched eye colors, facial marks, non-human head features, and expression.
- **Edit Character with AI & Extract to existing**: click **Chat edit** on any saved character card (or switch via **Edit character** / **Scene Enhance** inside Enhance chat) to refine cards conversationally with per-character chat history, **Attach card picture**, Undo-backed **Update character**, and **Save as variant**. Inside **Extract** review, any row can now pick a **Target character** from the searchable visual character picker to **Update existing**, **Replace saved**, or save as a variant.

### Models, Video & Scene Studio
- **SenseNova U1.6 architecture**: added single-file checkpoint support for `txt2img` and `image_edit` (up to 16 reference images) alongside a **Self-correction** toggle that runs up to 5 review-and-refine passes (also controllable via MCP `generate_image`).
- **H3-Tiny 17B & Video Deflicker**: added the **Tiny 17B int8 - 18.1 GB, pruned** H3 video tier (with compatibility warning when combined with 33B Turbo LoRAs), LightX2V Turbo Fusion Ref2VA 4-step and 8-step **Turbo LoRA** presets, and core **Video Deflicker** (**Deflicker** action in the video player with one-click **Download RAFT-large**).
- **ElevenLabs Sound Effects (SFX v3)**: added the **Sound Effects (SFX v3)** panel in Scene Studio with description, **Auto duration** or custom duration, **Prompt influence**, **Seamless loop**, audio playback, download, and delete.

### ComfyUI & Maintenance
- **ComfyUI v0.46.2 & rollback snapshots**: updated the pinned managed ComfyUI version to `v0.46.2`, added pre-update **Rollback snapshots** with one-click **Roll back** in **Settings > Performance**, guarded against the removed `--directml` CLI flag, tracked `server_boot_id` across restarts to clear stale progress, and updated the README screenshot.

---

## What's New in v2.4.10

### Fixes & Improvements
- **Character card PR button**: pressing the **PR** pill on a saved character card now immediately activates that character's reference image(s) in the NovelAI **Precise Reference** panel and opens it on desktop so you can adjust **Character**, **Outfit**, **Character and style**, **Style**, **Prefer same outfit**, or **Strength** right away; manual panel adjustments stay preserved across subsequent **Use** and **Enhance** runs, and the card **PR** pill turns amber while active in the panel.
- **Windows clipboard paste**: clicking **Ctrl+V Paste** on Windows now reads images copied out of MooshieUI (or Windows Explorer) as file drops (`CF_HDROP`) as well as registered `PNG` clipboard formats, keeping PNG metadata intact and converting WebP/JPEG/JXL files automatically.

---

## What's New in v2.4.9

### NovelAI V5 Precise Reference
- **NovelAI V5 support**: **Precise Reference** now works on NovelAI Diffusion V5 Full and Curated with up to 8 images, **Character**, **Style**, **Character and style**, and V5 **Outfit** modes, **Prefer same outfit**, V5 `0` to `5` **Strength** (keeping **Fidelity** on V4.5), aspect-bucket crop fitting with preserved transparency, automatic **High** effort override on V5 Full Medium, and automatic infill/outpainting gating.
- **Unified uploader & parity controls**: attach images via drag-and-drop, click, clipboard paste, or **Gallery** in both **Precise Reference** and **Vibe Transfer**, toggle individual references on or off without removing them (disabled entries are neither sent nor billed), click thumbnails to zoom over a transparency checkerboard, press **Clear all**, or send images via **Add to Precise Reference** from gallery cards, lightbox, session images, live previews, Model Hub style previews (as **Style**), and character cards.
- **Active PR visibility & character naming**: always-visible amber **PR** indicators show active targets and `+Anlas` above **Generate** (with one-click jump or remove), in the **NovelAI** section header, beside active prompt pills, on matched NovelAI character boxes, in Enhance / Image Enhance / Style Creator notices, and on the bottom **Characters** tab. Hovering any **PR** pill displays each active character's thumbnail, mode, and `+Anlas` (and expands the **Characters** tab pill inline); non-**Style** cards resolve saved characters automatically (by exact match, visual hash, or metadata) and include a character link dropdown (**No character linked** or any saved character).

### Characters & Extraction
- **Unified Extract from prompt and image**: clicking **Extract** in the **Characters** tab combines your current prompt with the current image's metadata or interrogator tags in one step; use the split arrow to pick **Prompt only**, **Current image only**, **Pick from gallery**, clipboard paste, or file upload/drop, switch sources inside the review dialog (**Prompt + Interrogator**, **Metadata**, **Interrogator**, **Description**), save inspected images with **Use image as card picture**, or run **Extract characters** straight from Interrogate without altering the prompt.
- **Per-character Precise Reference library**: NovelAI character cards add an opt-in **PR** toggle and a **References** tab (up to 8 images per card, falling back to the **Card picture**) plus **Generate reference** with framing presets and optional PR guidance. When **PR** is enabled, **Use**, **Insert as is**, and **Enhance** (with toggleable **Attach PR:** chips and Undo support) attach and keep each character's references synced in place without duplicates.

### Fixes
- **Concept recipes & NovelAI errors**: Generate-time Concept recipe matching and AI adaptation now key strictly off resolved user prompts and active character slots (ignoring unrelated setting changes), and NovelAI 5xx/stream errors report clear upstream server error messages.

---

## What's New in v2.4.8

### Generation & Prompting
- **Anima Camera**: optional collapsible **Anima Camera** panel below the negative prompt for Anima `txt2img`, `img2img`, and `inpainting` with synchronized **Horizontal angle**, **Elevation**, **Framing / zoom**, and **Dutch angle** controls, a lazy-loaded interactive 3D positioning guide (with numeric fallback without WebGL), an **Extra Prompts** grid (**Extreme viewpoint**, **Lens / perspective**, **Focus / depth of field**, **Motion effects**, **Composition**, **Illustration style**, **Lighting**), collapsible prompt preview, profile persistence, and auto-disable on metadata import.
- **Guide Image for txt2img**: new **Guide Image** option in `txt2img` with **Guide strength** and **Guide until** sliders that steers early steps toward a reference image's layout and colours via ComfyUI's core `LatentOperationBlend` while starting from pure noise at full denoise across KSampler model families without extra models.
- **Concept recipes**: create, **Import** / **Export**, or **Save recipe** from Enhance chat (plus **Generate with AI** and **Refine with AI**) with **Visual goal**, **Cues to include**, **Avoid / UC**, **Never negate in UC**, **Adaptation rules**, **Scope**, and **Trigger #slug** / **Extra triggers**. Toggle active recipes from the Generate page **Recipes** button to apply them silently at generate time in **AI adapt** or instant **Tags only** mode, synced with preferences and included in Single-ZIP backups.

### Comic Builder
- **Cast member negative prompts**: each Cast card now has a **Negative** prompt box (auto-filled when adding from Characters) whose tags are appended to assigned panels during generation and supported via `cast[].negative` in MCP `create_comic`.

### Fixes & Maintenance
- **Mobile Profiles popup**: opening **Profiles** on mobile browsers no longer closes immediately when the on-screen keyboard resizes the viewport; skips auto-focusing the name field on touch devices and clamps popup width for narrow screens.
- **ComfyUI v0.46.0**: updated the pinned managed ComfyUI version to `v0.46.0`.
- **Security**: updated the Rust `cookie` crate to fix `RUSTSEC-2026-0594`.

---

## What's New in v2.4.7

### Comic Builder
- **Multi-page comic books & export**: create and manage multi-page books (**New book**, **+ Add page**, **Duplicate page**, reorder/delete pages), use **Save all** to save every page to the gallery, or export full books with **Export CBZ** and **Export PDF**.
- **Cross-page character continuity**: upgraded **Character ref** selector with **Off**, **Page 1 Panel 1**, **Previous panel**, and **Cast portraits** modes (plus **+ From Characters** cast portrait picker) across pages.
- **Freeform & overlapping layouts**: switch **Layout mode** between **Grid** and **Freeform** to add, move, resize, overlap, and reorder panels (**+ Panel**, **Layer up**, **Layer down**), with matching `boxes` support in MCP `create_comic`.
- **Panel pan/zoom, border styles & take history**: frame generated panels with **Pan** mode (or `Alt`+drag and scroll wheel zoom, plus **Reset crop**), pick **Border** styles (**Standard**, **Borderless**, **Rounded**, **Slanted**), and step through **Previous take** / **Next take** variations per panel.
- **Vector speech bubbles & Vertical JP lettering**: add vector speech bubbles (**+ Bubble** or **From dialogue**) across all models with **Speech**, **Thought**, **Shout**, and **Caption** shapes, **Sans**/**Serif**/**Comic**/**Mono** fonts, adjustable **Size**, draggable tails, and **Vertical JP** (`tategaki`) top-to-bottom lettering.
- **Settings & prompt polish**: clearer pixel-budget sizing in Comic settings and tag autocomplete inside panel prompts.

### Updates, Shortcuts & Backup
- **What's New! popup**: shows release notes automatically after updating (including skipped versions) and can be reopened anytime from **What's new** in Settings.
- **Automatic updates**: new desktop **Automatic updates** selector in Settings with **Off**, **Download in background**, and **Download and restart when idle** modes.
- **Keyboard shortcuts**: press `Shift+?` to open the keyboard shortcut cheat sheet, and rebind hotkeys per account under **Keyboard shortcuts** in Settings.
- **Backup & Restore**: export and restore characters, prompts, styles, LoRA presets, comics, shortcuts, and settings (plus sanitized app config and wildcard files for admins) as a single `.zip` archive with **Merge** and **Replace** modes.

### Fixes
- **Preview lightbox**: clicking the preview image after generation finishes now always opens the final image instead of a stale intermediate preview frame.
- **Security**: updated the Rust `url` crate to 2.5.9 (RUSTSEC-2026-0592).

---

## What's New in v2.4.6

### Prompt Assistant
- **Per-tab Enhance chat**: Enhance chat conversations, drafts, and errors are now scoped per generation tab. Opening a new tab starts a fresh Enhance chat, switching tabs restores that tab's session, and in-flight Enhance replies land on the tab that started them.

### Metadata & AI Provenance
- **Mandatory Stealth Alpha metadata**: Stealth Alpha metadata is now always embedded on saved, exported, and copied images (keeping transparency and 16-bit fallbacks). The old Metadata mode picker has been removed from Sampler settings.
- **IPTC AI-generation disclosure**: saved PNG, NovelAI PNG, WebP, JPEG XL, MP4, and AVIF outputs now include zero-interference IPTC `trainedAlgorithmicMedia` XMP disclosure without altering existing XMP properties, ComfyUI chunks, or pixel data.

---

## What's New in v2.4.5

### Outpainting
- **Dedicated Outpaint mode**: new **Outpaint** mode with directional **Top**, **Bottom**, **Left**, and **Right** padding controls, **Feather width**, quick presets, a live expanded-frame preview, and **Send to outpaint** actions from the preview and gallery. Works with both ComfyUI (`ImagePadForOutpaint`) and NovelAI padded infill, and adds outpaint overrides to MCP `generate_image`.

### Workflows, Prompts & Models
- **Real `BREAK` chunking**: CLIP models (SD 1.5, SDXL, Illustrious, Pony, Mugen) now split `BREAK` chunks into separate `CLIPTextEncode` nodes chained with `ConditioningConcat`, and auto quality tags deduplicate cleanly across `BREAK` even without a comma.
- **SDXL-family 64 px aspect buckets**: aspect ratio presets for SDXL, Illustrious, Pony, and Mugen now snap to standard 64 px training buckets (for example `1216x832` for 3:2 at 1024 px).
- **Comic Panel 1 reference**: new **Use Panel 1 as character reference** toggle on the Comic page forwards Panel 1's image to Panels 2-6 on supported reference and edit models.
- **Transparent & Ming-Image Layer polish**: transparent RGBA images render over a checkerboard backdrop in preview, gallery, and lightbox, and the Gallery adds **Layer sets** grouping for multi-layer Ming-Image outputs.
- **MiniMax H3 & 2026 GGUF compatibility**: bundled GGUF loader patch now supports MiniMax H3 (video and image), newer 2026 architectures, and untagged native-keyed text-encoder GGUFs, plus a verified Model Hub entry for the MiniMax-H3-Image pDMD 2-step LoRA.
- **CivitAI Proxy URL**: optional HTTP, HTTPS, or SOCKS5 proxy setting in Settings used only for CivitAI API requests and model downloads.

### Prompt Assistant & Characters
- **Character memory on bundled local models**: Character Memory files now work with bundled natural-language models using tighter memory budgets and a review-before-save flow.
- **Custom server thinking-off & JoyCaption routing**: custom OpenAI-compatible servers can turn thinking off, and **Describe in words** automatically falls back to bundled JoyCaption when an external provider is text-only (with route indicator badges).
- **NovelAI V5 prompt caching**: static NovelAI V5 Enhance instructions are sent with Anthropic and OpenRouter prompt caching blocks.
- **Natural-language Yue sample & faster New chat**: prose-prompt architectures get a natural-language Yue sample character card, and clicking **New chat** in Enhance starts a fresh chat without a confirmation dialog.

### Gallery & Metadata Import
- **Near duplicates & Match strictness**: new **Near duplicates** perceptual-hash duplicate finder in the Gallery with a similarity threshold slider and **Select extras**, plus a **Match strictness** slider for character filtering and sorting.
- **SwarmUI metadata & quality-tag import fixes**: imports SwarmUI LoRA arrays (`loras`, `loraweights`, `loratencweights`), matches imported checkpoints and LoRAs to installed filenames, strips SwarmUI `//cid=...` suffixes in `<segment:...>` tags, scopes quality-tag stripping to what **Auto-apply quality tags** will re-inject, and improves `*illu` Illustrious checkpoint detection.

### Face Detailer & Maintenance
- **Sharper Face, Segment & Mask Detailers**: detailers preserve native crop resolution (up to 1536 px) instead of shrinking large crops down to **Guide Size**, use area downscaling and bicubic upscaling instead of bilinear, and raise default Face Detailer **Guide Size** to 1024 px and **Steps** to 15-20 for 1024 px+ non-turbo models.
- **Dependency updates**: updated Cargo (including Tauri 2.12.6, `jxl-encoder` 0.3.4, `ort` 2.0.0-rc.15), npm, and GitHub Actions dependencies.

---

## What's New in v2.4.4

### Fixes and maintenance
- **Enhance chat crash on Windows fixed**: sending a message in the Enhance chat window no longer crashes the app on Windows.
- **NovelAI quality tags with in-image text**: when a prompt includes a `Text:` lettering block (written by hand or created from quoted text on V5), MooshieUI omits `no text` from the appended Quality tags preset so it does not fight the lettering, and matches `text:` / `TEXT:` labels case-insensitively.
- **Model picker while ComfyUI restarts**: when ComfyUI is starting or restarting, the model picker waits for ComfyUI to list your models instead of showing download arrows and retries the model list automatically, so installed models no longer look uninstalled.

---

## What's New in v2.4.3

### Character Extract
- **More accurate on small local models**: Extract from prompt asks the prompt assistant for exact copies (low temperature, JSON replies) and checks the result against your prompt, so invented tags, quality and artist tags, and tags from another character no longer end up on the card. Only related saved characters are sent along.
- **Editable review**: what Extract found shows in text boxes you can fix before saving, a wrong match can be saved with Save as new, and a click outside no longer throws the review away.
- **NovelAI character boxes read directly**: with character boxes in use, each box becomes one character as written. The prompt assistant only names them, and Extract works without one.

### Prompt assistant
- **Bigger built-in models**: Qwen3-VL 8B, Qwen3 30B-A3B, Qwen3.6 35B-A3B and Qwen3.8 27B, offered only where they fit. Mixture-of-experts models too big for your GPU run with their experts in system RAM.
- **Bundled llama.cpp updated** to b12500, which the newest Qwen models need. Thinking is turned off per request so replies stay fast and in JSON.

---

## What's New in v2.4.2

### Fixes and maintenance
- **Comic page has its own model and settings**: the Comic page now has a Model and settings section with its own model, sampler and size, and no longer depends on (or is blocked by) the Generate page being in Video mode.
- **Faster startup with many models**: model file hashes are remembered between launches, and Model Hub hash lookups run one at a time, so startup no longer stalls (most visible in browser mode) and installed models show up without a restart.
- **Repeated character tags kept**: multi-character prompts keep tags repeated on purpose (like `long hair` for each character) when auto quality tags or Prompt Chunks are merged in.

---

## What's New in v2.4.1

### Fixes and maintenance
- **Enhance chat in a modal window again**: the Enhance chat moves out of the docked panel and back into a modal chat window. Applying closes it, and Enhance reopens the same conversation.
- **Faster long chats**: long Enhance chats show the newest 12 exchanges with a Show earlier button, and the gallery picker loads only while picking.

---

## What's New in v2.4.0

### Model architecture registry
- **One spec per model family**: model families are now declared once in a registry that drives detection, text encoders, VAE, extra model files, modes, sampling defaults and Model Hub downloads. Most of the families below moved onto it in this release.

### New and fixed models
- **Flux.2 Klein (4B, 9B, Base)**: Image Edit with up to 10 reference images, Flux.2 Klein 9B KV support, and the right defaults (4 steps at CFG 1 for distilled, 20 steps at CFG 5 for Base). Renamed Klein files are no longer mistaken for Flux.1.
- **Flux.1 from split files**: dev, schnell, Krea and Kontext now load T5-XXL and CLIP-L together, as ComfyUI does. Split Flux.1 images were silently degraded before.
- **SD3 and SD3.5 from split files**: CLIP-L, CLIP-G and T5-XXL load together, Stability's own release files work, and SD3.5 Large Turbo runs on its 4-step schedule. New Model Hub downloads for the encoders and GGUF models.
- **Stable Cascade**: now generates, with the official stage C plus stage B workflow for txt2img, img2img, hires fix and face fix. The stage B checkpoint downloads when missing.
- **Wan 2.x as an image model**: Wan 2.1, Wan 2.2 A14B (high and low noise experts) and Wan 2.2 TI2V 5B now generate stills with the umT5 encoder and the right VAE.
- **Kolors**: now generates, through a bundled ChatGLM3 loader node. No third-party node pack needed, and a Model Hub entry for the full set of files.
- **Ming-Image 0.1**: Design (txt2img, img2img, inpainting, Image Edit with up to 8 references, and a Transparent background option) and Layer.
- **MOSS-Image**: Image Edit with the MOSS-Image Edit LoRA and up to 4 references.

### Video
- **Your own LoRAs on MiniMax H3**: Video mode has its own LoRA list for community H3 LoRAs (orbit, character swap, camera motion, style). They stay on for retake and 2x refinement, and acceleration adapters are never applied twice.

---

## What's New in v2.3.51

### Comic pages
- **Enhance V5 for panels**: on a NovelAI V5 model, "Write prompts from beats" writes each panel by the Enhance V5 rules, and a new per-panel Enhance button rewrites one panel with the rest of the page as context.
- **Dialogue**: panels get a Dialogue field, one speech bubble per line, lettered on NovelAI. Whole-page mode letters all bubbles in reading order.

### LoRAs
- **One strength slider**: a single Strength slider now drives both model and CLIP strength, with a link button to split them again. The slider spans 0 to 2 in 0.05 steps, and double-click resets it to 1.
- **Custom trigger words**: each LoRA gets a Trigger words field (in the LoRA panel and on the LoRA gallery card). The text goes into the prompt when the LoRA turns on and comes out when it turns off. Works offline.
- **Collapsible LoRA Presets**: the presets section folds away and starts closed.

### Prompts
- **Right-click menu**: the prompt box now has Cut, Copy, Paste and Select all on right-click, and you can drag-select across highlighted tags.
- **Weights survive autocomplete**: accepting an autocomplete suggestion or a spellcheck fix no longer deletes the weight syntax around a tag (`-2::tag::`, `{tag}`, `(tag:1.2)`).
- **Enhance is now a chat**: Enhance (V5, general and H3) opens as a chat panel docked on the right instead of a modal, so the prompt box and Generate stay usable. The assistant can answer questions, revise an answer from your feedback, and keeps the conversation until you start a new chat. Answers apply with Replace, Append, Apply or Review.

### Models
- **Moody Moss Mix**: support for the MOSS-Image fine-tune, with its full 4K HD workflow rebuilt in MooshieUI and a matching preset.
- **Anima Style Reference: Art style**: a third method that takes a picture's palette, shading and texture without its subject. No downloads needed.
- **Qwen-Image 2.1 and Turbo**: detected correctly now (they were treated as Qwen-Image 1 and could not generate), with the right encoder and VAE, a Model Hub download, and Image Edit with up to 10 references. Turbo runs on its 8-step schedule.
- **MiniMax-H3-Image**: txt2img and Image Edit (up to 16 references) for the 33B model, with INT8 and W4A8 Model Hub downloads and the pDMD 2-step mode.
- **PixArt Sigma and Alpha**: now generate (they were only detected before), loaded split with the T5-XXL encoder and the right VAE, with the encoder downloaded when missing.
- **Krea 2 in Image Edit**: pick General Edit, Identity Edit or Style Reference under Edit LoRA, with 1 or 2 reference images.
- **Transparent backgrounds kept**: images with a real alpha channel now save with their transparency instead of being made opaque.

### Characters and NovelAI
- **Portraits use a character prompt**: on NovelAI V4 and later, the portrait maker puts the character's look in a character prompt and keeps framing in the main prompt.
- **MooshieUI marker on NovelAI PNGs**: NovelAI images saved as PNG now carry a small MooshieUI text chunk. The image bytes from NovelAI are untouched.

### Image Info
- **Stable field order**: fields show in the same order on every image, and a new button lets you hide and reorder fields.
- **LoRAs one per line**, with the weight in a coloured pill.

### MCP
- **NovelAI over MCP**, inside the Opus free window only, so it never spends Anlas.
- **Wildcards, saved characters, styles and chunks** by name in MCP prompts.
- **Edit and upscale** existing images, signed download links for full-size files, gallery boards and Eagle search.
- **Comics**: assistants can build comic pages over MCP.
- **Tunnel fix**: the Cloudflare tunnel only shows as running once it has actually connected, and explains a blocked port 7844 (VPN or firewall).

### Fixes
- Apple Silicon build check fixed for node packs that live in a subfolder (SnapRef).
- Apple Silicon build fixed for node packs pinned through a named constant (Krea 2 edit). This failure stopped v2.3.50 from publishing, so v2.3.51 carries all of its changes.
- Managed ComfyUI updated to v0.45.0.

---

## What's New in v2.3.49

### Comic pages
- **Comic page builder**: a new Comic page builds a page panel by panel. Pick from 15 layouts (1 to 6 panels) or split and resize panels yourself, with portrait, landscape or square pages, a gutter slider and right-to-left reading order for manga.
- **Two ways to generate**: "Each panel" makes one image per panel at the panel's own shape and crops them into the page. "Whole page" makes the page in a single NovelAI image (up to 6 panels).
- **Continuity**: describe your cast and page setting once and they are added to every panel. After each panel the tagger flags changed hair, eyes or setting, with a redo button. "Check story" flags contradictions between panels and "Write prompts from beats" drafts panel prompts from one-line beats.
- **Saving**: panel images go to the gallery as they finish, and "Save page" writes the assembled page with the panel prompts in its metadata.
- **Cleaner comic lettering**: Prompt Enhance (NovelAI V5) no longer puts speaker names or page headings inside speech bubbles. The words go in the `Text:` block and the speaker is named in the prose.

### Generation
- **Continuous generation**: a repeat button next to the batch stepper runs Generate again and again, for a set number of runs or until stopped, with an optional delay between runs and a "Stop on error" option. Random seeds and wildcards reroll each run.
- **Repeat-image warning (NovelAI)**: sending the exact same settings and seed as the last image asks for a second click first, so you don't spend Anlas on a duplicate by accident.
- **Finish chime**: Settings > Notifications can play a short sound when an image is ready.

### Prompts
- **File wildcards**: `__name__` picks a line from a file in the wildcards folder. Text, YAML and JSON files work, in the Dynamic Prompts layout, so existing packs drop in unchanged. A fixed seed repeats its picks, and "In order" walks a list one line per request.
- **Wildcards tab**: a new bottom panel tab to browse, edit, create and delete wildcard files, with click-to-insert tokens.
- **Line comments**: `//` comments out the rest of a line and Ctrl+/ toggles comments on the selected lines. Comments are greyed out and never sent.
- **Find and replace**: Ctrl+F and Ctrl+H open a find bar on the focused prompt box, with match case, next and previous, and Replace / Replace all.
- **Related tags**: select a tag and press Related in the prompt toolbar to see tags that go with it, from Danbooru and from your own gallery. Click a chip to add it right after the selected tag.

### NovelAI
- **Saved keys**: name and save several NovelAI keys in Settings > NovelAI and switch between them. With two or more saved, an account picker appears on the Anlas line.
- **Paid-through date**: the account panel shows when your subscription is paid through, and the Anlas line shows the days left.

### Gallery
- **Eagle export**: Settings > Connection > Eagle export sends images to Eagle, either automatically as they are saved or with an Eagle button in the gallery selection bar. Tags come from the prompt and the full prompt, negative and seed go in the annotation.

---

## What's New in v2.3.48

### Prompt chunks and styles
- **UC part for chunks and styles**: prompt chunks and artist styles can now carry UC tags that go to the negative prompt whenever they are used. This covers active chunks and styles, chunks used inline in a positive prompt (or in a NovelAI character's prompt, which sends them to that character's UC), style thumbnails, and the character Portrait maker, which shows picked UC as red pills under its negative box.
- **UC in export and import**: UC round-trips through .txt export and import, and saving a negative prompt block as a chunk now stores it as the UC.

---

## What's New in v2.3.47

### Setup
- **Live PyTorch download progress**: setup no longer looks frozen at 50% while the 2 GB PyTorch wheel downloads. The status line shows how much has downloaded and the speed, the bar moves from 50% to 72%, and the last three installer lines show under the bar during install.
- **Stall notice**: after 90 seconds with no new data the status says so, and the log names the usual causes (slow link, VPN, proxy, firewall, antivirus).
- **Longer network timeouts**: setup gives uv a 120 second HTTP timeout and 6 retries (unless you set your own), so a slow link no longer restarts the whole download.
- **Disk space check**: before a fresh PyTorch install, setup stops with a clear message when the install drive or uv's cache drive has under 6 GB free (2 GB for CPU and Metal).
- **Failure hints**: network failures and full disks now come with a hint under uv's error.

### Linux
- **apt and dnf repos**: Debian, Ubuntu and Fedora users can add the signed MooshieUI repo once and get updates with their normal system updates. See `docs/LINUX.md`.
- **Self-updates fixed for .deb and .rpm**: the in-app updater used to download the AppImage for these installs and then refuse it. It now gets the right package.
- **Package-manager installs**: when MooshieUI was installed from the apt, dnf, zypper or AUR package, the update banner and Settings > About show the update command instead of a download button.
- **AUR package coming soon**: `mooshieui-bin` is ready to publish once AUR account registration reopens. Arch users can use the AppImage meanwhile.

---

## What's New in v2.3.46

### Image editor
- **Built-in image editor**: the Edit button on the generation preview opens a full-screen editor whose saves keep the image's generation metadata. Layout and shortcuts follow Photoshop: move, crop with aspect presets, rotate, flip, image size, brush, eraser, clone stamp, eyedropper, rectangular and lasso selections, text, and up to 16 layers with opacity, 15 blend modes and layer masks. Undo and redo go back 30 steps.
- **Adjustments**: brightness, contrast, highlights, shadows, a tone curve, temperature, tint, saturation, vibrance, hue, sharpen, blur and vignette. They stay editable until you save, and can be saved as named presets.
- **Saving never overwrites**: Save adds a new gallery item, and Save as file writes a PNG with the same metadata embedded. Closing with unsaved changes asks first.
- **NovelAI images stay NovelAI images**: editing a NovelAI PNG keeps NovelAI's own PNG text chunks, so novelai.net still recognises the saved file.
- **Preview buttons**: Edit now shows its label, and Save and Copy are icon buttons with tooltips.

### Prompting
- **Spellcheck stays out of prose**: the tag spellcheck no longer runs for natural-language models (Flux, Krea, Qwen and similar), and inside tag prompts it skips lines that read as sentences.
- **NovelAI dialect**: in NovelAI mode the spellcheck knows V5 custom tags, quality toggle tokens, `artist:` tokens, `source#` / `target#` / `mutual#` prefixes, `-N::tag::` weights and the `Text:` block.
- **Fewer false flags everywhere**: common quality, year and score tokens (`masterpiece`, `very aesthetic`, `year 2024`, `score_9_up`, ...) count as known, and `{{tag}}` nesting is checked as the tag inside.

---

## What's New in v2.3.45

### NovelAI
- **Weight syntax kept as written**: prompts imported from NovelAI images keep `1.2::tag::` instead of turning into `(tag:1.2)`, in the prompt, undesired content and every character box. In NovelAI mode the base prompt and undesired content are sent exactly as typed.
- **Negative weights fixed**: `-1::tag::` in the base prompt or undesired content no longer loses its weight on the way to NovelAI. This includes the spans Enhance for V5 writes.

### Models
- **Picked VAE stays on split models**: a VAE you choose for Anima, Krea 2, Qwen, Flux 2 and other split models is no longer replaced on startup or reconnect, as long as it is installed and fits the model. This makes the Qwen-Image Sharp VAE usable on Anima and Krea 2. The default for Qwen-based models is now the stock `qwen_image_vae`.

### Desktop
- **External links open in your browser**: Open on CivitAI and about 20 other links (Model Hub, Animadex, artist pages, music sources) did nothing in the desktop app. They now open in the system browser.
- **Solid red Stop button**: the Stop button beside Generate is now solid red while a generation runs, like the mobile one.

---
## What's New in v2.3.44

### Characters
- **Yue sample character**: every user gets Yue once, on a fresh install or the first time an existing install opens this version. She is added for NovelAI and for each local tag model (Illustrious, SDXL, Pony, Anima, SD 1.5) with a face close-up as her picture. Natural-language models such as Flux get no card. Deleting her is remembered across synced devices, so she does not come back.
- **Card size slider**: the Characters tab header has a Card size slider, from 48 px (the old size, still the default) to 192 px. Bigger cards show more prompt lines. Saved per device.

### Gallery
- **Sorts can be undone**: Sort by Artist and Sort by Character show an Undo in their toast. For an earlier sort, Remove artist boards / Remove character boards deletes those boards and sends the images back to Unsorted, also with Undo.
- **Reset filters**: one button clears the search and every filter. Sort, grouping and view stay as they are.
- **Board row stays short**: past 10 boards the row shows the 8 largest plus the selected one, and More boards opens a searchable list of every board with its count.
- **Confirm for large deletes**: deleting more than 10 selected images asks first. Undo still follows.
- **Gallery opens without a freeze**: matching saved characters against every prompt no longer blocks the page. With 43 characters and 6,000 images, opening went from a 2.0 s freeze to 0.14 s, and the Character counts fill in once ready.

---

## What's New in v2.3.43

### Gallery
- **Multi-select with bulk actions**: every tile and Detailed View row has a checkbox. Shift+click selects a range, Ctrl/Cmd+click picks single images, Ctrl/Cmd+A selects everything the filters show, and group headers select a whole group. A bar at the bottom moves the selection to a board, sets rating, favourite or NSFW, compares two images, or deletes.
- **Undo for delete**: deleting from the gallery page removes the images at once and shows a 7 second Undo toast. Files only go to the recycle bin when the toast closes, and Undo restores board, favourite and rating marks. Originals in a linked folder still ask first.
- **Boards**: rename or delete a board beside the board filter (renaming onto an existing name merges them, deleting sends images back to Unsorted). A row of board chips above the grid shows counts, sets the filter, and accepts dragged tiles or the whole selection.
- **Arrow keys**: move a cursor through the grid, Shift+arrow extends the selection, Space selects, Enter opens, Escape clears. Works in Detailed View too.
- **Export selection (desktop)**: copies every selected image to a folder with metadata embedded, the same as Save to folder.
- **Repeats filter**: shows images generated more than once with the same settings, grouped per set, and Select extras picks every copy but the oldest.
- **Find saved characters**: images are matched to your saved characters by their prompt tags, with no model run. Adds a Character filter with counts, Group By Character, Sort by Character into boards, and characters listed in Detailed View.
- **Scan for characters**: images with no saved prompt (imports, stripped metadata) can be scanned with the built-in tagger so saved characters are found in them too. Works on the selection or everything shown, remembers what it already tagged, and can be stopped mid-scan.
- **Collapsible filters**: a Filters button folds the panel down to the search row and shows a dot when a folded filter is active.
- **Faster with large galleries**: the grid only keeps nearby rows on screen, and thumbnails are cached on disk (pruned past 1 GiB) instead of being re-encoded every time.

### Models
- **All-in-one Anima checkpoints generate**: Anima files with the text encoder and VAE baked in (such as ColdMilk Anima) are no longer refused as split-only.
- **Flux 2 previews no longer crash generation**: MOSS-Image, Flux 2 Klein and dev, and Ideogram 4 failed at the first live preview with "shape is invalid". The latent was being unpacked twice.

### Generation
- **Lock resolution holds**: a locked custom size is no longer overwritten by the Anima minimum size at generate time or by uploading an image edit reference.
- **Shorter CFG 1 warning in Advanced Mode**: one line with the full explanation in a tooltip. The full box is unchanged with Advanced Mode off.

---

## What's New in v2.3.42

### NovelAI Enhance
- **Table and object layouts hold up**: Enhance for V5 keeps scene objects and placement (`behind table`, `table in foreground`) in the base prompt as short tags plus one short sentence. Character boxes keep pose and side of frame only, clothing the object hides is left out, and the rewrite no longer adds tags like `opaque` or `not on table`, or puts an object the scene needs in undesired content. Existing answers are cleaned the same way.
- **Use memory notes switch**: a new checkbox in the Enhance options (V5 and general Enhance) turns memory notes off for one rewrite, so it works from the text and saved looks alone. It is ticked each time the modal opens.
- **Only applied rewrites join the session**: a rewrite you close without applying no longer becomes history for the next request, in V5, general and video Enhance. Undo takes the turn back out, and the session keeps the cleaned fields you applied rather than the raw answer.
- **Memory saved on Apply**: facts a rewrite learned are saved to character memory only when you apply it.
- **Better retries**: the V5 correction retry now edits the first answer instead of starting over, and keeps whichever attempt has fewer problems.
- **Review stays open on a backdrop click**: Cancel and Escape still close it. Escape with the gallery picker open closes only the picker.

### Prompt assistant
- **Safety check in every flow**: general Enhance and video Enhance now refuse the same minor plus explicit requests the V5 rewrite already refused.
- **Local fallback fits**: with local fallback on, session history is trimmed to fit the local model's context. Errors from the bundled llama-server now say why the request failed.
- **Model notes recover**: an empty notes verdict expires after a week instead of being cached forever, and notes are rewritten once per model for the new rules.
- **Custom endpoints get a 300 second timeout**, since long rewrites on local servers can take more than two minutes.

### NovelAI
- **V4.5 Full quality tags**: with Quality tags on, V4.5 Full now gets NovelAI's documented `location, very aesthetic, masterpiece, no text` instead of the V5 stack.

### Settings
- **Image to 3D description** names both methods (Pixal3D textured meshes and Gaussian splats).
- **Segmind key field hidden**: nothing uses a Segmind key yet, so the field only shows if one was saved earlier, with a note so it can be cleared.

### Security
- **SQLite update**: rusqlite 0.41 brings the bundled SQLite past CVE-2026-119375 (RUSTSEC-2026-0459).

### Docs
- README, docs index, scope, roadmap and contributor docs brought in line with the current app.

---

## What's New in v2.3.41

### NovelAI Enhance
- **Outfits stay in their own character boxes**: with two or more characters, an Enhance for V5 rewrite keeps every garment in one character box and leaves the base prompt to the scene, framing and a short placing sentence per character. It retries once if the base tag line repeats a box's clothing or hair. Each box also gets the other characters' distinctive garments added to its own undesired content (skipping anything that character wears), shown before and after in the review.
- **Placement and interactions**: rewrites name each character's side in both the base and the box, and add interaction tags (`source#`, `target#`, `mutual#`) when the prompt describes a hug, headpat or other interaction. Edit and session modes keep existing box outfits word for word unless you ask to change them.
- **Possible overlap chips**: the V5 review flags a clothing or hair tag the base shares with a box, or a garment two boxes share. Click a chip to keep the tag in that box only and add it to the other boxes' undesired content.
- **Isolate outfits**: a button in the review toolbar, the Enhance input stage and the Characters panel header (V5 models with two or more filled boxes). It cleans outfit and hair tags out of the base, adds each character's side from the position grid and fills the opposite-outfit undesired content, with no LLM call. Nothing changes until you Apply.
- **Similar bodies tip**: when two characters share a hair colour or body tags but wear different clothes, the review recommends opposite-outfit undesired content, with an Add button.

### Prompt assistant
- **Memory notes and ages**: memory writers now state a character's age as what it is ("an adult", "24 years old") instead of what it is not, so notes stop tripping the minors check. Notes already worded like "not a child or a teenager" or "no longer a child" no longer count as a minor.

### Fixes and maintenance
- **Setup torch install**: setup no longer fails with "Failed to acquire lock on the client cache" after 5 minutes while the CUDA torch wheel downloads over a slow connection. Setup's downloads also stop when MooshieUI closes, so a hidden download can't hold the lock for the next attempt, and a lock timeout in the setup log explains what to do.

---

## What's New in v2.3.40

### Prompt assistant
- **Fewer false minor refusals**: the check that refuses a minor paired with sexual content now reads only what you asked for, not your saved memory notes, and only refuses a clear minor word (child, kid, schoolgirl, an age under 18, a character saved as a minor) together with an explicit word. Suggestive words alone, or phrases like "minor changes" and "remove all sexual content", no longer trip it. When it does refuse, the message names the words that tripped it.
- **Minors rule toggle**: the V5 options row of NAI Enhance has a **Minors rule** checkbox (on by default). Turn it off if your provider refuses ordinary SFW school or family prompts because of the rule's wording; a minor with explicit content is still never sent.

### Fixes and maintenance
- **Update check**: the update check retries before giving up, and when GitHub can't be reached Settings says so plainly with an **Open releases page** button instead of showing the raw updater error.

---

## What's New in v2.3.39

### Fixes and maintenance
- **NovelAI braces**: `{}` and `[]` emphasis now reaches NovelAI as braces instead of being rewritten to a numeric weight, so prompts round-trip as typed. A weighted span whose text ends in a number (like `{{{year 2025}}}`) no longer makes NovelAI read the number as a new weight for the rest of the prompt.

---

## What's New in v2.3.38

### Character portraits
- **Neck-up filter**: a portrait now leaves out what a neck-up picture can't show (legwear, shoes, skirts, hands, poses, held items, full-body framing). What was dropped shows under the prompt as **Left out** chips; click one to put it back. It reads tag and sentence prompts in English, Japanese, Chinese, German, Spanish and Portuguese, and filters picked chunks too.
- **Expression box**: the portrait window has an **Expression** box, filled from the last portrait, the card's own expression tags or the character's usual expression in memory. The ✨ button asks the prompt assistant to pick one from memory or canon. Portraits no longer default to a blank stare.

### Character memory
- **Write with AI**: the Memory tab has a **Write with AI** button that drafts a character's memory files from canon, their prompt and an optional brief. You review the files before they are saved.
- **Better Remember**: Remember writes your note up as a proper entry, ties it to what the notes already say and reads the notes of other saved characters it names. Relationships go both ways: "Mumei is Miku's sister" also adds the matching line to Miku's memory.
- **Usual expression**: the expression used for a portrait is saved to the character's memory, so Enhance draws the same face.
- **Your version beats canon**: for gender-swapped, alternate or original takes on a known character, what you wrote wins over canon in memory writing, expression picks and Enhance.

---

## What's New in v2.3.37

### Saved characters
- **Memory files**: each saved character can keep short Markdown notes (personality, backstory, relationships, outfits) in the new **Memory** tab of its Edit window. **Remember** asks the prompt assistant to file a fact in the right note, and you review the change before it is saved. With an external LLM provider (Claude, ChatGPT, Gemini, Grok or a capable model on your own endpoint), Use, Update and Enhance read the notes when the scene calls for them, and Enhance saves lasting details it works out (for example a character's school uniform) with a **Saved to memory for next time** toast you can undo.
- **Full Edit window**: Edit now opens an app-wide window with **Details** (name, prompt, UC) and **Memory** tabs. Changes stay a draft until Save.
- **Portrait as the card picture**: the card's picture menu has a new **Portrait** option that renders a front-on, neck-up portrait of the character with the selected model, with optional artist tags, chunks and artist styles. NovelAI portraits are 1024 x 1024. The result becomes the card's picture, with Undo.
- **Names on the cards**: Characters tab cards show the character's name on its own line again, with the action buttons along the bottom.

### Generate page
- **Preview fits the image**: the preview takes the shape of the image or video it shows instead of a fixed square, so landscape and portrait results fill the free space.
- **Separate drawer for video**: image modes and Video each keep their own bottom drawer height and collapsed state.

### Fixes
- **Undo toasts work**: the Undo button on the Characters tab's toasts (Update, extract review) now shows up.

---

## What's New in v2.3.36

### LAN access from the desktop window
- **No more switching to browser mode**: the LAN section in Settings (the toggle, addresses, Windows Firewall, router forwarding and accounts) now shows in the desktop window too. With LAN access on, the app starts its web server on your network at launch and keeps the window open, so other devices can connect while you keep working in the app.

### NovelAI
- **Queued generations no longer time out**: NovelAI generations now run one at a time per account, in queue order, instead of all at once. A busy answer (429) is retried on its own with a short wait. Two different API keys still run side by side.

### Fixes
- **Cancelling Prompt Enhance stops it**: Cancel, Escape or clicking outside the Enhance window (general Enhance, Enhance for V5 and the H3 rewrite) now stops the request. The Enhance button no longer stays on its spinner, and a new Enhance no longer waits behind the old one.
- **One gallery save with several clients connected**: with two clients open in browser or LAN mode (for example a PC tab and a phone), each generation is saved once, with its settings, instead of twice.
- **Artist creator on phones**: the pick, switch and close buttons in the artist creator's image viewer are always visible on touch screens.

---

## What's New in v2.3.35

### Invisible watermark and fingerprint
- **Stripped images find their settings**: when an image you drop or open has lost its metadata (reposted, resized, screenshotted), MooshieUI now looks it up in your own gallery and restores its settings. The toast says **Restored ... from the watermark** or **Restored ... from a gallery match**.
- **Fingerprint (always on)**: every gallery save stores a perceptual hash in the gallery index. Nothing in the file changes.
- **Watermark (opt-in)**: new **Watermark** Off/On chips under **Metadata** hide an invisible ID in the pixels of every saved image (TrustMark, no visible change). The first use downloads about 65 MB. Off by default. NovelAI PNGs, 16-bit images, videos, images under 256 px and JXL saves are not marked yet.

### Generate page redesign
- **Mode bar and Layout menu**: the mode tabs, the Canvas Editor toggle and a new **Layout** menu sit in a bar above the preview. The menu can swap the panels, put **Everything on the left** or **Everything on the right**, or **Reset layout**. Every section header has an arrow to move it to the other side.
- **Prompt first**: a fresh install (or **Reset layout**) puts Model, Prompts and Dimensions on the left. Saved layouts keep their order.
- **Cards**: the side panels, preview and bottom drawer are separate rounded cards. The gaps between them are the resize handles, each with a small hide/show button.
- **New Generate footer**: a one-line Anlas row with a small allowance bar, a batch stepper (1 to 8), a Stop button while generating (click skips the current image, right-click cancels all), and the Anlas cost inside the Generate button.
- **Drawer**: the collapse button moved to the right of the drawer's tab row. Collapsed, the tab row stays visible and any tab opens it again.
- **Quieter panels**: help text moved into tooltips next to the control it describes, and picked options show as neutral chips so the accent colour is left for Generate, switches and sliders.
- **NovelAI 18+ pill**: V5 Full, V4.5 Full and V4 Full show an **18+** pill in the model picker, and the picker shows the model's name instead of its API id.

### Phone layout
- **New bottom bar**: Generate, Video, Gallery, Music and **More**, instead of eight overlapping tabs. **More** holds Artists, Characters, Scenes, Image to 3D, Model Hub, Settings, Interrogate, notifications, bug reports and the connection status.
- **Generate on phones**: generation tabs and Profiles, the mode switcher and the Canvas Editor toggle are in the header, and Prompt, Model, Library and Generate are always visible in a dock above the bar. Prompts come first.
- **Features phones were missing**: Image to 3D, Scenes, Interrogate, the Photopea editor, Make 3D from the gallery, artist "Insert tag" and local previews, and the startup and update notices.

### Fixes
- **Video and Image Edit with a NovelAI model**: the Video page and the Image Edit tab no longer disappear while a NovelAI model is selected. Video runs on ComfyUI as always, and a plain Image Edit run on NovelAI stops with a message instead of spending Anlas.
- **No raw HTML in error messages**: when NovelAI (or CivitAI, ElevenLabs, fal.ai, an LLM provider, xAI sign-in or a remote ComfyUI) answers with a web page instead of an API error, you now get one short sentence instead of a screen of HTML. A failed Anlas refresh keeps the last balance, shows a warning icon with the reason, and retries on its own.

---

## What's New in v2.3.34

### New models
- **MOSS-Image and MOSS-Image Base**: OpenMOSS's MOSS-Image works for txt2img and img2img. Files are recognised by name, CivitAI base model or their own tensors, and get Comfy-Org's defaults (25 steps, CFG 2.5, er_sde on simple, 1024x1024). It needs the Qwen3.5 9B text encoder and the Flux 2 VAE; a missing one downloads on its own, and generating with the wrong one stops with a message naming the right file. The Model Hub has quick links for the INT8 files.
- **ComfyUI v0.43.0**: new and updating installs get ComfyUI v0.43.0 (was v0.41.1), which MOSS-Image needs.

### Image to 3D (experimental)
- **Off by default**: the 3D page and the gallery's **3D** button now only show when **Experimental: Image to 3D** is on in **Settings > Appearance**. Results are often much rougher than the published examples.
- **Textured mesh with Pixal3D**: a new **Method** picker. **Textured mesh (Pixal3D)**, the new default, makes a solid `.glb` with baked colour, roughness and normal maps that opens in Blender, game engines and glTF viewers; save it with **Save .glb**. **Download Pixal3D** fetches its model files (about 10 GB in total). **Gaussian splat (Idol)** is still there.
- **Idol sampling**: Idol now uses its own reference settings (50 Euler steps, guidance 4). Saved 3D settings switch to the new steps and guidance once.

### Prompt Assistant
- **Reasoning effort**: a new **Reasoning effort** setting in **Settings > Prompt Assistant** for providers whose models think before answering: **Low** (default), **Medium**, **High** or **Model default**. Before, no effort was sent, so models such as Grok 4.6 and 4.7 thought at their slow default and often timed out as "unavailable".
- **Newer OpenAI and Claude models answer again**: OpenAI reasoning models and Claude Opus 4.7 and the Claude 5 models no longer get settings they reject, and thinking models get extra room in their answer budget and a longer timeout.

### Fixes
- **Stuck on "Preparing" after a crash**: if MooshieUI crashed or was killed while ComfyUI was busy, the next launch reused that ComfyUI and queued every prompt behind the stuck job. A ComfyUI left behind by a closed MooshieUI is now stopped and a fresh one started, unless **Keep ComfyUI running after app closes** is on. On Windows the managed ComfyUI now closes with MooshieUI however it exits.
- **High VRAM on 16 GB cards**: the High VRAM mode is only kept when the largest installed model leaves 6 GB free, for every model family (it used to check MiniMax H3 only). Its label now says **24GB+**.
- **Interrogate always shows Artists**: when no artist reaches the Kaloscope threshold, the Artists section now shows Kaloscope's closest guesses, unticked, to add with one click. When artist detection is off, it says so and offers **Turn on**.

---

## What's New in v2.3.33

### Image to 3D
- **New 3D page**: turn one picture of a character or object into a 3D Gaussian splat, back side included. Open **3D** in the navigation, or press **3D** on a gallery image. Drop, paste or choose an image, or pick one from the gallery, then press **Make 3D model**. It runs Idol by Speridlabs (Apache 2.0, a TripoSplat fine-tune) on ComfyUI's own TripoSplat nodes, so no ComfyUI update or custom nodes are needed. It needs about 7 GB of VRAM.
- **One-click model download**: **Download Idol** fetches only the missing files (about 3.8 GB when none are there) from Comfy-Org's ungated repackage. No Hugging Face token needed. On shared servers only admins and moderators can download.
- **Options**: **Remove background** (BiRefNet; turn it off for images that already have a transparent background), **Detail** from Draft to Maximum (131,072 to 1,048,576 Gaussians), and **Advanced** steps, guidance and seed.
- **Viewer**: a built-in WebGL 2 viewer. Drag to orbit, right-drag or Shift-drag to pan, scroll or pinch to zoom, double-click to reset. **Spin** turns the model on a turntable. Works in the desktop app and browser mode.
- **Library and export**: finished models are kept under **Your 3D models** in this browser, per account, like the music library. Rename or delete them, and export with **Save .ply** (the file ComfyUI made) or **Save .splat** for web splat viewers. Both open in SuperSplat, Blender add-ons and other Gaussian splat tools.

---

## What's New in v2.3.32

v2.3.31 was tagged but never published (its builds stopped on a new dependency advisory), so this release carries its changes.

### Prompting
- **LoRA keywords in autocomplete**: when a LoRA with trigger words is switched on, the prompt autocomplete lists its keywords at the top, marked with a **LoRA** badge (hover to see which LoRA). Picking one inserts it exactly as written, and in the main prompt it is removed again when you switch the LoRA off. Keywords come from the same list the LoRA gallery shows. Not offered in negative prompts. Turn it off with **LoRA keywords first** in **Settings > Autocomplete** (on by default).

### Fixes
- **Mature CivitAI models open on civitai.red**: **Open on CivitAI** in the Model Hub and the LoRA and checkpoint galleries now opens mature models on civitai.red, where CivitAI serves them, instead of a blocked civitai.com page. The Model Hub also accepts pasted civitai.red model links. Gallery links cached before this update switch over within 24 hours.

### Maintenance
- **Updater**: the Windows updater now uses zip 9, which removes a zip advisory that stopped the v2.3.31 builds.
- **Dependency audit before release**: the npm and Rust advisory audit the release build runs now also runs on dependency PRs, on main and once a day, so a new advisory is fixed before a release is tagged instead of stopping its builds.

---

## What's New in v2.3.30

### Performance
- **Lighter when idle**: MooshieUI now uses far less CPU and GPU while you are not using it. The tips carousel on the empty preview no longer redraws the page 20 times a second (about 7% of a CPU core down to under 0.5%), and after 2 minutes with no input, or while the window is hidden, all UI animations pause until you move the mouse or press a key.
- **WebView2 rests on Windows**: while the window is minimised the WebView is hidden, and while the UI is resting it asks WebView2 to use less memory.
- **Free VRAM when idle** (opt-in): turn it on in **Settings > Connection** and pick **Unload after** (5, 10, 15, 30 or 60 min). After that long with no generations, the managed ComfyUI unloads its models and frees memory, giving back VRAM and RAM. ComfyUI keeps running and the next generation reloads the model. Off by default; a ComfyUI you run yourself is never touched.

---

## What's New in v2.3.29

### Style Reference
- **Anima character reference**: **Style Reference** now works on Anima through the Anima Reference Adapter v2. From one reference image it keeps the character (hair, eyes, outfit and much of the art style), so the prompt only describes the scene. No character LoRA or name tags needed. Add a **Second character** image for two characters (placed on the right). On Anima the panel shows **Reference guidance** (default 4.5), **Colour correction** (APG recommended) and **End**, plus a one-click download of the adapter (183 MB; skip it and ComfyUI fetches it on the first run). Each step makes one extra model call at the default guidance, so generations take about twice as long; guidance 1 removes that cost. Anima TeaCache is switched off while the reference is on.

### Fixes
- **Style Reference file drops**: dropping an image file onto the Style Reference drop zone in the desktop app now loads it.

### Maintenance
- **macOS CI**: Dependabot PRs no longer run macOS validation, a new push cancels a PR's older macOS run, and Dependabot minor and patch updates come as one weekly PR per ecosystem. This keeps macOS runners free for release builds.

---
## What's New in v2.3.28

v2.3.27 was tagged but never published (its builds stopped on a new dependency advisory), so this release carries its changes.

### AI Assistants (MCP)
- **Connect from Claude and other cloud apps**: Claude's custom connectors (Claude Desktop, claude.ai, mobile) and ChatGPT connect from their own servers, so they need a public https address. Turn on **Cloudflare tunnel** in **Settings > AI assistants (MCP)** for a temporary address with no account needed (it changes each time MooshieUI starts), or enter **Your own address** for a named tunnel, Tailscale Funnel, ngrok or reverse proxy. Copy the **Connector URL** (it contains the token, so keep it private) and paste it under Settings > Connectors > Add custom connector in Claude.

### Prompt Assistant
- **Fallback models**: for API providers, list up to 4 more models in **Settings > Prompt Assistant**. They are tried in order when the main model times out, is rate limited or its server fails. A refusal is never retried on another model.
- **Fall back to the local model**: when no external model can answer, an installed local writing model answers instead (never DanTagGen, and without reference images).

### Interrogate
- **Describe in words**: a new panel writes a natural-language prompt (short or detailed) for the interrogated image, for Flux, Krea, H3 and other models that read prose rather than tags. Edit it, copy it, **Append to prompt** or **Replace prompt**. It uses your prompt assistant provider when it can see images, otherwise a local vision model.
- **New local vision models**: Qwen3-VL 4B Instruct (a writing model that also reads images, so Enhance reference images work locally) and JoyCaption Beta One (a captioner, preferred for Describe when installed) can be installed from the panel.

### Security
- **DOMPurify 3.4.17**: fixes three sanitizer bypasses (GHSA-cg2g-xh64-v4q7, GHSA-mrv2-3pqr-j5jr, GHSA-c6gr-qvv4-5v3f).
- **ctutils 0.4.4**: fixes non-constant-time comparisons (RUSTSEC-2026-0385).

---

## What's New in v2.3.26

### AI Assistants (MCP)
- **Local MCP server**: AI assistants such as Claude Code, Claude Desktop or Cursor can now generate images, check jobs and search your gallery through the Model Context Protocol. It is off by default; turn it on in **Settings > AI assistants (MCP)**. It listens on `127.0.0.1:3210` (port configurable), only accepts apps on this computer, and every request needs the token shown in the panel. Each model uses the setup from your last local txt2img run with it, so generations match what you would get in the app. See `docs/MCP.md`.
- **Music generation**: a `generate_music` tool makes YuE2 songs from a style, optional lyrics and a duration. Finished songs are saved as FLAC (with the planned ABC score) in the app's `music` folder.

### Interrogate
- **Image stays in view**: the interrogated image now shows uncropped beside the tags (above them on narrow screens), including for lightbox previews, model previews and clipboard pastes.
- **Detections on by default**: Kaloscope artist detection and saved character detection are on for new installs. Existing settings are kept.

### Fixes
- **Animadex characters open again**: characters with two or more LoRAs or a repeated tag (Ganyu, Remilia Scarlet) only outlined the card, and paging could leave the previous character's details on screen.
- **Browser-mode gallery thumbnails**: thumbnails are built off the async runtime, so a page of uncached thumbnails no longer stalls other requests.

### Security
- **eMudhra CA distrust**: setup now pins uv 0.13.4 and upgrades an older uv instead of keeping it, and the ComfyUI venv gets certifi 2026.10.19 or newer (checked in the background at launch). Both drop the compromised emSign root. rustls-webpki 0.103.16 and webpki-root-certs 1.0.10 do the same on the Rust side.

---

## What's New in v2.3.25

### Image Edit
- **Camera angle picker for Qwen Edit Plus**: a new **Camera Angle** section re-shoots the reference from another angle. Pick a direction (8 steps of 45 degrees), a height and a distance, and the matching shot phrase is added to the start of your prompt. When the Multiple-Angles LoRA is installed it is applied at 0.9 with its trigger word; otherwise only the shot words are sent. The LoRA can be downloaded from the panel (295 MB).

### Video
- **Custom Turbo LoRA picker no longer greys out**: with a LightX2V or PDD turbo preset stored, the Custom tier's **Turbo LoRA** picker was disabled even while Turbo was off, with no visible reason. It now locks only while Turbo is on, and says which preset set the file and how to pick your own.

### Interface
- **Sidebar runs full height again**: the generation tab strip moved from above the whole layout to the top of the main column, so the left sidebar starts at the top edge and the tabs line up with the main panel.

### Project
- **SECURITY.md**: report vulnerabilities privately to security@mooshieui.com or through GitHub private vulnerability reporting.

---
## What's New in v2.3.24

v2.3.23 was tagged but never published: its build stopped on new security advisories for two dependencies. Everything below ships in this release, plus the fix for those advisories.

### Security
- **rustls 0.23.46**: picks up fixes for four TLS advisories (RUSTSEC-2026-0346 to 0349), including a ServerHello downgrade and a pre-authentication memory spike.

### Models
- **FLUX 3 Image Klein**: the distilled Klein and Klein Base models are detected from their file names, CivitAI base model names and tensor keys, paired with the Qwen3-VL 4B encoder (shared with Krea 2) and the Flux 2 VAE, and get presets from BFL's model card (16 steps at CFG 1 for distilled, 50 steps at CFG 3.5 for Base). The Model Hub has quick links and INT8 downloads, and a missing encoder or VAE downloads on its own. The DiT comes from BFL's gated Hugging Face repo, so it needs a Hugging Face token.
- **Image Edit with up to 10 references**: Klein's Image Edit mode takes up to 10 reference images. The edit panel adds a slot at a time once you fill the first three.

### Generation Tabs
- **Tab strip always visible**: the tab strip now sits above the panels instead of appearing on hover, shows the current tab even when it is the only one, and the add button reads **New tab**.
- **Profiles**: a new **Profiles** button saves the current tab's settings under a name. Open a profile in a new tab or load it into the current one. Saving under an existing name updates it. App-wide preferences are left alone, and profiles sync per user.
- **Each tab keeps its own last image**: the preview now shows the last image generated in the tab you are on, and switching tabs switches the preview. An image that finishes in a background tab waits there instead of replacing what you are looking at.

### Prompt Assistant
- **Keep artists for the NovelAI V5 enhance**: a **Keep artists** checkbox keeps the artist tags from your current prompt in the rewrite, weights and emphasis included. Any the rewrite drops are added back at the end of the base tags.
- **Curate it keeps your aspect ratio**: applying Curate it no longer resets the size to 832x1216. It keeps your width and height, rounded to NovelAI's 64 px grid.
- **Fewer refused SFW requests**: the NovelAI V5 rewrite no longer sends its explicit vocabulary with every request, which made hosted providers (such as xAI) refuse completely SFW prompts that mentioned a child character. A minor paired with sexual or suggestive content is refused locally before anything is sent, and refusals from a provider now say so.

### Characters and Artists
- **Name extracted characters before saving**: Extract now opens a review first. Each new character gets a name field filled with the assistant's suggestion and a checkbox to leave it out, and characters that look already saved keep their Update, Save as variant and Disregard choices in the same dialog.
- **Sort and group favourite artists**: the Artists tab sorts favourites by date added, name or post count in either direction, and groups them by category or first letter with collapsible headers. Right-click a favourite to move it to a category, manage categories or unfavourite it. The Artist Gallery gains a Date Added sort while the favourites filter is on.
- **Favourites export fixed**: exporting favourites from the Artist Gallery can now write the file you pick.

### Interface
- **Modals open over the whole app**: dialogs opened from the bottom and side panels (character review, style and preset editors, NovelAI tools, settings dialogs and more) now open over the whole window instead of squeezed inside the panel.
- **Canvas color names**: the canvas color tooltip names colors properly instead of calling every color "Black".
- **LAN sharing in Settings search**: searching for lan, remote, ip or mooshieui.local finds the LAN section, and the `.local` address is listed even before the restart that starts advertising it.

### Video (H3)
- **No more stalls on 24 GB cards**: the High VRAM launch option is now dropped whenever the H3 model would leave less than 6 GB free (it used to need the model to fill 90% of the card), so the 20 GB INT8 model on an RTX 4090 no longer stalls before the first step.
- **Live preview works again**: H3's live preview stayed blank on ComfyUI v0.39.2 and newer. It now shows from the first step.

### Maintenance
- **ComfyUI v0.41.1**: new and updating installs get ComfyUI v0.41.1 (was v0.39.2), which FLUX 3 Klein needs.
- **Dependency updates**: Cargo, npm and CI action dependencies refreshed.

---

## What's New in v2.3.22

### LAN Mode
- **Copyable addresses and a mooshieui.local name**: the LAN section now lists `http://mooshieui.local:PORT` first, then this PC's network addresses, each with a Copy button. Addresses use the real port and scheme (including a fallback port or HTTPS), and VPN, VM and container adapters are skipped. If a device can't open the `.local` name (some Android phones and Windows PCs), use the IP address instead. After turning LAN access on, a note asks you to restart so the addresses become reachable.
- **Windows Firewall set up for you**: turning on LAN access on Windows checks the firewall and, if other devices would be blocked, adds an allow rule for MooshieUI after one admin prompt. The LAN section shows the firewall state, an **Allow in firewall** button if it is still closed, and a warning when Windows treats your network as Public. Public networks stay blocked.
- **Access from outside your home network (opt-in)**: a new **Allow access from outside your home network** toggle, off by default, asks your router (UPnP) to forward the port to this PC and shows the public address with a Copy button. The port closes again when you turn it off or close MooshieUI. The section warns that the sign-in page is then reachable from the internet, and explains when no router answers, the port is taken, or your router has no public address of its own.
- **Hardening**: admin commands that read or write files at a path sent by the client now only run from the PC running MooshieUI, so a stolen admin password can't be used to read or write arbitrary files.

### Desktop and Browser Mode
- **Saved data is shared between both modes**: saved characters, prompt presets, artist styles and favourites, LoRA presets, prompt history, notes, gallery boards, favourites and ratings, and settings saved in the desktop app now show up in browser mode and the other way round, even with both open. Data you already had in both modes is merged once on first start after updating, and a backup of the previous file is kept. Window layout, caches and generation tabs stay separate.

---

## What's New in v2.3.21

### Gallery
- **Search**: a search box over each image's prompt, model, LoRAs and file name. Quoted phrases match exactly, `-word` leaves images out, and the fields `neg:`, `model:`, `lora:`, `sampler:`, `scheduler:` and `file:` narrow the search. `seed:`, `steps:` and `cfg:` take `=`, `>`, `>=`, `<` and `<=`. The **?** button explains the syntax.
- **Favourites and ratings**: mark any image as a favourite or give it 1 to 5 stars, then filter by them or sort by rating. In the viewer, `1` to `5` set the rating, `0` clears it, `F` toggles favourite and `N` toggles NSFW.
- **NSFW filter and blur**: images are flagged as NSFW from prompt keywords (editable in Settings > Gallery, and can be switched off), and you can mark images by hand. Filter to show all, hide or only NSFW images. The optional **Blur NSFW** toggle blurs them in the gallery, the bottom strip and the image picker, and the viewer asks before showing one. Blur is off by default.
- **Linked folders (desktop)**: Settings > Gallery > **Linked folders** adds folders outside MooshieUI's gallery. Their images are indexed in place without copying and appear in the gallery with a source filter, thumbnails, metadata, copy and export. Deleting one asks first and sends it to the recycle bin.
- **Viewer follows the filters**: paging in the viewer now goes through the same filtered list the grid shows.

### Interrogator
- **Detect artists (Kaloscope 3.0)**: a new toggle in Settings > Interrogator, off by default. Each interrogation also scores the image with the Kaloscope 3.0 artist classifier (44,000+ Danbooru artists) and lists up to 3 artists above an adjustable threshold in the artist section. The 169 MB model downloads on first use.
- **Detect saved characters**: a new toggle in Settings > Interrogator, off by default. The prompt assistant checks which of your saved characters are in the image and shows them as chips above the tags. Picking one switches off the tags its saved prompt already covers, and Apply to Prompt inserts the character card. Nothing is added unless you pick one.

### Settings
- **API keys from environment variables**: under each API key field (cloud voice and video, NovelAI, CivitAI, the prompt assistant's external LLM), the owner can choose **Use an environment variable instead** and enter a variable name such as `FAL_KEY`. The key is read from the environment each time it is used and never written to disk, and a status line says which variable is read or that it is not set. Only the instance owner can use this.
- **Support MooshieUI**: a small card at the bottom of Settings > Help & Updates with **Support on Ko-fi** and **Sponsor on GitHub**, following the active theme. The About dialog has the same two buttons. **Hide MooshieUI branding** in Appearance hides the card.

### Maintenance
- **ComfyUI v0.39.2**: new and updating installs get ComfyUI v0.39.2 (was v0.37.0).
- **Dependency updates**: npm and Cargo dependencies refreshed, including the DOMPurify and source-map-js security fixes.

---

## What's New in v2.3.20

### Anime Scenes (new, optional, uses your own cloud keys)
- **Scenes page**: a new **Scenes** page turns a character into a short voiced, lip-synced anime clip. It is optional and only works with your own ElevenLabs and fal.ai keys. Every paid step shows an itemized cost confirmation first.
- **Cloud voice and video keys**: a new **Cloud voice and video** section in Settings stores ElevenLabs, fal.ai and Segmind keys, encrypted and per account. Keys are write-only in the UI and never sent to other clients.
- **Voice**: design a character voice with ElevenLabs Voice Design (three previews to pick from), then record the scene's lines as takes. Takes are cached, so the same take is never paid for twice; a new take is only made when you ask for one.
- **Video**: pick reference images from the gallery (character, location or a shot's framing), lay out the shot list, preview the plan for free, and render a Seedance 2.5 clip on fal.ai. The generated prompt is shown and can be edited before rendering. The clip lands in the gallery with a poster and the full scene recipe in its metadata, and an unfinished job resumes when you reopen the page instead of being submitted again.
- **Keyframes (optional)**: make a NovelAI V4.5 keyframe per shot from the character image with Precise Reference, to keep the character on model and the shot framed as described. The keyframe becomes that shot's reference.
- **Mouth map**: **Measure mouth timing** uses ElevenLabs alignment on each take so the video model knows exactly when the mouth moves. Each take is measured once and reused.
- **Finished scenes**: clips made on the page are listed under **Finished scenes**. A draft can be completed at 1080p with **Complete at 1080p** for up to seven days, and **Use my exact voice** makes a free copy with your recorded voice track in place of the model's speech.
- **Safety**: marking a character as a minor turns on stricter rules. Provider refusals are shown as they are and are never retried automatically.

### Saved Characters
- **Smart Use**: **Use** now has the prompt assistant work the character into your prompt (taking over an unnamed character or joining the cast, fixing count tags, folding in their undesired content). On NovelAI V4 and later it goes into a new character box. You review the change before it is applied. **Insert as is** keeps the old plain insert.
- **Update**: refresh a card from the current prompt, ignoring details meant for other characters, with Undo.
- **Duplicates and variants**: Extract no longer adds a character twice or silently overwrites one. When a found character differs from the saved card, a review asks **Update saved**, **Save as variant** or **Disregard**. Variants sit folded under their character, and can also be made with **Add variant** or **Variant of** in a card's menu.
- **Thumbnails and character references**: each card can have a picture (current image, upload or gallery). On NovelAI models that take a Precise Reference (V4.5 today), Use also attaches the picture as a character reference when a slot is free.
- **Copy to** another model, with the prompt assistant rewriting the card when moving between tag and natural-language models.
- **Export / Import** every saved character, for every model, as a JSON file. Import skips characters already saved.
- **V5 Enhance knows your characters**: naming a saved NovelAI character (full name, first name, surname or a close match) uses their saved appearance and avoid list. For a saved canon character, the review lists where your saved details differ from canon and lets you keep them or use canon.

### NovelAI
- **Precise Reference cost**: the Anlas estimate now adds the 5 Anlas NovelAI charges per Precise Reference per image, even on Opus. The Generate button and the Enhance window previously showed 0 Anlas on Opus for requests NovelAI billed.

---

## What's New in v2.3.19

### Generation
- **Settings tabs**: keep several full sets of image settings side by side. The tab strip sits at the top of the generate page and stays hidden until you open a second tab; collapsed, it shows a thin line per tab with the active one lit, and hovering the top edge slides the tabs down. **New tab** copies the current settings. The queue, gallery, canvas and app-wide preferences stay shared, and tabs are remembered across restarts. On desktop, Ctrl+T opens a tab, Ctrl+W closes it and Ctrl+Tab switches.
- **Saved characters**: a new **Characters** tab in the bottom panel. **Extract from prompt** has the prompt assistant find each character in your prompt (and NovelAI character boxes), with their appearance and the undesired content that applies to them, and saves them for the current model architecture. **Use** puts a character, with its UC, back into the prompt or a NovelAI character box.
- **Wrong model slot warnings**: picking a text encoder or VAE as the model, a model or text encoder as the VAE, or a model or VAE as the text encoder now shows a warning naming the file and the slot it belongs in, instead of failing at generation time.

### Prompt Assistant
- **One Enhance window**: Enhance and H3 Enhance now open the same window as NovelAI's V5 Enhance, and Compose is folded into it. Describe what you want or paste a prompt to rewrite, tick **Edit current prompt** to change what you already have, or leave the box empty to polish it. The rewrite is shown for review and nothing is applied until you choose.
- **Session follow-ups keep earlier details**: a follow-up in an Enhance session now revises the latest answer instead of rewriting from your newest message alone, so details from earlier turns stay unless you change them.

### NovelAI
- **Medium / High effort for V5 Full**: a new **Effort** setting under NovelAI options. Medium runs a distilled V5 Full (and its inpainting model) that NovelAI says costs about 40% fewer Anlas at comparable quality. Like NovelAI's own site, it fixes 14 steps, Euler Ancestral and the Heavy UC preset, with no CFG rescale and no custom undesired content. High stays the default.
- **Curate it**: a new option in the V5 Enhance window, off by default. When ticked, the rewrite is written for V5 Full, and applying it also switches to V5 Full with curated settings (Standard quality tags, Heavy UC, guidance 5, 25 steps, Euler Ancestral with Karras, 832x1216, High effort) and adds extra avoids to the undesired content. Undo restores your previous settings too.
- **Local refine problems are visible**: when the local refine pass needed an upscaler that was no longer installed, it silently saved the image without upscaling. A missing recommended upscaler is now downloaded before generating (a missing custom one stops with a message naming it), and a skipped or failed local refine shows a notification. The same check runs for Refine.
- **Krea 2 local refine settings**: the local refine pass now uses Krea 2's own sampling (Turbo: CFG 1, euler/simple; Raw: CFG 4, er_sde/sgm_uniform) instead of the generic defaults.
- **Anlas badge with Opus**: the Anlas cost badge no longer ignores an Opus subscription when the right panel starts collapsed.
- **No architecture badge in NovelAI mode**: the local model architecture badge is hidden while generating with NovelAI.

### Upscaling
- **Anima TeaCache with tiled upscale**: TeaCache could hand one upscale tile the result of a neighbouring tile, leaving noisy patches. Each tile is now only compared with itself.

---

## What's New in v2.3.18

### Krea 2
- **Uncensored mode with the refusal-reduction LoRA**: the uncensored text encoder panel under the Text Encoder picker is now **Uncensored mode**. Besides the abliterated (Heretic) encoder it adds Capitan01R's TextFusion refusal-reduction LoRA (v2.0 full rank, 2.6 GB) at strength 1.0. The encoder changes what Qwen3-VL-4B reads from your prompt; the LoRA retrains the TextFusion layers that pass it to the image model, so requested concepts get toned down less. The LoRA is applied automatically to Krea 2 generations only, never appears in your LoRA list, is skipped if you already have it enabled yourself, and is recorded in image metadata. **Download and turn on** fetches whatever is missing, and **Turn on** / **Turn off** switch the mode.
- **Upgrade notice**: if you set up the uncensored encoder in v2.3.16, a one-time notification offers **Download and turn on** for the LoRA. Progress shows in the download banner.

### NovelAI
- **Upscale works again, now 2x**: NovelAI retired the upscaler on its old API host, so upscaling failed with "API error (404): Cannot POST /ai/upscale". Upscale now goes to the image host with the same request NovelAI's own site sends. NovelAI's upscaler is now a V5 model that enlarges by **2x** instead of 4x, so the tab reads **Upscale 2x**. Prices and the 3MP input limit are unchanged.

---

## What's New in v2.3.17

### Model Hub
- **Sorting and filters work again**: sorting a CivitAI search by Most Downloaded, Highest Rated or Newest now actually reorders the results (CivitAI's text search ignored the sort, so results are now sorted in the app). The type, base model and format filters apply again, and a slow earlier search can no longer replace the results of a newer one.
- **Install location picker shows on top**: choosing where to install a model from the model details card opened the location picker behind the card, so it looked like nothing happened. It now opens above it.

### Style Transfer
- **Style Transfer runs again**: Style Transfer failed with a prompt validation error on current installs because the RFInversion node now requires two extra inputs. MooshieUI sends them with guidance left off, so results look the same as before (#763).

---

## What's New in v2.3.16

### Krea 2
- **Uncensored text encoder**: when a Krea 2 model is selected, an **Uncensored text encoder** panel appears under the Text Encoder picker. Krea 2 reads prompts through Qwen3-VL-4B, a chat model trained to refuse some requests, which can weaken or drop concepts in the image, not only NSFW ones. **Download and use** fetches an abliterated (Heretic) copy of the same encoder at the same fp8 precision (4.8 GB, DreamFast/Qwen3-VL-4b-Heretic-ComfyUI) and switches to it. Once installed, **Use uncensored encoder** and **Use standard encoder** switch between the two, and the choice is remembered across models and restarts. It cannot add concepts the image model itself never learned.

---

## What's New in v2.3.15

### Fixes and maintenance
- **Updates restart ComfyUI**: after an update, MooshieUI could reconnect to the ComfyUI still running from the previous version instead of starting a new one, so fixes to MooshieUI's own ComfyUI nodes only took effect after a manual restart. This is why the Krea 2 GGUF fix in v2.3.14 kept showing "Unexpected architecture type in GGUF file: 'krea2'" for some people. MooshieUI now restarts a ComfyUI left running by a different version.
- **Int8 Krea 2 GGUF files**: some Krea 2 GGUF files (for example the Civitai "int8" Turbo GGUF conversion) store raw int8 weights with separate scales, which failed with "Dequantization for I8 is not yet implemented". MooshieUI now converts these to the standard Q8_0 format when loading, at the same size. Files whose scales cannot be converted exactly still show the error; a standard Q8_0 Krea 2 GGUF works in that case.

---

## What's New in v2.3.14

v2.3.13 was tagged but never published (its macOS build failed), so this release carries its fix.

### Fixes and maintenance
- **Krea 2 GGUF files load**: Krea 2 GGUF files labelled `krea2` (for example the Civitai Turbo GGUF conversions and realrebelai/KREA-2_GGUFs) or `pig` (gguf-org/krea-2-gguf) failed with "Unexpected architecture type in GGUF file: 'krea2'". The ComfyUI-GGUF nodes only accept a fixed list of model types and Krea 2 is not on it, even though ComfyUI itself recognises the model. MooshieUI now adds Krea 2 to that list when ComfyUI starts, so these files generate normally. No reinstall needed.

---

## What's New in v2.3.12

### Krea 2
- **GGUF models show up**: `.gguf` diffusion models and text encoders in `models/diffusion_models`, `models/unet`, `models/text_encoders` or `models/clip` now appear in the model pickers. Before, ComfyUI left them out of its lists, so a Krea 2 Turbo GGUF (or any other GGUF) could never be picked. They need the ComfyUI-GGUF nodes, which MooshieUI installs during ComfyUI setup.
- **Turbo step picker**: Krea 2 Turbo models get a **Krea 2 Turbo steps** picker in the sampler settings with **8 steps**, **4 steps** and **2 steps**. Picking 4 or 2 downloads the matching community speed LoRA (418 MB) and sets euler / simple, CFG 1 and the step count. Picking 8 goes back to stock Turbo. The 2-step LoRA is a preview and can smear small faces and wide scenes.
- **Wulver**: Wulver, a Krea 2 fine-tune, is now detected as Krea 2 Turbo and gets the Turbo defaults (8 steps, CFG 1, euler / simple). Its `non_turbo` files get the normal Krea 2 defaults. The v0.5 FP8 Turbo file (12.8 GB) is a quick link in the Models Hub.

### Prompt Assistant
- **Prose for natural-language models**: Enhance and Compose now write full sentences for Krea 2, Flux, Z-Image, Chroma, Qwen-Image and similar models instead of danbooru tags, keeping names, counts and left/right placement. Tag upsamplers still write tags.

### Anima
- **Painterly textures**: the Anima recommended settings get a **Painterly textures (beta57)** toggle when the RES4LYF node pack is installed. It only changes the scheduler, so steps and CFG stay as they are.

### Gallery
- **Recycle bin**: deleting an image or video from the gallery now sends it to the Recycle Bin on Windows, the Trash on macOS, or the desktop trash on Linux instead of deleting it for good. If there's no usable bin, it falls back to a permanent delete.

---

## What's New in v2.3.11

### Gallery
- **Deletes stick**: deleting an image generated in the current session from the Gallery page now removes it from disk too. Before, it disappeared from the list and came back on the next launch. Deleting an image that is still saving waits for the save and then deletes it.
- **Touch screens**: hidden tile buttons no longer catch taps, so tapping near the edge of a tile opens the preview like it should. Touch screens get an **Actions** button in the corner of each tile that opens its action tray, and keyboard focus inside a tile shows the tray too. Fixes #736.
- **Delete confirmation**: one-off deletes (the tile button, list rows and both right-click menus) now ask **Delete this image?** first. The lightbox trash button and the bottom panel's selection bar stay one click for quick culling.
- **Lightbox culling**: the lightbox trash button moves to the next image (or the previous one at the end) instead of closing.

### Models
- **Models Hub window on screen**: opening a model in the Models Hub after scrolling down no longer puts its window off screen at the top of the list. Fixes #738.
- **AMD on Windows**: the ROCm install no longer fails to resolve torch, because the ROCm SDK, its libraries and torch are now installed in one step. This was checked against the package index but not yet on a real AMD Windows machine, so please report it if setup still fails. Fixes #730.

### Artists and LoRAs
- **Favourite artist previews**: favourite artist cards in the bottom panel now follow the preview image picked on the Artists page, with an **Image 1** / **Image 2** toggle in the toolbar and a flip button on each card.
- **LoRA trigger words**: turning a LoRA back on re-adds the trigger words that turning it off removed.

---

## What's New in v2.3.10

### NovelAI
- **Quality tags and Undesired Content presets now apply**: NovelAI does not apply these settings itself. Its own web client writes the tags into the prompt before sending, and MooshieUI never did, so neither setting changed any NovelAI generation. Both are now written into the prompt the same way the official client does it.
- **Light quality tags**: **Quality tags** is now a dropdown with **Standard**, **Light** and **None**. Light is offered on V5 models only.
- **Furry focus**: a new Undesired Content preset. Both dropdowns list only what the selected model supports, and saved settings keep their meaning.
- **PNG metadata**: quality and preset choices read back correctly from NovelAI images.

### Prompt enhancer
- **Enhance for V5 accuracy**: checked against NovelAI's documentation. The rewrite now uses the real V5 visual novel tags (`visual novel sprite`, not bare `sprite`), knows exactly which tags each Undesired Content preset already adds, and no longer writes `no text`, which the quality tags already include.

---

## What's New in v2.3.9

### macOS
- **Native Apple Silicon build**: every release now includes `MooshieUI_<version>_aarch64.dmg` for macOS 14 or later, with automatic updates. It is ad-hoc signed and not notarized by Apple, so if macOS blocks it, open it once, then use **System Settings > Privacy & Security > Open Anyway**. It passes the automated Mac checks but has not been tested feature by feature on real Macs yet, so please report anything that breaks. See `docs/MACOS.md`.

### Prompt enhancer
- **Persistent sessions**: the prompt enhancer now remembers the conversation. **Enhance for V5**, **Enhance**, **Enhance for H3** and **Compose** each keep their own session, so a follow-up such as "make it night" builds on the previous answer. Sessions survive closing the window and restarting the app. Start over with **New session** in the V5 and Compose windows, or with the ⟲ chip next to the Enhance button. When a session grows too long for the model, the oldest exchanges are left out automatically.
- **Local model context**: the bundled local model now runs with a 16k context so sessions fit, which takes roughly 0.7 to 1.7 GB more VRAM. When that no longer fits next to ComfyUI, the model runs on the CPU instead of slowing image generation down.
- **Leaner V5 prompts**: the V5 rewrite no longer restates what a character's name already brings (Momo Velia Deviluke already has pink hair), and puts something in Undesired Content only when it would otherwise appear. No more `chibi, mitten hands` in the UC of an ordinary character.

### Models
- **Anima fine-tunes**: Anima models other than Anima base no longer fail with "Split model text encoder type is still loading", and a fine-tune's own text encoder (such as `pieModelsAnima_cottage_txt.safetensors` next to `pieModelsAnima_cottage.safetensors`) is picked automatically. Fixes #725.
- **Anima Turbo and Aesthetic v1.1**: both are downloadable from the recommended models. Turbo keeps its CFG 1, 10-step settings, and Aesthetic no longer gets `score_*` quality tags.
- **Anima Light Lavender**: the community fine-tune (BF16 and MXFP8) is detected once its file is on disk, with its recommended settings and no auto quality tags.
- **Z-Image**: Comfy-Org filenames are recognised, the Qwen3-4B encoder and Flux VAE are paired correctly and downloaded automatically when missing, and an unrelated encoder or VAE is never substituted.
- **Style Reference**: the CLIP-ViT-H download link works again, and the file no longer needs renaming.

### Fixes
- **Stopping ComfyUI on Windows**: stopping or updating ComfyUI no longer fails with "Could not stop managed ComfyUI process", and the diagnostic log no longer reports a ComfyUI that has exited as still running.
- **Settings protection**: MooshieUI refuses to overwrite a finished setup with an empty configuration and keeps a last known good copy (`config.json.bak`). If the configuration is ever wiped anyway, it is restored on the next start instead of ComfyUI failing with "Python not found".

### Under the hood
- Tauri 2.12 and all of its plugins, updated together.
- Dependency and CI updates.

---

## What's New in v2.3.8

### Video
- **Live preview**: turn on **Live preview** in the video settings to watch a rough animated preview of the whole clip while H3 samples. The first time, it downloads the 23 MB taeh3 autoencoder into `models/vae_approx` with no restart. On a remote ComfyUI server, put the file there yourself.
- **PDD 8-step Turbo presets**: **PDD FL2VA · 8** and **PDD Ref2VA · 8** use Alibaba PAI's Parallel Decoding Distillation adapters for 8-step first/last-frame and reference video. The adapters are pinned and SHA-256 checked. TeaCache is skipped with these presets, and ComfyUI servers older than v0.35.0 get a clear message.
- **ComfyUI v0.37.0**: managed installs now use ComfyUI v0.37.0, which includes YuE2 natively.
- **Timeline stills mid-clip**: with **Use timeline** on in the first/last-frame workflow, a shot whose still starts partway through the clip is now pinned at that frame instead of dropped. This needs ComfyUI v0.34.0 or newer; how closely H3 follows a mid-clip anchor has not yet been measured on a GPU.
- **Retake part of a clip**: on a clip with a retained draft, **Retake or refine** now has **Retake a range**, which regenerates only the chosen seconds with a new seed and creates a new clip. The rest of the video and the whole soundtrack stay exactly as they were. The ComfyUI server needs v0.34.0 or newer and the updated MooshieUI nodes.

### Security and privacy
- **Browser and LAN mode hardening**: websites you visit can no longer send commands to a MooshieUI server running on your computer, and the server no longer serves files from outside its web folder. Automatic owner access now needs the app opened at `localhost` or an IP address on the same computer.
- **Per-account privacy**: in LAN mode each account sees only its own generated images, exports, model requests and browser settings. API keys and other secrets are sent only to the admin.
- **Safer roles**: moderators can install only MooshieUI's own node packs, and can no longer change the settings that decide what the host runs, which folders it uses or how the server is exposed. Moving the installation, changing the gallery folder and saving to arbitrary paths are admin-only. Regular accounts can no longer manage the local LLM, see host file paths or reconnect the shared ComfyUI connection.
- **Sign-in**: changing a password signs out your other sessions, and repeated failed logins from one address are slowed down.
- **Untrusted files**: malformed or oversized images, videos, NovelAI imports and archives are refused instead of freezing or crashing the app.
- **Verified downloads**: model downloads are checked for size, hash and format before use, and truncated files from earlier interrupted downloads are detected and downloaded again. Node packs, tools and Docker images are pinned to exact versions.

### Fixes
- **LoRA strength**: model and CLIP strength sliders now span -10 to 10, and you can click the value to type an exact number. Fixes #710.
- **Generation**: remote-mode LoRA and model lookups, Flux Redux and IP-Adapter weights, img2img and inpaint batch size, upscale tile overlap, Face Fix and segment detail conditioning and regional prompts all work correctly, and seeds up to 2^64 are accepted. Refine works while a run is paused, and Refine and regional inpaint no longer fail with style transfer on.
- **Video**: RIFE interpolation keeps the correct frame rate, and Anima TeaCache resets between runs.
- **Gallery and files**: saving an image twice creates a `_1` copy instead of overwriting it, Move Installation keeps the default gallery, and the gallery index follows gallery moves.
- **Connection and stability**: several races and deadlocks in the ComfyUI connection and queue are fixed, and the server binary stops cleanly when Docker or Kubernetes stops it.
- **Error reports**: the report dialog says that reports become public GitHub issues, previews what is sent and lets you leave logs out.

### Changes for self-hosters
- **Docker and Kubernetes**: the image now runs as user 10001. Existing `/data` volumes and `./models` folders from older images need a one-time `chown -R 10001:10001`; the container explains this and exits if they are not writable. A placeholder admin password now stops the container.
- **Tunnels and reverse proxies** on the same computer now need a login, and opening the server by machine name no longer grants admin automatically. Requests relayed with a forwarding header such as `X-Forwarded-For` are never treated as local. A proxy that rewrites the host name to `127.0.0.1` without adding one, as a bare nginx `proxy_pass` does, still looks local: add `proxy_set_header X-Forwarded-For $remote_addr;`, or turn off the new **Sign in automatically on this computer** setting in App Mode (`MOOSHIEUI_TRUST_LOCALHOST=false` on the headless server). It stays on until an admin account exists.
- **Usernames**: new LAN accounts use letters, numbers, `_` and `-`, up to 32 characters.
- **Custom LLM servers**: changing a custom server's host asks for its key again.
- **Pinned versions**: node packs, uv, SageAttention wheels and Docker base images no longer update on their own. SageAttention installs only for supported CUDA and PyTorch builds.

---

## What's New in v2.3.7

### Artist favourites and Style Creator
- **Save single artists to favourites**: when a Style Creator candidate contains one artist, **Favourite artist** saves it to Artists with the standard Miku preview. **Favourite both** saves both single-artist candidates. Combinations with multiple artists still save as Artist Styles with the generated image.
- **Favourite existing single-artist styles**: use **Favourite artist** in Artist Styles to add an older style's artist to Artists. The original style stays intact, and an existing favourite keeps its category.

### Video navigation
- **Video in primary navigation**: open Video beside Generate and Music on desktop and mobile. Generate returns to your previous image mode, and progress indicators follow the workspace doing the generation. Gallery actions such as **Make video** and **Add as video reference** continue into the Video workspace.

### Fixes and maintenance
- **Restore LoRAs from gallery images**: **Remix** and **Reuse Settings** restore available LoRAs with their saved model and CLIP strengths, including zero. Images made without LoRAs clear the current selection. Fixes #701.

---

## What's New in v2.3.6

### Music references, styles and comparisons
- **Find a reference song**: search by title, artist and version, review the matching catalog entry, and ask your configured Prompt Assistant for an editable style draft. Retrieved context and inferred musical details remain visible before Apply or Undo.
- **Import a song link for covers**: import public YouTube, YouTube Music or Dailymotion recordings. Spotify, Deezer and Tidal links look up song information and find an audio match on YouTube; listen to confirm the version. Required media tools install automatically on supported hosts. Imports are temporary, bounded to six minutes and 64 MiB, and do not start transcription automatically.
- **Auto style from audio**: analyze a recording or selected excerpt with a supported audio-input provider, review the description and uncertainties, and apply an editable style. Save reusable text-only style profiles and adapt them to another duration or vocal mode without re-uploading audio. Playing a song does not send it for analysis.
- **Instrumental intent and arrangement guidance**: empty Lyrics now requests instruments only in planning and generation. The Arrangement planner prototype turns ordered sections and approximate durations into editable style guidance. Scoped composition edits include before/after previews and preservation checks; these tools do not splice or repair rendered audio.
- **Better A/B listening**: match listening volume with local loudness measurements, compare generation settings and keep comparison notes. Original recordings stay unchanged; saved profiles and notes remain local to the current device and account.

### Prompt Assistant account sign-in
- **ChatGPT and Google accounts**: choose ChatGPT (subscription) or Gemini (Google sign-in) in Prompt Assistant settings. MooshieUI installs the pinned official companion, opens desktop sign-in and keeps credentials in its own app-data directory. Account quotas apply; these connections do not fall back to a paid API key.
- **Supported inputs and cleanup**: ChatGPT supports text and images; Gemini also supports music audio analysis when advertised by its companion. Agent tools are disabled, and cancellation, timeouts and shutdown stop owned companion processes. Browser clients use the account configured on their host. Existing local and API-key providers remain available.

### Video generation and retained drafts
- **Standard and Turbo methods**: choose Larryvrh or compatible LightX2V first/last-frame and reference presets with their matching steps, sampling and shifts. Existing VDN selections migrate to Standard; VDN is no longer offered.
- **Concise H3 motion guidance**: simple shots and Live2D requests use shorter prompts, preserve requested motion and endpoints, and avoid rigid blink schedules.
- **Experimental 2x refinement**: optionally retain an H3 draft, then choose Refine 2x from the saved clip to generate a larger version while preserving its audio. Retained tensors use additional storage on the original ComfyUI server and can be deleted separately. The learned upscaler and workflow pass CPU checks; full two-pass GPU quality and memory use remain unqualified.

### Gallery and maintenance
- **Refresh gallery**: discover externally added or restored files, remove missing persisted entries and reload changed metadata while preserving unsaved and in-flight results. Refresh does not rename gallery files.
- **Build and setup fixes**: resolve frontend type errors, clean up companions on browser-idle shutdown, deploy the complete H3 helper package in compatibility checks, and validate media prerequisites on Linux and macOS. Local caches and generated Linux/Nix state are ignored while shared build inputs remain tracked.

---

## What's New in v2.3.5

### Covers and composition tools
- **Cover a song**: transcribe a source recording with native ComfyUI SheetSage2, review its ABC melody, and generate a cover with new lyrics or musical direction. Choose which melody parts to retain and whether harmony can change. The audio encoder download and refresh flow now makes the installed SheetSage2 model available for selection.
- **Source length as the starting limit**: importing a recording sets Maximum length from its duration. Extend it afterward or use the source-length reset. This ceiling does not force the singer to follow the original lyric timing.
- **Plan and inspect scores before rendering**: generate and save an ABC score draft, check notes, bars and estimated duration, preview melodies, adjust tempo, and export MIDI or a printable SVG page.
- **Edit a composition with checked constraints**: ask the configured Prompt Assistant for reharmonization, transposition, tempo, structure or lyric changes. Review the proposed score, style and lyrics before applying them. Selected melody, rhythm, tempo, lyric and section constraints are checked against the original score.
- **Stronger music prompting**: style enhancement, lyric writing and composition editing use guidance adapted from the upstream yue2-music skill while retaining the existing assistant configuration and Undo safeguards.
- **Versions and listening comparisons**: create a version from a saved song, compare A and B with shared playback position or an excerpt loop, and export project ZIPs containing original FLAC, ABC, lyrics, style, settings, seeds and available generation receipts.
- **Candidates and advanced sampling**: generate 1, 2, 4 or 8 candidates sequentially, retain each attempt and resume pending candidates after a reload. Advanced controls expose semantic sampling and guidance; supported workers report score-planning and semantic truncation separately.
- **Review recognized lyrics and approximate timing**: optionally transcribe source and cover audio with xAI, then ask the configured assistant to explain the measured evidence. Saved reports retain playable timestamps and can be reopened. Recognition can fail on singing; this review does not judge musical quality or automatically repair sung timing.

### ComfyUI setup and connection fixes
- **Managed ComfyUI leaves other applications running**: new installs prefer port 18288 and can choose another free port. Existing port settings are retained. Restart and shutdown identify MooshieUI's own processes, including kept-alive instances, instead of stopping an unrelated process on the configured port.
- **Clearer model availability**: model choices follow the connected ComfyUI server's advertised filenames. Local files that the server cannot use are identified separately, stale results are discarded when connections change, and remote selections no longer trigger an ineffective local download.
- **More reliable Windows setup and updates**: setup can locate Git outside the inherited PATH or install a verified portable copy. Setup and update operations are serialized, and the pinned ComfyUI checkout is prepared before it is applied.

---

## What's New in v2.3.4

### Music studio
- **Generate songs with YuE2**: open Music to compose vocals and instruments from a style prompt and sectioned lyrics. Choose an INT8 or BF16 checkpoint, set a maximum length from 1 to 360 seconds, and use automatic melody/chord planning or an editable ABC score. Progress follows the song through composition, rendering and FLAC output. Desktop, browser and mobile layouts are included.
- **Write lyrics and enhance musical styles**: the buttons above Style and Lyrics use your configured local or external Prompt Assistant. Generate lyrics opens a popup for the topic, story, mood, perspective and language, and limits the draft using Max length. Use existing lyrics as context is unchecked by default and enables deliberate edits of a draft. Undo restores the previous text. Lyric length is a writing estimate; the audio limit can still cut a song short.
- **Song titles, library and playlists**: name songs before generation or edit their titles later. The Library lists songs with search, sorting, Play all and Shuffle, plus playlist creation, renaming and membership controls. Audio, titles, playlists and lyric timings are saved on the current device for each account; download FLAC files for backups or sharing.
- **Playback across the app**: a shared bottom player keeps music playing while you browse other pages, with previous/next, seeking, repeat and volume controls. The main player stays available in Create and controls the same song. Completing a new generation does not interrupt an already playing track.
- **Manual lyric timing**: choose Sync manually, mark lines as they start or enter timestamps, then save. Timed lyrics follow playback and let you jump to a line. Timing is manual and needs no speech model download.

### Runtime and fixes
- **Managed YuE2 setup**: managed installs, Docker and the macOS setup script use the tested ComfyUI source labelled v0.35.0 + YuE2. Existing managed installs can update and restart from Music, including plain v0.35.0 installations missing the native music nodes. Remote ComfyUI hosts need their operator to update and restart them. Music offers the official checkpoint downloads and shows hardware and model-license information.
- **Reference-image video generation**: the native H3 reference-image workflow no longer connects an unsupported audio VAE input. Audio decoding still uses the selected audio VAE.

---

## What's New in v2.3.3

### Fixes and maintenance
- **Animadex search includes less common characters**: results with fewer than 50 posts are no longer hidden, while duplicate aliases are still combined.
- **Character insertion preserves the scene**: inserting a character no longer automatically adds another girl or changes the composition. Replace character keeps existing subject counts and composition tags; Add character still explicitly increases the girl count. Appearance tags no longer introduce conflicting counts or solo tags.
- **INT8-Fast generation starts with a valid LoRA mode**: the loader now uses its supported default instead of a value that caused prompt validation to fail. Rejected sampler, quantization and other settings show the actual validation detail instead of incorrectly reporting a missing model.
- **Custom video sampling reflects Turbo behavior**: while Turbo LoRA is enabled, the Sampler and Scheduler controls show Turbo sampler and simple and are disabled. Turning Turbo off restores access to the saved sampler and scheduler.
- **Video memory guidance is clearer**: VRAM estimates now explain that they assume no CPU offloading and are not minimum GPU requirements. Custom models, system RAM and memory settings can change actual usage. Updated help text is included in all supported languages.

---

## What's New in v2.3.2

### Fixes and maintenance
- **NovelAI face detailing runs after the local refiner**: when local refinement or upscaling is enabled, faces are detected and repainted on the refined image, so the refiner no longer overwrites the finished face pass.
- **Oversized faces use one bounded crop**: face crops are resized to fit within 1024×1024 before the NovelAI request, then resized back and blended into their original area. Small faces still use Guide Size. The ceiling applies to imported settings and Allow paid crops; there is no tiled face pass.
- **More reliable post-processing**: the refiner keeps progress within the same generation and releases its GPU worker before face detailing. Failed face requests preserve the refined image and completed faces, and cancellation stops further requests. Cost-policy help now explains that Opus size/step limits still depend on the account and remaining allowance.
- **Documentation refresh**: the README, feature guides and wiki now describe current generation modes, pause/continue, NovelAI, style references, metadata handling and setup. Apple Silicon builds remain experimental pending physical-Mac qualification.

---

## What's New in v2.3.1

### New features
- **Pause and continue image generation**: choose **Pause at step** in Text to Image, inspect the preview, then continue with a different prompt, CFG, sampler or LoRAs. A final continuation can change the step count and scheduler. **Paint a correction** opens the paused preview in the inpaint canvas so masked edits can be blended into the remaining generation. Keep the pause to try another ending, or discard it to start fresh. ComfyUI only; upscaling and detail passes wait until sampling finishes. ([#692](https://github.com/Mooshieblob1/MooshieUI/pull/692))
- **Personal NovelAI keys for hosted accounts**: regular users and moderators can save and manage their own encrypted NovelAI API key. These accounts use their own credentials and never fall back to the host's key. The desktop owner's shared configuration remains separate, and moderators cannot read or replace that owner key through configuration updates. ([#691](https://github.com/Mooshieblob1/MooshieUI/pull/691))
- **NovelAI Face Detailer**: faces are detected locally and repainted with NovelAI or a local checkpoint. Choose a face prompt and crop-cost policy; each NovelAI crop streams its preview and progress. Face steps follow the main Steps setting until overridden, and notices explain skipped, partial or failed passes. New settings start at Confidence 0.4 and Strength 0.5. ([#688](https://github.com/Mooshieblob1/MooshieUI/pull/688), [#692](https://github.com/Mooshieblob1/MooshieUI/pull/692))

### Fixes and maintenance
- **NovelAI character references** are fitted to an accepted canvas with letterboxing, avoiding rejected reference requests. ([#687](https://github.com/Mooshieblob1/MooshieUI/pull/687))
- **NovelAI PNG metadata survives clipboard copying and face detailing**, retaining the original text chunks alongside post-processing information. Importing V5 images ignores the placeholder zero for undesired content strength while preserving meaningful values from older models. ([#689](https://github.com/Mooshieblob1/MooshieUI/pull/689), [#692](https://github.com/Mooshieblob1/MooshieUI/pull/692))
- **Reliable continuations** keep queued runs' pause histories separate, retain the original seed, apply the correct latent noise scaling for flow models, and preserve DPM2/UniPC noise boundaries. Switching to NovelAI does not carry ComfyUI pause state into a request. ([#692](https://github.com/Mooshieblob1/MooshieUI/pull/692))

### Experimental macOS builds
- **Native Apple Silicon candidates** use an ARM64 app and managed Python/PyTorch runtime for macOS 14 or later, with Metal checks, conservative unified-memory handling, and guards against unsupported CUDA attention and FP8 settings. Builds use free ad-hoc signing and are not notarized by Apple. ([#690](https://github.com/Mooshieblob1/MooshieUI/pull/690))
- **Mac installers remain experimental** while physical-Mac installation, real model generation and application-update qualification are pending. Candidate DMGs and checksums are available from the [macOS Native Validation workflow](https://github.com/Mooshieblob1/MooshieUI/actions/workflows/macos-native.yml); stable macOS downloads and automatic updates remain gated. See the [Mac installation and qualification guide](https://github.com/Mooshieblob1/MooshieUI/blob/v2.3.1/docs/MACOS.md).

---

## What's New in v2.3.0

### New features
- **Style Creator**: a new tab in the bottom panel that helps you find artist tag combinations you like. It draws random combinations from the Artists index, generates two of them on the same seed, and shows the pair in a full-app lightbox so you can compare them properly. Pick the one you prefer, Pick and edit to adjust the weights or add known artists before saving, Save both if you like them both, or Skip to draw again. Whatever you save becomes an Artist Style with that image as its thumbnail. Every combination you accept or reject is remembered, so the same set never comes back, including the same artists in a different order. Anchor artists pins one or more tags (typed, loaded from a saved style, or none at all) and varies only the extras around them; Artists per combination, Extra artists, Favourites only and Vary weights control the draw. Works in both ComfyUI and NovelAI modes, where the `@` artist sigil is omitted and a per round Anlas estimate is shown next to Start.
- **Artist Style thumbnails open full size**: clicking a thumbnail in Artist Styles opens the image in a lightbox that covers the whole app instead of being trapped inside the bottom panel. The saved gallery image is loaded at its full resolution rather than upscaling the small tile, and it falls back to the tile when the gallery entry is gone.
- **Generate a thumbnail for a style that does not have one**: styles with no thumbnail now show a Generate thumbnail button in Artist Styles, and a Generate button in the style editor. It renders one image using whatever prompt you currently have typed, with that style's artist tags applied on top, and saves the result as the thumbnail. Disabled while a generation is already running or when the style has no artists.

### Fixes and maintenance
- **NovelAI no longer rate limits the Style Creator**: NovelAI rejects two generations started at once with a 429, so the pair is now staggered, the second image starting after the first finishes. The panel says so in NovelAI mode rather than leaving you to guess why one side is waiting.
- **Start reopens a stopped round**: after stopping a round and closing the lightbox, pressing Start again did nothing. It now starts a fresh round.
- **The `artist:` prefix is dropped from outgoing NovelAI prompts**: Danbooru tags its posts with the bare artist name, so `artist:` is a search box filter the model was never trained on and it only spends tokens. It is now stripped from the base prompt, the negative prompt and every character prompt and undesired content field on the way to NovelAI. It is removed only at a tag boundary, so `artist name`, `artist_name` and `subartist:` survive, and `Text:` lettering is left alone. Your prompt box and the saved image metadata keep exactly what you typed.
- **Enhance for V5 stops leaving an unused character box behind**: asking for a one character scene with two boxes open rewrote box one and left box two standing, so the extra character still went into the image and looked like a duplicate. A box the rewrite drops is now shown in the review as a ticked row reading `before -> (empty)` with a removed chip, which you can untick to keep the box. The model is also told that returning fewer blocks is how a character is removed, rather than padding the count, and a returned `(empty)` placeholder is read as the blank it means instead of becoming a character box that renders the word.

---

## What's New in v2.2.8

### Fixes and maintenance
- **The comma before NovelAI `Text:` lettering is actually gone this time**: v2.2.6 fixed the sanitizer, but the step after it flattened the prompt again. Whenever a style preset, an Artist Style or a Prompt Chunk was active, the merge that adds their tags split the whole prompt on commas and rejoined it with ", ", so `1girl, rain,` followed by `Text:` on the next line still reached NovelAI as `1girl, rain, Text:, Mumei`. That is why it looked random: it followed the active style, not the prompt. NovelAI prompts now keep their layout through the merge, new tags are spliced in ahead of the `Text:` block (on a new line when the last line is a sentence), and the Rust side moves a `Text:` label that still arrives after a comma onto its own line as a last stop. ComfyUI prompts are merged flat as before.
- **Transparent BG no longer writes its tag into the lettering**: with a `Text:` block in the prompt, the `2.1::transparent background::` tag was appended after it and rendered as text. It now goes in front of the block.
- **Toggling an artist tag off keeps your prompt layout**: removing or replacing an artist from the artist gallery rebuilt the whole prompt as one comma list. Only the line holding that tag is rewritten now; every other line, `Text:` blocks and blank lines included, is left as written.
- **Enhance for V5 follows the V5 Full and V5 Curated prompting rules**: the rewrite no longer pads a quota of emphasised tags or a long undesired content list. BASE is a tag line plus a few natural language sentences with `high complexity` by default, emphasis is reserved for locking or killing a motif, UC is custom motif only and may be empty when the preset is on, and quality filler (`masterpiece`, `best quality`, `very aesthetic`) is dropped from every field. The normalizer now reorders digit-suffix artist names to the front of `n::...::` spans, turns em and en dashes in prompt fields into commas, rewrites a character box starting with `1girl` or `Character 1` instead of failing the review, and strips preset UC junk like `worst quality` and `lowres`. `Text:` lettering is left alone. Cached self-authored notes are refreshed once on the first enhance after updating.

---

## What's New in v2.2.7

### Fixes and maintenance
- **Imported images now actually change the resolution in NovelAI mode**: loading an img2img source highlighted the matching aspect ratio preset but left width and height at their old values, so the highlight and the request disagreed. The image's ratio is now applied at your current side length, exactly as clicking that preset would, so a 1024x1536 source at a 1024 side becomes 832x1216. Inpainting still adopts the image's exact size for the mask canvas, and a locked resolution ignores the import entirely.
- **Any aspect ratio in NovelAI mode again**: v2.2.5 limited NovelAI mode to NovelAI's own shapes, snapped typed ratios to the nearest one and inferred imported ratios the same way. That was too strict. All eight presets are back on every backend, typed ratios are kept as typed, and imported ratios are reduced to lowest terms. Only the 64px grid and the round-down area rule remain NovelAI-specific, so dimensions always land on the largest 64-multiple pair that stays at or under the current area.

---

## What's New in v2.2.6

### Fixes and maintenance
- **NovelAI `Text:` lettering no longer picks up a stray comma**: a prompt laid out as `Text:` on its own line followed by the words to render used to reach NovelAI as `Text:, Mumei`, so the comma was drawn into the image. NovelAI prompts now keep their line breaks on the way out (blank lines still separate one rendered string from the next); ComfyUI prompts are folded into commas as before.
- **Quality tags and the undesired content preset stop resetting themselves**: importing any NovelAI image (including the app's own gallery output) forced Quality tags off and the preset back to Heavy, and the import dialog defaults to importing settings, so the panel kept losing what you had set. The import now restores the Quality tags and preset the image was actually generated with, a clean import strips NovelAI's baked-in quality tags from the prompt, and an un-clean import turns the toggles off so the tags are not sent twice.
- **NovelAI img2img controls sit under the image**: Strength, Noise and the inpainting "Keep the area outside the mask" switch moved out of the NovelAI panel to directly under the image upload, in the slot the Denoise slider occupies for local models.

---

## What's New in v2.2.5

### New features
- **Settings sorted into categories**: Settings is now a sidebar of categories that each open their own page, instead of every section floating on one long masonry screen. The search box narrows the sidebar to matching categories, the category you were on is remembered, and on mobile the sidebar becomes a row of chips across the top.
- **OS completion notifications**: a new Notifications section in Settings with an enable toggle and an "only when the window is unfocused" toggle. Desktop uses the native notification plugin, browser mode uses the Web Notifications API. Fires when an image batch or video finishes and on generation errors. ([#659](https://github.com/Mooshieblob1/MooshieUI/pull/659))
- **Random prompt syntax**: `{a|b|c}`, `{2$$a|b|c}`, weighted options and nesting, expanded per generation from a random source seeded by the generation seed so results are reproducible. A dice badge, preview tooltip and reroll live in the prompt inputs. See `docs/RANDOM_PROMPTS.md`. ([#659](https://github.com/Mooshieblob1/MooshieUI/pull/659))
- **Bulk CivitAI scan**: one button in the LoRA gallery hashes every LoRA, checkpoint, diffusion model and embedding and fetches its CivitAI metadata into sidecar files, with progress, cancel and rate limit backoff. Already cached files are skipped unless you re-scan. Works in browser mode for staff accounts. ([#659](https://github.com/Mooshieblob1/MooshieUI/pull/659))
- **Queue panel**: a list icon on the Generate button opens a panel showing the running job and the pending jobs, with move to front, move up, move down, cancel, interrupt and clear pending. ([#659](https://github.com/Mooshieblob1/MooshieUI/pull/659))
- **Style Reference (IP-Adapter and Flux Redux)**: a new section for txt2img, img2img and inpainting that steers the output towards a reference image. Flux.1 dev, schnell and krea use the core Redux nodes; SD1.5, SDXL, Illustrious and Pony use IP-Adapter, installed on demand. Strength, weight type and start/end controls. Coexists with the Anima ReStyler style transfer section. See `docs/STYLE_REFERENCE.md`. ([#659](https://github.com/Mooshieblob1/MooshieUI/pull/659))
- **Make Admin for LAN accounts**: a desktop admin can promote a LAN account to admin (and revoke it again) from the account actions modal, so that account sees the shared desktop gallery from a phone or another remote client. Admin accounts get a badge in the LAN account list, and a token-authenticated admin can no longer change its own role, so a headless server cannot lock itself out. ([#661](https://github.com/Mooshieblob1/MooshieUI/pull/661), fixes [#660](https://github.com/Mooshieblob1/MooshieUI/issues/660))
- **ComfyUI-INT8-Fast loader (W8A8 and ConvRot)**: the model selector gains an INT8 toggle, a ConvRot sub-toggle, an install button for the node pack and a hint when an INT8 file is picked with the toggle off. Supported for Flux 2, Flux 2 Klein, Z-Image, Chroma, Krea 2, Qwen, Anima and Ideogram 4. INT8 on a GGUF file is refused with a clear message. ([#658](https://github.com/Mooshieblob1/MooshieUI/pull/658), fixes [#647](https://github.com/Mooshieblob1/MooshieUI/issues/647))
- **MiniMax H3 custom stack**: a new Custom tier in the H3 video stack lets you pick the diffusion model, text encoder, VAE, audio VAE, turbo LoRA, sampler and scheduler individually, with GGUF models routed through the GGUF loaders. ([#658](https://github.com/Mooshieblob1/MooshieUI/pull/658), fixes [#636](https://github.com/Mooshieblob1/MooshieUI/issues/636))
- **Custom WD tagger folders**: extra tagger model folders can be added and removed from Settings. Models are validated on load and unknown model ids error instead of silently falling back to the default. ([#658](https://github.com/Mooshieblob1/MooshieUI/pull/658), fixes [#617](https://github.com/Mooshieblob1/MooshieUI/issues/617))
- **Manual save mode covers video**: with manual save on, a finished video waits in the preview with a Save to Gallery button instead of being written to the gallery straight away, the same as images. ([#658](https://github.com/Mooshieblob1/MooshieUI/pull/658), fixes [#657](https://github.com/Mooshieblob1/MooshieUI/issues/657))

### Fixes and maintenance
- **NovelAI img2img and inpainting no longer fail with a 500**: the img2img and inpainting tabs upload their source through ComfyUI and keep the returned filename, and in NovelAI mode that filename was sent to NovelAI as the image itself, which it could not decode. Uploads are now read back, fitted to the requested size and sent as the base64 PNG NovelAI expects. The mask is scaled without interpolation so it stays a hard selection. A missing upload now surfaces as a clear app error before any Anlas are spent.
- **Imports never change your resolution**: loading an image into img2img (browse, drop, paste), dropping an image for a whole metadata import, and the NovelAI import modal's Settings pass used to overwrite width and height with the image's size. The resolution is yours: the image's shape is adopted as the aspect ratio at your current side length, so a 1024x1536 source at a 1024 side becomes 832x1216 rather than 1024x1536, and the source is fitted to that. Dropping an image onto the Dimensions section itself still applies its size, because that is you asking for exactly that, and inpainting still sizes the canvas to the image so the mask matches. Switching backends no longer recalculates the dimensions either; they only snap to the 64 grid for NovelAI.
- **Imported images set the aspect ratio, not raw pixels**: loading a 1024x1536 image into img2img showed 1024 : 1536 in the aspect ratio inputs instead of 2 : 3. The suggested ratio is now reduced and snaps to the nearest preset within a small tolerance on either backend, so a 1216x832 image reads 3 : 2. NovelAI mode accepts any aspect ratio; only the 64px grid and the round-down area rule are NovelAI-specific.
- **Send to inpaint uses the right canvas size**: inpaint imports use their own 4 MP cap instead of the 1 MP img2img cap, snapped to multiples of 8, and the canvas is re-initialised when the size differs. ([#658](https://github.com/Mooshieblob1/MooshieUI/pull/658), fixes [#648](https://github.com/Mooshieblob1/MooshieUI/issues/648))
- **Remote uploads behind a JSON-only proxy**: an upload rejected by a proxy that only forwards JSON now shows a message explaining the cause and the fix instead of a raw string, and the setup wizard warns when a remote server's proxy blocks multipart uploads. ([#658](https://github.com/Mooshieblob1/MooshieUI/pull/658), fixes [#649](https://github.com/Mooshieblob1/MooshieUI/issues/649))
- **Hardening pass**: path traversal guard for custom tagger folders, the default admin password "changeme" is refused at server startup, browser auth token storage reads and writes use the same storage, async webserver handlers no longer block on sync filesystem reads, Python nodes log exceptions instead of swallowing them, several dead browser-mode commands removed, a regional prompt schedule base-text bug fixed, unsaved videos kept as a list with a Discard button, and the Flux 2 scheduler dropdown locked. ([#659](https://github.com/Mooshieblob1/MooshieUI/pull/659))
- **Dev server no longer crashes on a Rust rebuild**: on Windows, Vite's file watcher tripped over the freshly linked Rust DLL under `src-tauri/target` and killed `npm run tauri dev` with an EBUSY error. The watcher now ignores `src-tauri` entirely.
- **Dependency updates**: log 0.4.34, flate2 1.1.10, uuid 1.26.0, open 5.4.2, marked 18.0.11 and konva 10.3.2. ([#651](https://github.com/Mooshieblob1/MooshieUI/pull/651)-[#656](https://github.com/Mooshieblob1/MooshieUI/pull/656))

---

## What's New in v2.2.4

### Fixes and maintenance
- **NovelAI Enhance shows its result**: after pressing Enhance in NAI mode the preview kept showing the original image. The preview's mode tracking re-ran whenever any result landed and snapped back to the last text-to-image output; it now only follows a real mode change, so the enhanced image appears as soon as it arrives.
- **Enhance remembers resolution and magnitude**: the Enhance modal now opens on the scale (1x, 1.5x, Max) and magnitude the last enhance was sent with, persisted across launches. Cancelling, upscaling or making variations does not overwrite them.
- **NAI quality tags and UC preset stay put**: quality tags default on and the undesired content preset defaults to Heavy, and whatever you set is kept. In browser and LAN mode a change made in the last couple of seconds before closing the tab could be lost to the debounced preference sync and overwritten by the older server snapshot on the next launch; pending preference pushes are now flushed when the page is hidden or closed.
- **Escape closes the right thing**: with the Enhance or Director Tools modal open on top of the lightbox, Escape closed the lightbox underneath instead of the modal.
- **Director Tools results follow into the lightbox**: a Director Tools run started from the lightbox now opens its result there, the same as Enhance.
- **Clearer remote prompt assistant errors**: a remote chat completion that fails now reports the underlying cause (TLS, DNS, timeout) instead of reqwest's generic wording, and vision requests get a 300s budget instead of 120s since hosted models routinely take longer on image turns.

---

## What's New in v2.2.3

### New features
- **Sampler guidance controls**: three new guidance options in Sampler settings. RescaleCFG rescales the guidance vector each step so v-prediction checkpoints stop blowing out contrast and saturation at normal CFG. NAG (Normalized Attention Guidance) applies the negative prompt inside attention, so it keeps working at low CFG and low step counts where ordinary CFG stops doing anything. APG (Adaptive Projected Guidance) splits the guidance update into direction and magnitude with eta, norm threshold and momentum controls, so a high CFG improves prompt adherence without oversaturating colors. APG is flagged as inert at CFG 1 or below rather than silently doing nothing.
- **DMD2 4-step preset for SDXL**: a single toggle that downloads the DMD2 distillation LoRA and switches the sampler to 4 steps, CFG 1, LCM and SGM uniform. Turning it back off removes the LoRA and leaves the sampler settings alone so you can restore your own. Pairs with NAG, which is the one guidance method that still applies a negative prompt at CFG 1.
- **Anima ReStyler image editing**: a new edit family that redraws the character from a reference image in the Anima style, at the reference image's own size. A Reference strength slider controls how closely the output follows the source, and a Drastic restyle option runs the original split-screen recipe (reference and blank canvas generated side by side, new half cropped as the output) for much stronger style changes at roughly twice the generation time. The Anima Edit LoRA downloads from within the app.
- **GMFSS frame interpolation**: GMFSS Fortuna is selectable alongside RIFE for both inline and post-hoc video interpolation. It is slower than RIFE but built for anime, with cleaner line art and flat shading and less warping. It comes from the same custom node pack as RIFE, so no extra install is needed, though it does fetch its own checkpoints on first use.
- **SeedVR2 upscaling**: SeedVR2 is available as an upscale method. It is a one-step diffusion restoration model that rebuilds real detail while upscaling rather than just resizing, with no denoise or step count to tune. Its model and VAE download from within the app.

### Fixes and maintenance
- **Running out of system RAM now reports itself properly**: when the machine had no free RAM left to pin (or the page file drive was full), generation failed with a raw `hostbuf_file_reader_read failed` in a generic error toast. That failure now has its own error with actionable advice, and it no longer gets mistaken for a VRAM problem, so the dialog stops telling you to lower your resolution when the fix is freeing system RAM or disk space. ([#641](https://github.com/Mooshieblob1/MooshieUI/pull/641), fixes [#619](https://github.com/Mooshieblob1/MooshieUI/issues/619))
- **Inline `@preset` tokens roll a random line again**: since v2.2.0 an inline `@preset:name` or `@[name]` token spliced every line of a multi-line preset into the prompt instead of picking one at random per generation, which broke prompts built on the older behavior. Multi-line presets roll one line again; single-line presets still insert verbatim, and pinning is unchanged. ([#643](https://github.com/Mooshieblob1/MooshieUI/pull/643), fixes [#642](https://github.com/Mooshieblob1/MooshieUI/issues/642))
- **Dependency updates**: konva 10.3.1, marked 18.0.10, dompurify 3.4.14, svelte 5.56.10, serde_json 1.0.151, uuid 1.25.0, open 5.4.1, and the docker/setup-buildx-action and swatinem/rust-cache CI actions. ([#623](https://github.com/Mooshieblob1/MooshieUI/pull/623)-[#631](https://github.com/Mooshieblob1/MooshieUI/pull/631))

---

## What's New in v2.2.2

### Fixes and maintenance
- **Fixed ComfyUI failing to start after an interrupted update**: updating ComfyUI moved the source to the new version before reinstalling its Python libraries, so anything that interrupted that install (a dropped connection, antivirus locking a file, a full disk) left the new ComfyUI running against the old libraries and it would no longer start. Worse, the app then reported ComfyUI as up to date, which hid the Update button that would have repaired it. An update now marks itself as in progress and only clears that mark once every step has succeeded, so a half-applied update is reported as an update still available and can be retried. ([#640](https://github.com/Mooshieblob1/MooshieUI/pull/640))
- **Fixed the wrong error dialog on a ComfyUI crash**: when ComfyUI started and then exited, the dialog said another ComfyUI was already running on the port and told you to close StabilityMatrix and kill stray python processes, none of which applied. Crashes now get their own dialog with a Repair and restart button that reinstalls ComfyUI's Python libraries for the installed version. ([#640](https://github.com/Mooshieblob1/MooshieUI/pull/640))
- **ComfyUI dependency install errors now include the actual cause** instead of a bare "Failed to install ComfyUI dependencies". ([#640](https://github.com/Mooshieblob1/MooshieUI/pull/640))

---

## What's New in v2.2.1

### Fixes and maintenance
- **ComfyUI updated to v0.34.0**: the bundled ComfyUI pin moves from v0.31.0 to v0.34.0, so fresh installs and the in-app Update ComfyUI action both target the current release. This also picks up ComfyUI's native support for Anima tunes with extra blocks, which means community checkpoints like Anima 2.9B load without any extra custom node. ([#638](https://github.com/Mooshieblob1/MooshieUI/pull/638))
- **Fixed the weekly ComfyUI compatibility check**: the check required the Anima TeaCache node but never deployed it into its test ComfyUI, so it had been failing since mid-August and holding the ComfyUI pin back. The app itself always installed the node correctly, so nothing was broken for users. ([#638](https://github.com/Mooshieblob1/MooshieUI/pull/638))

---

## What's New in v2.2.0

### New features
- **NovelAI as a second generation backend**: MooshieUI can now generate through the NovelAI API alongside ComfyUI, with your own API key. Supports NovelAI V4, V4.5 and V5 (including Curated), text-to-image, img2img and inpainting, per-character prompts and negatives, Precise Reference and Vibe Transfer, and the NovelAI-only sampling options (quality tags, undesired-content preset, Variety+, dynamic thresholding, guidance rescale). Anlas remaining, Opus subscription status and the Opus generation allowance bar are shown in Settings, with an option to pin a compact readout above the generate button, and the generate button shows the Anlas cost of the pending request. ([#618](https://github.com/Mooshieblob1/MooshieUI/pull/618))
- **Free-placement character positioning**: the old 5x5 grid picker is replaced by a Position toggle (Let NAI decide / Custom) whose Edit positions button opens a canvas drawn at the selected aspect ratio, where each enabled character is a numbered circle you drag anywhere. Arrow keys nudge in 5% steps, the panel is resizable, and characters sitting closer than NovelAI's own overlap threshold are flagged. Positions saved under the old grid load unchanged.
- **22 character slots on V5**: the character cap is now per model, 22 on NovelAI V5 and 6 on V4/V4.5, applied to the Add button, the Enhance character merge and metadata import.
- **Automatic Text: blocks on V5**: quoted text in a V5 prompt is auto-formatted into a trailing `Text:` block the way NovelAI's own frontend does it. Straight, typographic and CJK quote pairs are recognised, and a prompt that already carries a manual `Text:` line is left alone.
- **NovelAI Upscale, Variations and vision prompt enhance**: an Enhance button in the gallery lightbox and a matching context menu entry redraw an existing image at up to 3MP, generate variations of it, or upscale it, and the V5 prompt enhance can take up to four reference images. ([#633](https://github.com/Mooshieblob1/MooshieUI/pull/633), [#634](https://github.com/Mooshieblob1/MooshieUI/pull/634))
- **Director Tools in the gallery lightbox**: Director Tools now have entry points directly from the lightbox and the gallery context menu. ([#632](https://github.com/Mooshieblob1/MooshieUI/pull/632))
- **Transparent background toggle for NovelAI V5**: generate images with a real alpha channel on V5. ([#622](https://github.com/Mooshieblob1/MooshieUI/pull/622))

### Fixes and maintenance
- **Tagger model dropdown in Settings**: added a model picker in the Interrogator settings section so you can switch between WD v3-family taggers without editing config.json.
- **V5 costs are correct once the Opus allowance runs out**: NovelAI V5 is not covered by Opus unlimited, it draws from a timed generation allowance, so an empty allowance means a V5 generation costs real Anlas. The generate button badge, the Enhance modal and the free tags on the aspect-ratio presets now account for this. V4 and V4.5 keep the unconditional Opus discount.
- **V5 requests send `params_version: 4`**: V5 endpoints silently discard free-placement character centres from a version-3 request. The params version is now a per-model capability rather than hardcoded, and the prompt blocks carry the flag set the V5 reference implementations use (`legacy_uc` inside `v4_prompt`, explicit `use_coords` and `use_order` on the negative block). Requests carrying characters also log a one-line wire summary (model, params version, flags, centres, never prompt text) so placement behaviour is provable from the log export.
- **V5 Curated inpainting uses V4.5 Curated's model**: V5 Curated's own inpainting model is still training upstream and NovelAI's client substitutes V4.5 Curated's, so MooshieUI now does the same instead of requesting a model that does not exist yet.
- **Fixed the heartbeat watchdog shutting down the server in LAN browser mode**: the 120s idle watchdog was armed even when LAN mode was enabled. ([#620](https://github.com/Mooshieblob1/MooshieUI/pull/620))
- **Attention backend flag now reaches GPU worker processes**: the flag was applied to the main ComfyUI process only, so worker processes ran with a different attention backend than configured. ([#621](https://github.com/Mooshieblob1/MooshieUI/pull/621))

---

## What's New in v2.1.5

### New features
- **AMD ROCm-on-Windows PyTorch preview support**: setup now detects AMD GPUs eligible for AMD's ROCm 7.2.1 Windows preview (RX 9070/9070 XT, RX 9060 XT, Radeon AI PRO R9700, RX 7900 XTX, PRO W7900, RX 7700) and installs the matching Python 3.12 venv and ROCm/PyTorch wheels automatically, instead of falling back to CPU-only. Unsupported AMD models (including RX 7700 XT, which AMD's allowlist excludes) still fall back to CPU-only with an updated, more accurate warning message.

### Fixes and maintenance
- **Fixed a follow-up case of the v2.1.4 CPU-fallback crash**: the `--cpu` self-heal flag added in v2.1.4 was applied after the VRAM-mode flag (`--lowvram`/`--novram`/`--highvram`) instead of before it, and ComfyUI's argument parser treats those as mutually exclusive, so machines needing CPU fallback with a non-default VRAM mode still crashed on launch. The check is now applied before the VRAM-mode flag in both the main ComfyUI process and worker processes.
- **Fixed prompt-schedule builder forcing a non-empty "before" value**: the `<fromto[start]: before || after>` UI required both sides of the schedule to be filled in, even though the underlying syntax supports an empty "before" (e.g. `<fromto[0.2]: || after>`).
- **Fixed an intermittent crash when using prompt-schedule tags with artist tags**: TeaCache's step-reuse optimization compared conditioning-batch statistics across steps without accounting for `<fromto>`/`<from>`/`<to>`/`<range>` tags changing the batch size mid-generation, which could raise a `RuntimeError` when combined with artist tags like `<fromto[0.2]: || (@mitsu \(mitsu art\):1.00)>`. A batch-size change now resets TeaCache's reuse state instead of comparing incompatible shapes.
- **i18n sweep**: replaced hardcoded English strings with translated locale keys across the model picker, prompt inputs, style editor, Model Hub, Settings, Gallery, Animadex character explorer, and the Artist Gallery favourites exporter, so these strings now respect the selected language.

---

## What's New in v2.1.4

### Fixes and maintenance
- **Fixed ComfyUI crashing on startup with "Torch not compiled with CUDA enabled"**: when the installed PyTorch build has no GPU accelerator support (for example CPU-only installs, or AMD GPUs on Windows where ROCm isn't available), ComfyUI was launched without the `--cpu` flag, and its own startup code assumes CUDA is present, crashing instead of falling back to CPU. MooshieUI now checks the installed torch build at launch and automatically passes `--cpu` when no accelerator is available. ([#610](https://github.com/Mooshieblob1/MooshieUI/pull/610))

---

## What's New in v2.1.3

### Fixes and maintenance
- **Fixed setup failing on Windows profiles with an apostrophe in the path**: the uv/uvx and ComfyUI archive extraction steps built PowerShell commands by interpolating file paths directly into single-quoted strings, so a path like `C:\Users\Cole's Computer\...` broke the quoting and corrupted the command, causing setup to fail. Paths are now properly escaped before being passed to PowerShell. ([#608](https://github.com/Mooshieblob1/MooshieUI/pull/608))

---

## What's New in v2.1.2

### Fixes and maintenance
- **Dependency maintenance**: routine updates across Rust crates (`base64`, `futures-util`, `serde`, `tauri-plugin-dialog`, `ort`), npm packages (`@tauri-apps/plugin-dialog`, `dompurify`, `svelte`, `svelte-check`, `marked`), and GitHub Actions (`dtolnay/rust-toolchain`, `swatinem/rust-cache`, `docker/login-action`). No user-facing changes; each Rust crate bump was verified with `cargo check` against both the desktop and server build targets before merge.

---

## What's New in v2.1.1

### New features
- **Lock resolution across model swaps**: switching checkpoints normally resets width/height to that model's default resolution. A new lock toggle next to the resolution controls keeps your current width and height fixed through model swaps.
- **LoRA trigger words tracked and highlighted in the prompt**: words added via a LoRA's trigger-word chip are now tracked per-LoRA, highlighted inline in the prompt, and automatically removed if you disable or remove that LoRA.
- **Collapsible LoRA list**: the LoRA section in the model picker can now be collapsed, with the state remembered between sessions.

---

## What's New in v2.1.0

### New features
- **Option to disable gallery image auto-expiry**: gallery images auto-delete after 7 days as a disk-usage safety net for shared/public servers, but this left no way to opt out. Single-owner setups reached remotely (for example, a home PC over Tailscale) now have a **Never auto-delete gallery images** toggle in Settings > Gallery. ([#596](https://github.com/Mooshieblob1/MooshieUI/pull/596))

### Fixes and maintenance
- **Bumped pinned ComfyUI to v0.31.0**: the bundled custom nodes and the core node inputs MooshieUI's workflow builder emits were verified compatible with this release. ([#564](https://github.com/Mooshieblob1/MooshieUI/pull/564))

---

## What's New in v2.0.9

### New features
- **Generation time is now tracked for video, not just images**: the video output pipeline never recorded how long a generation took, so videos never showed a duration anywhere in the UI. Video prompts now get the same timing capture images already had.
- **"Show Generation Time" checkbox in the gallery**: a new toggle in the gallery toolbar displays how long each image or video took to generate directly on the grid and details view, instead of only on hover in the bottom panel.
- **Generation time shown in the lightbox**: opening an image or video in the lightbox now shows its generation time alongside the rest of its metadata.

### Fixes and maintenance
- **The "Videos generated this session" gallery tab wasn't populating**: newly generated videos never got added to the in-memory session gallery list, so the tab stayed empty even right after generating a video.

---

## What's New in v2.0.8

### Fixes and maintenance
- **Model downloads (e.g. the RDBT-Anima LoRA) could freeze mid-transfer with no error**: a connection that stalled after the server stopped sending bytes without closing the socket would hang forever, since the shared HTTP client had no read timeout, leaving the download progress bar stuck indefinitely. Chunk reads now time out after 30 seconds of silence, cleaning up the partial file and surfacing a clear error so the download can be retried.

---

## What's New in v2.0.7

### New features
- **TeaCache for Anima**: Anima generation now has the same TeaCache speedup already available for video. It skips the model's forward pass on steps where little changed since the last one, reusing the cached output instead. Small risk of softer detail, off by default. Toggle it under sampler settings when an Anima checkpoint is selected.
- **TeaCache for MiniMax H3 video**: video generation gets a TeaCache toggle for the MiniMax H3 pipeline, installing the required nodes and restarting ComfyUI on first use, matching the existing image TeaCache install flow.

### Fixes and maintenance
- **Looping video export used a flat 4-frame crossfade regardless of clip length**: a short loop got the same blend window as a long one, which could look like a visible jump-cut on short clips or an unnecessarily long fade on longer ones. The default crossfade now scales with clip length (roughly 8% of the frame count, clamped to a sane range) instead of a fixed 4 frames.
- **Discord's free-tier attachment limit was checked against the old 10 MB cap**: Discord raised the free upload limit to 20 MB; exported videos under that were being incorrectly flagged as over the limit. Corrected to 20 MB. ([#588](https://github.com/Mooshieblob1/MooshieUI/pull/588))
- **Prompt names containing `+` or `-` could collide with InvokeAI-style emphasis syntax**: a saved prompt name like `cat+dog` could be misread as emphasis weighting. Backslash-escaped `\+`/`\-` in prompt names are now preserved instead of being treated as emphasis markers. ([#589](https://github.com/Mooshieblob1/MooshieUI/pull/589))

---

## What's New in v2.0.6

### Fixes and maintenance
- **Intel Arc GPUs on the newer `xe` kernel driver reported 0 VRAM**: Battlemage/B-series Arc GPUs default to the `xe` driver on Linux, which VRAM detection didn't account for, so it silently corrupted hardware-tier recommendations. Detection now covers both the legacy `i915` and newer `xe` drivers.
- **Intel SYCL/DPC++ kernels recompiled from scratch on every ComfyUI XPU launch**: `SYCL_CACHE_PERSISTENT` defaults to off, so kernel cache persistence wasn't actually enabled for Intel Arc workers. It's now set explicitly, cutting repeat startup time.
- **Enhance, Compose, and prompt rewrite could hang on a stopped local LLM server**: if the configured Ollama or LM Studio endpoint wasn't running, requests would just fail instead of trying to start it. The app now makes a best-effort attempt to wake the server (`ollama list` / `lms server start`, 20s timeout) before giving up, skipped automatically if the endpoint is already up or not local.

---

## What's New in v2.0.5

### Fixes and maintenance
- **Video generation could fail with a raw ComfyUI error instead of an actionable one**: the pre-flight check for required MiniMax H3 nodes only ran when a timeline drove the graph (the vendored Director pack). The native, non-timeline video path (image-to-video and reference-to-video) had no equivalent check, so a ComfyUI install missing that node, or older than 0.30, surfaced a raw prompt-validation error. Both video paths are now checked before submission, on the desktop app and the LAN web server alike.
- **Linux release builds now build AppImage, deb, and rpm as separate steps**: isolates Tauri's per-format binary patching to its own process for each package type, matching how the Windows build already isolates to NSIS only.

---

## What's New in v2.0.4

### Fixes and maintenance
- **AppImage env leakage still reached some spawned processes**: v2.0.3 stripped the AppImage's bundled `LD_LIBRARY_PATH`/`LD_PRELOAD` from custom-node `git`/`pip`/`uv` calls, but the rest of the setup wizard (venv creation and repair, `nvidia-smi`/`rocm-smi` GPU probes), the video export subprocess, and the prompt assistant's local `llama-server` process still inherited it. Every process the app spawns on Linux now goes through the same AppImage-safe path.
- **Gallery picker could lag on open with a large gallery**: "Make video" and "Add reference" mounted every image in the grid at once, which stalled on galleries with thousands of images. It now renders a bounded window and loads more as you scroll, and thumbnails no longer eagerly start downloading before they scroll into view.

---

## What's New in v2.0.3

### Fixes and maintenance
- **Custom node installs could fail on the Linux AppImage build**: the bundled AppImage runtime leaks its own `LD_LIBRARY_PATH` and `LD_PRELOAD` into every child process, so `git clone` for a required custom node could link against the AppImage's bundled `libssl`/`libpcre2` instead of the system ones and abort with a version mismatch. Node installs now strip the AppImage-specific environment before spawning `git`, `pip`, and `uv`.
- **Wrong Wayland library picked up on Fedora-based distros (Nobara, RHEL, etc.)**: the search order for the bundled Wayland compatibility library checked `/usr/lib/` before `/usr/lib64/`, which is backwards on Fedora-family systems where `/usr/lib/` holds 32-bit compat stubs. That could preload a 32-bit library into a 64-bit process and produce a "wrong ELF class" failure. The search now checks the 64-bit path first.

---

## What's New in v2.0.2

### Fixes
- **Video generation now has a seed control**: video mode shared the same seed as image generation but had no way to see or change it, so a seed pinned earlier (metadata import, "Use Last Seed", or just a saved session) silently stuck to every video afterwards. Video settings now has the same seed field, "Rng" toggle and "Last" button as image generation.
- **Regenerating a video with unchanged settings could silently do nothing**: the video save node had no cache-bypass, so when every input matched the previous run (guaranteed by the seed bug above, or whenever a seed is pinned on purpose), ComfyUI's execution cache skipped the whole pipeline and the app was left showing the previous clip instead of a new one.

---

## What's New in v2.0.1

### New features
- **Pick video frames straight from the gallery**: "Make video" and "Add reference" now show up on the lightbox, the session hover bar, and the context menu for any still image, opening a gallery picker instead of requiring a file upload. A failed pick leaves whatever frame or reference was already set alone rather than clearing it.
- **Model Stack shows the whole H3 tier**: the Models view now lists every file a tier can use, both DiT variants included, with a per-file download row, instead of only the variant currently selected.

### Fixes
- **Video first/last frame distortion**: a first or last frame image whose aspect ratio didn't match the output canvas is now pre-cropped to the canvas before generation, instead of being squashed or stretched to fit.
- **Artist gallery: tags with no CDN preview are visible again**: 7,415 artist tags that exist in the vocabulary but never got a CDN preview image (15 percent of the total) were invisible in the style explorer. They now show as placeholder cards behind an opt-in toggle, with a "generate this preview yourself" action that renders the same recipe the CDN previews use, locally.
- **Server build**: `video_export.rs` and `video_interpolate.rs` referenced `tauri` outside a `desktop`-feature gate, which broke the server-only binary build and skipped publishing it in v2.0.0's release CI. Fixed, and `cargo check --no-default-features --features server` is now a blocking gate in the pre-commit and release checks so it can't happen again silently.

---

## What's New in v2.0.0

MooshieUI generates video. That is the whole reason this is a 2.0 and not another point release: everything below is new surface area rather than a change to how images work, and image generation is untouched.

### New features
- **Video generation**: a new Video mode next to Image, running the MiniMax H3 stack end to end. Write a prompt, pick a length and a shape, and the result lands in the same gallery as everything else, plays inline in the grid and the lightbox, and keeps its generation parameters like an image does. Two workflows to choose from: First / Last Frame, which is plain text to video when you leave both slots empty and guides the opening and closing image when you fill them, and Reference Images, which conditions on up to nine pictures at once. Everything the mode needs (diffusion model, text encoder and both VAEs) is downloaded on demand, and a quality tier picker chooses between NVFP4 at 12.5 GB for Blackwell cards, int8 or fp8 at 21 GB, and full bf16 at 40 GB.
- **A player built for looking at clips**: generated video gets a real player rather than a bare HTML5 element. Step a frame at a time, loop, change playback speed, go fullscreen, and read the current frame against the total. There is also a seam check, which loops just the last and first second so you can judge how cleanly the clip wraps before exporting it. The scrubber and the timeline are sized to be usable with a mouse rather than pixel-hunted.
- **Export to something you can actually post**: any clip exports to AVIF, WebP, GIF or MP4 from a popover that estimates the file size before you commit to it. AVIF is the smallest by a wide margin, WebP is the one Discord and other chat apps animate inline, GIF plays anywhere including old clients at the cost of much larger files, and MP4 is the only format that keeps the clip's audio. Smooth, Balanced and Max quality presets cover the common cases, with a Discord-safe preset for GIF, and the advanced controls expose frame rate, width, quality and loop handling. Loop fixes include trimming the duplicate seam frame, crossfading the ends together, and ping-pong. A Discord or Nitro size limit flags an export that will not fit before you try to upload it.
- **Frame interpolation**: RIFE doubles, triples or quadruples the frame count of a clip, turning 16 fps into something that reads as smooth motion without generating more frames from the model. It can run as part of generation or after the fact on a clip already in the gallery, so an existing result can be smoothed without regenerating it. Advanced knobs cover flow scale, fast mode and ensemble. Turning it on installs the nodes and a 20 MB checkpoint and restarts ComfyUI, which the UI says up front rather than after the click.
- **Turbo LoRA**: a distilled adapter that samples in 4 to 8 steps instead of 20, around five times faster, with motion that stays close to the full model and only the finest detail softening. The step count is adjustable, and the panel says what the current setting costs in speed and quality rather than leaving it to guesswork.
- **A shot-list timeline**: H3 understands multi-shot prompts, so the video panel has a timeline that lets you build one shot at a time instead of hand-writing timestamps into a text box. Each shot carries its own description, and the panel routes the whole list through the H3 Director node so the model reads it as the structured format it was trained on. The timeline strip collapses when you want the space back.
- **An H3 prompt guide built into the app**: H3 was trained on prompts written as labelled sections, not free prose, and a prompt written the wrong way produces noticeably worse video. A guide panel lays out the structure, the rules that matter most (timestamps, style across cuts, camera moves, dialogue, on-screen text), a full worked example and a copyable template, all reflecting your current frame count, frame rate and task type rather than a generic sample.
- **Multi-provider prompt assistant**: the prompt assistant can now talk to more than one backend, so writing an H3 prompt with model help does not depend on a single provider being available. It also accepts an image as input, so a picture can inform the prompt it writes.
- **Pixel budget slider**: video resolution is set as a pixel budget rather than a width and a height, in 0.1 megapixel steps, and the aspect ratio can be matched to an input image instead of chosen from a list. The panel warns when the current budget, length and model tier will not fit in the available VRAM, before the generation starts rather than after it fails.
- **Metadata in exported video**: exported mp4, avif, webp and gif files carry their generation parameters, so a clip shared out of the app and pulled back in still knows what made it. Clips already in the gallery from earlier builds get their metadata backfilled.

### Fixes
- **Frame rate is enforced on the backend**: the export popover computes its frame rate options in the frontend so the numbers update as you drag a slider, mirroring the same logic in Rust. If the two ever drifted, an export could be encoded at a rate that does not divide the source, which resamples on an uneven cadence and visibly judders with nothing to indicate anything went wrong. Rust now snaps the incoming rate against the source before encoding, so a correct request passes through untouched and a wrong one is corrected and logged.
- **Video generation works with `--highvram`**: the flag caused video generation to fail rather than use the extra memory it was asking for.
- **Input frame aspect ratio is respected**: a first or last frame image whose shape did not match the requested output was handled inconsistently, and the RIFE install path had its own set of failures on top of that.

### Maintenance
- **ComfyUI pin moves to v0.30.2**, which is where the H3 video nodes live.
- The H3 Director custom nodes are vendored into the app rather than fetched, so video generation does not depend on a third-party repository staying available.
- The Rust test suite grew to 187 tests. One gap worth noting: `cargo check` does not compile test blocks, so a broken test build could pass both the local gate and CI. Validation now runs `cargo test` as well.
- SCOPE.md covers video generation, so contributors have a written answer on what belongs in the app.
- Routine dependency updates.

---

## What's New in v1.9.2

### Fixes
- **Quantized models keep their fast kernels on more NVIDIA cards**: an int8convrot or int4 model could generate slower than the unquantized model it was made from (issue #520). comfy-kitchen, the package that provides those kernels, only enables its optimized CUDA and Triton backends on a PyTorch built against CUDA 13.0 or newer, and drops to plain eager kernels below that, where a quantized model really is slower than its base. Setup was installing the CUDA 13 build only for Blackwell cards and the CUDA 12.8 build for everything else, so on a 40-series or 30-series card the quantized path was always the slow one. Setup now installs the CUDA 13 build for every GPU CUDA 13 still supports, which is compute capability 7.5 and up, and keeps CUDA 12.8 for the older cards CUDA 13 dropped.
- **Existing installs are told when their PyTorch is too old for those kernels**: an environment keeps whatever PyTorch build it was created with, so an install made before this change stays on CUDA 12.8 until PyTorch is reinstalled. Setup now warns when that is the case and says to re-run it, and only on hardware where a newer build actually exists, so there is no advice to follow on a card CUDA 13 no longer supports.

### Maintenance
- The diagnostic report now stamps how old its ComfyUI log section is. That log is only rewritten when MooshieUI starts ComfyUI itself, so when the app attaches to a server that was already running, the contents can be from a much earlier launch on a different ComfyUI and PyTorch version, which is easy to misread as the current session.

---

## What's New in v1.9.1

### Fixes
- **Anima ControlNet works again**: since v1.9.0, turning on ControlNet with an Anima model failed with "required input missing: model_patch" (issue #522). ComfyUI v0.29.0 added its own `AnimaLLLiteApply` node under the same name as the third-party extension MooshieUI was installing, and ComfyUI always keeps its own version when two nodes claim a name, so the extension could never load while the app kept sending the older node's inputs. MooshieUI now builds the workflow around ComfyUI's built-in node and no longer installs the extension. LLLite weights move from the controlnet folder to the model patches folder on the next start, since that is where the built-in loader looks, so presets and already-downloaded weights keep working with nothing to reinstall. On a ComfyUI older than 0.29 the panel now says to update rather than offering an install that cannot help.
- **Logs can be read without saving a file first**: the desktop app can return the captured log text directly, the way browser mode already did, so grabbing a diagnostic dump no longer has to go through a save dialog.

### Maintenance
- The weekly ComfyUI compatibility check now verifies the inputs of the built-in nodes MooshieUI wires by hand, not just that those nodes exist. A renamed or reshaped input, which is what broke Anima ControlNet, now fails the check instead of reaching a generation.

---

## What's New in v1.9.0

### New features
- **Compare two images against each other**: a new comparison viewer for judging one image against another without opening them in a separate program (issue #517). Press Compare on any image to pin it, then pick a second image to open the viewer. Four ways to look at the pair: Slider drags a divider across the images, horizontally or vertically; Fade blends between them; Difference highlights only what changed, for spotting a subtle seed or CFG shift; and Side by side puts them next to each other. Both images zoom and pan together, so a detail stays aligned as you look closer: scroll to zoom, drag to pan, double-click to reset. The left and right arrow keys step image B through the rest of the gallery, holding Shift steps image A, so you can hold one image fixed and flip through candidates against it. Compare is reachable from the gallery grid and list, the lightbox toolbar, and the right-click menu on a freshly generated image.
- **WebP as a third save format**: alongside PNG and JPEG XL, images can now be saved as lossless WebP. It is smaller than PNG, and unlike JXL every browser, phone, and image viewer opens it directly, so it suits images headed somewhere outside the app. Generation parameters are stored in the file the same way A1111 stores them, as an EXIF UserComment, so exiftool, civitai, and the usual web UIs read them back, and Stealth Alpha metadata works too because the format is lossless. WebP has no 16-bit mode, so choosing it locks bit depth to 8-bit and the 16-bit button explains why. Saving a WebP out of the gallery keeps the original file rather than converting it.
- **Models load from whichever folder they are in**: a diffusion model (unet or DiT only) dropped into the checkpoints folder, or a full checkpoint sitting in diffusion models, used to fail at generation time because ComfyUI's loaders only accept files from their own folder. MooshieUI now reads the weights themselves to tell which kind a file really is, switches to the matching loader without asking, and loads the file by its full path. Misfiled models simply work, with no moving of files and no error to decipher. Quantized GGUF files are unchanged, since their loader comes from a third-party node that takes no path.
- **Fuller model information**: the model info panel now shows the preview thumbnail stored in the file, along with its date, implementation, SHA256 hash, the models it was merged from, preprocessor, encoder layer, and ModelSpec version. An architecture worked out from the weights rather than declared in the file is marked as inferred, and any remaining field the file declares is listed as-is, so nothing a model author wrote is hidden.

### Fixes
- **Prompts in Japanese, Chinese, Korean, or with emoji keep their metadata**: the standard PNG text chunk only holds Latin-1 characters, so a single CJK character or emoji anywhere in the prompt made writing metadata fail, and the image was saved with no generation parameters at all. Those prompts now go into the PNG format's UTF-8 text chunk instead, which the same tools read, so the parameters survive and can be sent back into the app. Reading metadata also picks up UTF-8 and compressed text chunks, so images written by other tools that use them are no longer treated as having none.

### Maintenance
- **ComfyUI pin moves to v0.29.0**, and the weekly compatibility check now also verifies that the quantization kernel package ComfyUI depends on is still pinned and importable, so a future version bump cannot quietly break quantized models the way it did before v1.8.1.

---

## What's New in v1.8.1

### Fixes
- **Models using newer quantization formats load again**: MooshieUI pins the ComfyUI version it installs and updates to, and that pin had fallen two releases behind. A model saved in a quantization format newer than the pin was not recognised, and generation stopped with a bare "int8_tensorwise" that gave no clue the installed ComfyUI was the problem (issue #511). The pin is now ComfyUI v0.28.0, which covers both int8_tensorwise and convrot_w4a4. Existing installs pick it up from Update ComfyUI under Settings > Performance.
- **An unsupported quantization format now explains itself**: when a model uses a format the installed ComfyUI does not know, the error names the format and tells you to update ComfyUI or choose a non-quantized version of the model, instead of showing the raw format string on its own.
- **Prompt highlighting stays lined up with the prompt**: the coloured pills behind scheduled prompts, and the clickable tag targets, are drawn on invisible layers sitting over the prompt box, and those layers could wrap their text at different points than the box itself. From the first mismatch onwards every highlight drifted, ending up a line down and well off to the side, and clicking a tag could land on a different one. The layers now mirror the prompt exactly, and highlights are positioned from measured text rather than from redrawn text, so they hold their place at any window width, font size, and display scaling. A tag broken across two lines now highlights as a single tag.

---

## What's New in v1.8.0

### New features
- **Image Edit mode**: a fourth generation mode alongside Txt2Img, Img2Img, and Inpainting, for instruction-driven editing of an existing image. Load a reference image, describe the change in the prompt ("make the sky purple"), and the model edits that image instead of generating from scratch. Three model families are supported, all using stock ComfyUI nodes with nothing extra to install: Qwen Image Edit and Flux.1 Kontext take a single reference image, and Qwen Image Edit Plus takes up to three so you can combine subjects from separate pictures. The reference slots accept drag and drop, paste, or file browse, and work in both the desktop app and browser mode. The mode picks up the right workflow automatically from the loaded model, and warns when the selected model cannot edit images.

### Fixes
- **Searching inside Favourites no longer escapes the filter**: in the artist gallery, turning on the Favourites filter and then typing a search returned matches from the entire artist index rather than only favourited artists, which made the filter look broken. Search now runs within whatever filter is active. It also searches the full favourites list rather than the capped result set the index returns, so a favourite that ranks low globally still shows up.

### Improvements
- **Categorising an artist is now discoverable**: assigning artists to categories was only reachable by right-clicking a card, with nothing on screen to suggest it. Uncategorised cards now show a dashed "+" chip in place of the category dot, the category filter bar has a "New category" button, and a short hint spells out the right-click action.

---

## What's New in v1.7.7

### Fixes
- **Artist gallery images now load on Linux**: the artist gallery serves its preview images as AVIF, which Windows and macOS decode natively but the Linux webview (WebKitGTK) is usually built without support for, so every thumbnail showed as a broken image (issue #507). The app now detects that at startup and, only on the affected webviews, decodes the images itself in WebAssembly and converts them to a format the webview can draw. Converted images are cached, so the work happens once per image rather than once per view. Windows and macOS are unaffected and keep loading images exactly as before.

---

## What's New in v1.7.6

### Fixes
- **Large seeds are preserved exactly**: ComfyUI seeds use the full 63-bit range, but the app carried them as JavaScript numbers, which only hold 53 bits precisely. A seed like 8173306563118891294 was silently rounded, so reusing it from an image's metadata, remixing, or building a regional inpaint chain reproduced a different image than the one it came from. Seeds are now carried as exact decimal strings from the seed box all the way to ComfyUI and back, so any seed round-trips faithfully. The seed field accepts the full range, and settings saved by an older version load unchanged.
- **Gallery search reads MooshieUI's own seed, steps, and CFG**: the gallery index expected these values as numbers, but MooshieUI writes them into image metadata as strings, so pictures generated in-app were indexed with no seed, steps, or CFG and did not turn up when filtering the gallery by those fields. The index now reads either form.

### Improvements
- **A one-time hint points to the relocated Interrogate button**: the Interrogate tool moved from the panel list to the sidebar in an earlier release, and returning users could not find where it went (issue #488). A small dismissible bubble now points at the sidebar button; opening Interrogate once, or closing the bubble, hides it for good.

---

## What's New in v1.7.5

### Fixes and maintenance
- **Generation mode labels no longer wrap in narrow panels**: the mode switcher labels read "Text to Image" and "Image to Image", which broke onto a second line when the generation panel was sized narrow. They are now the standard short forms "Txt2Img" and "Img2Img" in every language (Chinese already used compact forms and is unchanged).
- **Combined prompt toggle joins the prompt action row**: the button that switches between separate positive and negative boxes and the single combined box sat by itself above the prompt. It now shares a row with the Enhance, Compose, and Regional prompt buttons.

---

## What's New in v1.7.4

### New features
- **Move a model to a different category in the Model Manager**: the Move option only listed other folders inside the model's own category, so a checkpoint that really belonged in the diffusion models folder (a bare DiT with no built-in text encoder, for example) could not be relocated from inside the app. Move now shows every category as its own destination group, so you can send a file from Checkpoints to Diffusion Models, LoRAs, VAEs, or any other category in one step.
- **Download to the Diffusion Models folder from the Model Hub**: the direct URL download picker had no Diffusion Model target, so a DiT-only checkpoint downloaded by URL landed in Checkpoints where it could not generate. Diffusion Model is now one of the download categories.

### Fixes
- **A model's weights now override a misleading filename**: an architecture read from the tensor structure was only used to fill in a family that was still unknown, so a file whose name disagreed with its contents (an SDXL model named like a Flux one, say) kept the wrong family along with the wrong sampling and latent settings. When the weights clearly identify a different architecture than the name suggests, the weights now win.
- **GGUF models are detected from their header**: quantized GGUF files were never inspected structurally, so their family came from the filename alone. Their header architecture and tensor names are now read the same way safetensors are, so a renamed GGUF still resolves to the correct model family.

---

## What's New in v1.7.3

### Fixes
- **Models are now recognized from their weights, not just their filename**: architecture detection compared tensor names without accounting for the container prefix that checkpoints actually store them under. Anima keeps its weights under `net.`, so it was not detected at all, and Wan 2.1 and Flux keep theirs under `model.diffusion_model.`, so both were misread as SD 1.5. Detection now strips that prefix the way ComfyUI does and identifies Anima, Cosmos Predict2, Wan 2.1, Flux, Qwen-Image, SD3, SDXL, and SD 1.5 from their weights no matter what the file is named.
- **Anima picks the right text encoder**: Anima ships with no embedded metadata, so once structural detection failed there was nothing left to identify it. The family fell back to "unknown" and the text encoder fell back to whichever one happened to be installed first, which is why an Anima FP8 build could load a completely unrelated encoder. Anima is now detected by its Qwen3 adapter regardless of filename, and if no Qwen3-0.6B encoder is installed the recommendation is left empty so the download prompt appears, instead of silently substituting an encoder that produces garbage images rather than an error.
- **Anima Base v1.0 (FP8) is listed**: `anima-base-v1.0-fp8.safetensors` was missing from the model list, so selecting it did not pair the matching text encoder and VAE or apply the Anima generation presets.

---

## What's New in v1.7.2

### New features
- **Startup lock**: while MooshieUI and ComfyUI are starting up, an "Initializing..." overlay covers the app content so nothing can be changed or typed until everything is loaded. Saved settings load in the background, and interacting before that finished could write half-loaded defaults over your saved values. The overlay clears as soon as ComfyUI connects, and immediately if auto-start is disabled or startup fails, so the status banner and its Start ComfyUI button stay reachable.

### Fixes
- **Quality tags now apply when the Model panel is collapsed**: model architecture detection only ran while the Model panel was open, so launching with it collapsed left the family as "unknown" and quality tags were skipped with no visible sign. Detection now runs no matter which panels are collapsed, so quality tags, model presets, and the recommended encoder and VAE all apply on launch.
- **Typing during startup no longer resets settings**: saving was enabled before the saved settings finished loading, so a keystroke in the prompt box during startup could persist the in-memory defaults over what was on disk. This showed up most often as the auto quality tags toggle turning itself back off between launches.

---

## What's New in v1.7.1

### Fixes
- **Preview image fits the pane again**: the centered preview introduced in v1.6.0 was sized to the pane width, so whenever the pane was wider than it was tall (the usual shape once the bottom panel is open) the square preview grew taller than the space available and you had to scroll to see all of it. The preview now scales to whichever side fits, so it stays square, fully centered on both axes, and never needs scrolling.

---

## What's New in v1.7.0

### New features
- **GGUF quantized models**: `.gguf` diffusion models and text encoders now load and generate. Picking a `.gguf` file routes it through the GGUF loaders instead of the standard ones, and the required ComfyUI-GGUF nodes install automatically the first time ComfyUI is set up. This lets you run large models (Krea 2 and similar) on cards that cannot fit the full-precision weights. If the nodes cannot be installed, ComfyUI still starts normally and only GGUF models are unavailable.
- **Text encoders in the Model Hub**: a Text Encoder filter joins the category list, so encoders are browsable and downloadable like any other model type, with a quick link for the Qwen3-VL 4B FP8 encoder used by Krea 2.

### Improvements
- **Model info panel reads GGUF files**: selecting a GGUF model previously left the info panel blank and the family stuck on "unknown", which meant split-model setups never got a text encoder type filled in. Family, turbo, and recommended encoder details now resolve from the filename, sidecar metadata, and hash lookups.

### Fixes
- **No more console window flashes on Windows**: installing custom nodes or pip packages, cloning repositories, and probing the GPU no longer pop up brief black console windows over the app.
- **Faster generation page**: reading the GPU compute capability now uses a small dedicated probe. The generation page checks this on load and after each generation, and it previously ran the full attention backend scan (including toolchain lookups) every time.

---

## What's New in v1.6.0

### New features
- **Combined prompt box**: an optional single prompt box with a Positive/Negative switcher, in the style of NovelAI. A small toggle in the prompt header flips between the classic split view (positive and negative stacked) and the combined view where one box shows whichever side you have selected. Your quality, style, preset, and artist chips stay visible on both tabs, and each prompt keeps its own text, height, and undo history. Your choice persists across restarts.
- **Compact interrogate button**: image interrogation moves out of the crowded panel list into a small button in the left sidebar. It opens a compact popup with Paste and Browse, and you can also drag an image onto the button to open it. This frees up vertical space in the generation panels. (The interrogate entry point is desktop only for now.)

### Improvements
- **Collapsible aspect ratio controls**: the Aspect Ratio block inside the Dimensions panel now collapses to a single header row with a chevron, so you can tuck away the preset chips and width/height inputs when working at a fixed size. Side Length and the result readout stay visible, and the open/closed state is remembered.
- **Preview stays centered**: the preview image now centers both vertically and horizontally in the middle pane, which reads much better when the window is narrow (for example snapped to half of a 16:9 monitor). Tall previews still scroll normally from the top.

### Fixes
- **SageAttention and FlashAttention install and activate correctly**: the attention backend options are now gated to hardware that can actually run them. Options you cannot use are disabled with a plain reason (no NVIDIA GPU, compute capability too low, or the CUDA toolkit missing for source builds), installs verify the package actually imports before the setting is saved, and a failed install rolls back cleanly instead of leaving a broken config that could stop ComfyUI from starting. On Windows the SageAttention path also installs the matching triton-windows package. If a backend goes missing later, ComfyUI now starts without the flag instead of crashing.

---

## What's New in v1.5.1

### Fixes
- **Prompt editing works again with weight syntax**: v1.5.0's expanded weight and emphasis parsing made the editor draw red "unknown tag" underlines across valid weighted tags (`(tag)0.5`, `(tag)++`, `1.5::artist::`, and similar), and those underlined tags swallowed left clicks so the caret only landed at the end of the prompt. Weighted tags are now parsed correctly, so only genuinely unknown tags are underlined, and clicking a tag places the caret where you click (a second click inside a selected tag drops the caret on the exact character).
- **Artist tags autocomplete on Illustrious and other danbooru models**: on non-Anima checkpoints the autocomplete list carried almost no artists, so artist names rarely completed and often showed up underlined as unknown. A bundled danbooru artist supplement is now merged in when that corpus is active, so artist tags suggest properly.
- **"Enable custom quality tag" toggle stays put**: the Settings toggle that reveals the custom quality tag editor reset to off every time you left and returned to the Settings tab. It now persists across tab switches and restarts.

---

## What's New in v1.5.0

### New features
- **Additive prompt boxes**: a new + button below the positive and negative prompt adds extra named prompt blocks. At send time the blocks join together in order into one clean prompt (like chaining ComfyUI concatenate nodes), so you can split a prompt into labelled sections without hurting the result. Each block can be named and saved straight into your prompt presets, and a combined token count shows the estimate across every block.
- **BREAK and line breaks are stripped from the sent prompt**: `BREAK`, `<break>`, and stray line breaks are now removed from the prompt actually sent to the model, for every model, while your prompt box keeps exactly what you typed. This stops LLM based text encoders (Qwen, Anima, and similar) from reading that leftover formatting as literal text and softening the result.
- **InvokeAI weight and emphasis syntax**: prompts written InvokeAI style, `(tag)1.2` weights and `(tag)++` / `(tag)--` emphasis, are now understood and translated at send time, so you can paste InvokeAI prompts without rewriting them. The token counter also reads them correctly instead of counting the control characters.
- **Weight buttons work across every syntax**: the weight nudge buttons now edit whatever weight syntax you actually typed, in place, whether that is A1111 `(tag:1.1)`, NovelAI `1.1::tag::`, or InvokeAI `(tag)1.1`, instead of only A1111.

### Fixes
- **Large upscaled images no longer go missing**: high resolution results (for example a face detail pass plus a tiled 4x upscale) can produce very large image frames that previously exceeded the WebSocket size limit, reset the connection, and left the preview stuck with no final image. The limit is now lifted well past any realistic output, so these images come through.

---

## What's New in v1.4.41

### Improvements
- **Token counter moved into the prompt box**: the CLIP token estimate now sits unobtrusively in the top-right corner inside each prompt field, shown as a compact `count/limit` (it still turns amber when a prompt spills past the 75-token chunk boundary).
- **Panel collapse state is remembered**: collapsing the left, right, or bottom panel now persists across restarts, so your layout stays the way you left it. Expanding a restored-collapsed panel brings back its previous size.

---

## What's New in v1.4.40

### New features
- **Folder tree for LoRAs in the bottom panel**: the LoRA menu's sort dropdown gains a "Tree" mode that groups your LoRAs into collapsible on-disk folders, mirroring the Model Manager's tree view. Handy when your LoRAs are organised into subfolders.
- **Live prompt token counter**: each prompt box now shows an estimated CLIP token count against the 75-token chunk boundary, turning amber once you cross it, so you can see when a prompt spills into a new encoder chunk.

### Fixes and maintenance
- **Error reports now include the whole log**: in-app problem reports previously sent only a trimmed tail of the diagnostics log, so the most useful lines were often missing. Reports now carry the complete log, attached in full to the filed issue.

---

## What's New in v1.4.39

### New features
- **Report a problem any time**: a new bug icon in the left sidebar (just below the connection indicator) lets you send a report whenever you want, not only when an error pops up. It opens the same one-click report flow, so your note, app version, OS, and recent logs are bundled and filed for you.

---

## What's New in v1.4.38

### Bug fixes
- **Right-click menus now open at the cursor and above panels**: the custom right-click menu introduced in the last update could appear far to the right of where you clicked and get clipped behind generation panels. It now opens exactly where you click and floats above everything, including the fullscreen image viewer.

---

## What's New in v1.4.37

### Hires Fix and upscaling
- **Optional target scale cap**: Hires Fix and model-based upscale now have an opt-in toggle to cap the output scale (e.g. 1.5x, 2x) instead of always upscaling to the upscale model's native factor. Leaves existing behavior unchanged unless you turn it on, so large models like RealESRGAN_x4plus no longer force a full 4x pass when you only want a smaller bump.

### Model Manager
- **Folder-grouped LoRAs and models**: the Model Manager can now group LoRAs and checkpoints by the folders they're stored in instead of a single flat, sorted list. Create folders, move models into them, and toggle between list and tree view, so large collections mirror your actual folder structure instead of just being alphabetized.

---

## What's New in v1.4.36

### Error reporting
- **One-click bug reports that file a real issue**: when something goes wrong, the in-app "report this" action now sends the report to a hosted service that opens a GitHub issue for you and hands back the link, no GitHub account or sign-in required. Reports arrive already labeled and enriched with your app version, OS, and error details, and identical repeats are folded into the existing issue instead of piling up duplicates. If the service is ever unreachable, the app falls back to the previous behavior of opening a prefilled issue in your browser, so a report is never lost. No error text or credentials are sent anywhere unless you choose to submit a report.

---

## What's New in v1.4.35

### Diagnostics
- **Richer diagnostic logs**: exporting logs now captures far more context for bug reports, including system specs (OS, CPU, memory), free disk space per volume, a full inventory of installed models (names and sizes by category), installed ComfyUI custom nodes with their git revision and disabled state, live GPU utilization, VRAM, and temperature, and current runtime status (whether ComfyUI, the web server, and the prompt assistant are running). Secret-bearing settings are reported as present or absent only, proxy credentials are redacted, and only an allowlist of GPU/ML environment variables is included, so no keys or tokens leak into the log. Subprocess output is captured in English regardless of system language for consistent reports.

### Hosted deployments
- **No dead-end update prompts in browser mode**: hosted and browser-mode deployments no longer show a "ComfyUI is outdated" notification. Those builds ship ComfyUI baked into the Docker image and update by pulling a newer image, so the notification had no action to offer. The installed version still appears on the sidebar badge.

---

## What's New in v1.4.34

### Fixes
- **Browser/server build**: fixed a regression that broke the server binary and Docker image builds. The ComfyUI version check shipped in v1.4.33 referenced a desktop-only module, so the hosted browser-mode build failed to compile. The shared version logic now lives in its own module compiled into both the desktop and server builds. Desktop installs were unaffected; this restores the browser and hosted deployments.

---

## What's New in v1.4.33

### Models and downloads
- **Krea 2 and Ideogram 4 text encoders**: the required Qwen3-VL text encoder now downloads automatically, and encoder matching is stricter so the correct file is always selected instead of an unrelated one. On GPUs without native FP8 support you get a clear warning about the performance fallback instead of a silent slowdown.
- **Manual text encoder picker**: split-model checkpoints are auto-detected, and you can now choose the text encoder by hand when the automatic pick is wrong.
- **CivitAI model pages**: paste a CivitAI model page URL directly to import, pick a specific version, and downloads no longer fail with "API error (200): text/html".

### ComfyUI version management
- **Always-on version check**: MooshieUI now verifies your installed ComfyUI matches the version this build targets at every launch, not only when you open Settings. If it is out of date (including very old installs that predate the version file), you get a notification with a one-click path to update, so newer features like Krea 2 do not fail silently on an outdated build.
- **ComfyUI version in the sidebar**: the installed ComfyUI version is now shown above the MooshieUI version with a "C" badge, turning amber when an update is available.

### Notifications
- **Read more**: long notifications can be expanded into a full view, and the password security upgrade notice now includes an "Open Settings" button.

### Interface
- **Full-width bottom panel**: the generation bottom panel now spans the full window width for more working room.
- **Cleaner resize handles**: panel resize grips were refreshed for a tidier look.

---

## What's New in v1.4.32

### Notes
- **Notes tab in the bottom panel**: a new Notes tab gives you a freeform scratchpad for prompt ideas, parameter tweaks, and things to try. Notes save automatically as you type, persist between sessions, and in browser/LAN mode they sync to your user profile so they follow you across devices.

### Prompt assistant
- **External API URLs work without the /v1 suffix**: pointing the prompt assistant at an OpenAI-compatible server no longer fails with "External LLM returned 404" when the base URL omits the version path (for example a bare Ollama URL like http://localhost:11434). The app now retries at /v1/chat/completions automatically, accepts a fully pasted .../chat/completions endpoint, and when a 404 still occurs the error message explains what to check.

---

## What's New in v1.4.31

### Languages
- **Polish (Polski)**: MooshieUI is now fully translated into Polish, selectable in Settings and auto-detected from your system language. This brings the app to twelve languages.

### Setup and hardware
- **Rerun Setup Wizard**: Settings now has a button to re-run the first-launch setup wizard, so you can repair or reconfigure your ComfyUI install without reinstalling the app.
- **Better AMD GPU handling**: AMD GPU architecture detection is improved, and PyTorch/ROCm errors now show a platform-aware hint that points Linux users toward the correct fix instead of a generic message.

### Generation
- **Right-click menu on the output preview**: the context menu on the generation preview (save, copy, send to image-to-image, send to inpaint, upscale) is restored after it went missing in a recent update.

### Maintenance
- Formatting and code cleanup across the Rust backend.

---

## What's New in v1.4.30

### ComfyUI version management
- **In-app ComfyUI updater**: MooshieUI now pins ComfyUI to a known-good release tag rather than whatever happened to be latest at install time. Settings shows your installed ComfyUI version alongside the version MooshieUI was tested against, and when a newer tested version is available you can update ComfyUI in place from there. Your models, outputs, and custom nodes are preserved.
- **Automated compatibility checking**: a new CI workflow smoke-tests MooshieUI's bundled custom nodes against newer ComfyUI releases and opens a version-bump pull request only when every node still loads, so ComfyUI updates can be verified before they ship. It runs on free CI and needs no API keys.

### Maintenance
- Dependency updates across the Rust and frontend packages.

---

## What's New in v1.4.29

### Prompt tag spell check
- **Danbooru tag-aware spell checker**: unknown or misspelled prompt tags are now underlined, and right-clicking one offers "did you mean" suggestions drawn from the Danbooru tag set. The browser's native spell check is disabled inside the prompt so it no longer fights the tag checker. The whole feature can be toggled in Settings.
- **Suggestion menu replaces tags reliably**: choosing a "did you mean" suggestion now replaces the tag as intended. The menu previously closed itself before the replacement could apply, and it now also dismisses when you edit the prompt so it never acts on a stale position.

### Model Hub
- **One CivitAI API key**: the Model Hub and Settings now share a single CivitAI API key instead of keeping two separate copies. An existing key is migrated automatically, so entering it in either place now applies everywhere.
- **Filenames fill in from direct URLs**: pasting a direct download URL now reads the filename from the server and fills in the save-as name automatically, instead of leaving it blank.
- **Clearer CivitAI download failures**: a failed CivitAI download (401, 403, or 404) now explains the likely cause, that the model version may have been removed or that it requires an account that can view restricted or mature content, and points you to the shared API key in Settings, instead of showing a bare "404 Not Found".

### Generation and gallery
- **Generation and gallery UX fixes**: a batch of generation and gallery issues are resolved.
- **External LLM endpoint**: the prompt assistant can now be pointed at an external LLM endpoint.
- **Higher auto VRAM threshold**: automatic VRAM high-mode now engages at 24 GB.
- **Linux image paste**: Ctrl+V now pastes an image into image-to-image and inpaint on Linux.

### Maintenance
- Dependency updates across the Rust and frontend packages.

---

## What's New in v1.4.28

### Fixes
- **Face detailer works out of the box**: the bundled face-detailer custom node needs `ultralytics` (YOLOv8), which ComfyUI does not install. MooshieUI now ships a requirements file for its nodes and installs ultralytics into the ComfyUI environment on launch (one time, only when it changes), so face-detailer workflows no longer fail with "No module named 'ultralytics'". Applies to Windows, macOS, and Linux.

### Packaging
- **Nix flake for Linux/NixOS**: the repo now includes a `flake.nix`, so you can build and run MooshieUI with `nix build` / `nix profile add`. The app runs inside an FHS sandbox so the setup wizard's downloaded uv/Python and the pip wheels it installs work on NixOS.

---

## What's New in v1.4.27

### Fixes and maintenance
- **Artist gallery previews load over LAN again**: grid thumbnails, prefetched images, and the lightbox now carry the auth token in browser/LAN mode, so they no longer fail with a 401 from the proxy.

---

## What's New in v1.4.26

### Fixes and maintenance
- **Artist gallery loads over LAN again**: in browser/LAN mode the artist gallery manifest, shard, and search-index requests now carry the auth token, so they no longer fail with a 401 from the proxy.

---

## What's New in v1.4.25

This release makes generation failures explain themselves and adds a per-image generation-time readout.

### Clearer error messages
- **Actionable failure messages**: generation errors are now classified into specific, fixable causes instead of a generic "Generation failed". Covered cases include out-of-memory, an incompatible VAE, a checkpoint or model that is not in your list, a missing custom node, and component/shape mismatches.
- **Desktop errors no longer go blank**: failures that previously surfaced no detail (the raw ComfyUI error carries no top-level message field) are now read from the underlying exception so you see what actually went wrong.
- **Longer dwell on actionable errors**: messages that tell you how to fix something stay on screen longer before dismissing.

### Generation time
- **Time per image**: the total generation time now shows in the top-left corner of the result preview.
- **On hover in the session gallery**: hovering a session thumbnail shows that image's generation time in the top-left corner.

---

## What's New in v1.4.24

This release lands a large code-audit pass (18 reviewed fixes) that hardens the backend, generation pipeline, gallery, canvas, and setup flow. Most changes are correctness and reliability fixes that you should simply notice as fewer glitches.

### Backend reliability
- **Locks no longer held across I/O**: RwLock guards are dropped before blocking and async file or network work, so long-running operations no longer stall unrelated requests.
- **Sturdier multi-GPU**: worker readiness checks were hardened and a stuck-worker watchdog now recovers a worker that stops responding instead of hanging the queue.
- **Shared HTTP client**: requests reuse the single shared client instead of spinning up new ones, and a MIME-parsing panic path was removed.
- **Browser and LAN-mode security gaps closed**: tightened the web-server surface used in browser/LAN mode.
- **Read-only config locations**: saving settings where the config file is read-only (such as a mounted ConfigMap in hosted deployments) now skips quietly instead of erroring.

### Browser / desktop parity
- **IPC parity gaps closed**: several backend calls that worked on desktop but silently failed in browser mode now behave identically.
- **Preference sync wired end to end**: server-side preference sync is fully plumbed so settings round-trip correctly in browser mode.
- **Release-notes fetch hardened**: the browser-mode release-notes endpoint now checks the GitHub API response status before parsing, matching the desktop command.

### Generation pipeline
- **Correct inpainting and diffusion routing**: workflow parameters for inpainting and diffusion are routed to the right nodes.
- **No more dropped parameters**: generation params that were being silently dropped are now plumbed through, and dead fields were removed.
- **Prompt editing fixes**: corrected several prompt-editing utility bugs flagged in the audit.

### Gallery and canvas
- **Gallery index stays consistent**: the gallery SQLite index and image metadata are kept in sync.
- **Canvas drawing fixes**: corrected canvas redraw, history reset, and removed dead mask stubs.
- **Store save fixes**: fixed mutation and persistence bugs across LoRA, ModelHub, and Compare.
- **Fewer redundant image fetches**: favourite-artist thumbnails and artist cards/lightbox now reuse the image cache instead of triggering an extra raw CDN fetch.

### Setup and updates
- **Hardened setup wizard**: more robust download and error handling during first-run setup.
- **Notification and updater follow-through**: closed gaps in the notification and updater flows.

### UI and localisation
- **More complete translations**: added missing i18n keys and replaced remaining hardcoded UI strings; corrected the new layout-toggle strings for German and French.
- **Layout override toggle**: removed dead mobile components and added an explicit toggle to switch between the mobile and desktop layouts.

---

## What's New in v1.4.23

### Illustrious models
- **Stable output on non-turbo Illustrious checkpoints**: the default sampler is now `euler_ancestral_cfg_pp` at CFG 2.0 (previously `euler_cfg_pp` at CFG 5.0, which ran a CFG++ sampler far outside its intended low-CFG band and over-baked results). On older ComfyUI builds that lack the ancestral CFG++ sampler, it falls back gracefully to `euler_ancestral`.

### CFG guidance
- **Loud CFG 1 warning**: setting CFG to 1.0 now shows a prominent, non-blocking warning explaining that it disables prompt guidance and breaks CFG++ samplers entirely (only Turbo, distilled, and Lightning models tolerate it). Generation still proceeds.
- **Corrected recommended CFG range for CFG++ samplers**: the recommended band is now 1.5 to 2.2 (target 1.8). The previous range treated the value that breaks these samplers as in-range.
- **Sampler switch snaps to the right CFG**: switching to a CFG++ sampler from a high CFG now snaps to the recommended target (1.8) instead of a stale 1.4 that read as out-of-range.

### Advanced Mode
- **New opt-in Advanced Mode (Settings)**: when enabled, swapping checkpoints no longer overwrites your steps, CFG, sampler, scheduler, or dimensions, so power users keep their tuned parameters across model changes. Model family detection still runs so the generation pipeline stays correct. Enabling it shows a confirmation dialog; the first model selected on a fresh profile still gets sensible defaults.

### Upscale
- **Upscale CFG floor for CFG++ samplers**: the high-res upscale pass halves the base CFG, which would drop the new Illustrious default to CFG 1.0 and collapse the CFG++ sampler. The upscale CFG is now floored at 2.0 whenever a CFG++ sampler is in use.

### Artist Gallery
- **Favourite-artist thumbnails now render on the generation page**: the bottom-panel Artists tab still built `.webp` image URLs while the v2 dataset ships AVIF, so favourited artists showed blank previews (the same fix v1.4.22 applied to the gallery grid, missed here). The thumbnail URL now picks the correct extension from the index version.
- **Removed the stray horizontal scrollbar in the artist lightbox**: clicking an artist card to view it larger showed an unwanted horizontal scrollbar. The prev/next arrow overlays sit just outside the content box and were being counted as horizontal overflow by the scroll container. Scrolling is now confined to an inner wrapper so the arrows no longer trigger it.

---

## What's New in v1.4.22

### Artist Gallery
- **Grid thumbnails now render**: the gallery grid built `.webp` image URLs while the v2 dataset ships AVIF, so cards showed blank previews even though the lightbox (which uses the real image URL) worked. Thumbnails, the instant-open lightbox, and the preload cache now pick the correct extension from the index version, and the grid variant toggle resolves the second image directly from search hits.
- **Updated generation parameters panel**: the preview-params dialog now reflects the actual pipeline (anima-base v1.0, qwen text encoder/VAE, er_sde / sgm_uniform, 25 steps, CFG 4.0, AVIF output) and lists both per-image prompts.
- **Search bar moved into the toolbar row**: the search box now sits alongside the sort, page-size, image-size, and variant controls instead of in the header.

---

## What's New in v1.4.21

### Artist Gallery
- **Point the gallery at the new multi-variant dataset**: 1.4.20 added the image-variant flip controls but the app was still loading the previous single-image index, so the second image never appeared. The manifest now points at the v2 release (`20260425_anima_all_artists`), so artists with two reference images expose the flip toggle as intended.

---

## What's New in v1.4.20

### Artist Gallery
- **Image variant support**: artist cards now show all available reference images for an artist. A flip button on each card cycles through variants, and a global variant selector in the toolbar lets you switch the entire gallery at once. The lightbox also gains a flip control for the active entry.

### Prompt Assistant (hosted server)
- **Fix 524 timeout on compose/enhance right after a generation**: on the hosted deployment, the diffusion model was staying resident in VRAM after a generation completed, forcing the LLM to load on CPU where it exceeds Cloudflare's 100-second proxy timeout. The server now unloads idle ComfyUI workers before starting the LLM so it can load on the GPU instead.

---

## What's New in v1.4.19

### Brand and design refresh
- **New logo across the app and OS icons**: the glossy 3D gummy mark is replaced by a flat, geometric "M" in Mooshie Yellow whose strokes terminate in circular nodes, reading as both the letter M and a ComfyUI node graph. It now ships everywhere: the in-app logo, the favicon, and the full desktop/installer, iOS, and Android icon sets.
- **New brand typeface: Hanken Grotesk**: the interface now uses Hanken Grotesk, a warm humanist grotesque that keeps the dense control surface approachable while staying crisp at small sizes. It is self-hosted (latin + latin-ext subsets) so it loads offline and within the production content security policy, with the native system font stack as the fallback.

---

## What's New in v1.4.18

### Prompt Assistant (server / read-only config)
- **Enhance/Compose works on deployments with a read-only config**: when `config.json` is mounted read-only (for example a Kubernetes ConfigMap), the app can never persist the model you pick in the UI, so `prompt_assistant_model_id` stays empty and Enhance failed with `prompt_assistant.no_model`. The server now falls back to whatever prompt-assistant model is already downloaded on disk, so no config write is required.

---

## What's New in v1.4.17

### Prompt Assistant (server / multi-user)
- **Enhance/Compose no longer blocks when someone else is generating**: on shared server/browser-mode deployments the generation queue is global, so one person running a generation would make everyone else's prompt enhancement fail with `prompt_assistant.busy_generation`. The hard guard is removed; GPU contention is already handled by loading the LLM on CPU when the GPU is busy with a diffusion model.

### Face Detailer
- **Auto face prompt**: a new toggle conditions each detected face on a face-only subset of your prompt (hair, eyes, expression, named characters) instead of the full prompt, so scene, pose, and background tags don't bleed into the re-denoised face. Falls back to the full prompt when no face tags are present.

---

## What's New in v1.4.16

### Prompt Assistant (server / GPU)
- **GPU-accelerated enhance/compose on the server image**: the Docker image now ships a CUDA-enabled `llama-server` and points the app at it, so prompt enhancement offloads to the GPU and finishes in seconds. The llama.cpp release only provides a CPU build for Linux, which made a 7B model take longer than Cloudflare's 100s proxy timeout and fail with a 524. The app can now use a pre-provisioned binary via the `MOOSHIEUI_LLAMA_BIN_DIR` environment variable. (Requires rebuilding the Docker image; the CUDA build needs the container to be run with GPU access.)

---

## What's New in v1.4.15

### Fixes and maintenance
- **Fixed Prompt Assistant "error sending request" on slow/server deployments**: the idle watchdog could unload `llama-server` mid-generation when a CPU-only inference (e.g. a 7B model on a headless server) ran longer than the idle timeout, killing the in-flight request. The watchdog now never unloads while a request is in flight and only starts the idle countdown once the request completes.
- **Better Prompt Assistant failure reporting**: when `llama-server` dies during inference, the error now includes the child process exit status and the tail of its log instead of a generic connection error.

---

## What's New in v1.4.14

### Fixes and maintenance
- **Prompt Assistant errors are now visible**: Enhance and Compose failures surface the real backend reason (model-load crash, missing shared library, health timeout) in the toast and console instead of a generic message, so failures are diagnosable from the UI alone, especially on headless server deployments.
- **Fixed server-mode Enhance/Compose returning HTTP 500**: the Docker image now installs `libgomp1`, which the Prompt Assistant's CPU llama.cpp build requires; without it `llama-server` exited immediately on load and every enhance/compose request failed.
- **Export Logs now works in browser/server mode**: it produces a downloadable diagnostic log (including the Prompt Assistant `llama-server` log) for remote users, instead of doing nothing.

---

## What's New in v1.4.13

### Prompt Assistant (local LLM)
- **Enhance & Compose prompts locally**: new Enhance and Compose buttons above the prompt box run a small, curated language model entirely on your machine, no API key or cloud call. Enhance expands your existing prompt; Compose builds one from a plain-language description with selectable length and optional artist suggestions, then replaces or appends to the prompt with one-click Undo.
- **Curated model catalog with auto-fit**: a guided setup modal detects your GPU VRAM and system RAM (including Blackwell-class cards) and recommends a GGUF model that fits, downloading and installing it on demand. Lower-VRAM systems fall back to CPU automatically.
- **Model management in Settings**: a new Prompt Assistant settings section lists installed models, lets you switch or delete them, set an idle-unload timeout, and unload immediately to reclaim memory.
- **Popularity-ranked grounding**: composition is grounded in a popularity-ranked tag/artist corpus (RAG) with an Anima tag/natural-language split, and a post-filter pass that strips em dashes, raw tag dumps, and placeholder artist names for cleaner output.
- **VRAM-aware**: the assistant frees its model from VRAM before image generation so it never competes with ComfyUI for memory.

### New Features
- **Delete all session images**: the bottom panel gains a "Delete all" action to clear every image generated in the current session, with a confirmation prompt.

### Bug Fixes
- Hardened model-download directory creation against a potential panic when resolving the parent path.
- Fixed the Linux desktop and headless web-server builds, which failed to compile because the Prompt Assistant referenced desktop-only and Windows-only dependencies on every platform.

---

## What's New in v1.4.11

### New Features
- **Save pre-upscale image**: new advanced toggle in Settings > Gallery. When upscaling, the base image is saved before the upscale chain runs (skipped in refine-only mode, where the input is unchanged).
- **Prompt weight buttons always visible**: the weight adjustment buttons above the prompt box no longer pop in and out; they stay rendered and disabled until text is selected, with a hint tooltip explaining how to enable them.
- **Recommended resolution hints**: dimension controls show the recommended side-length range for the detected model family, with a reset button.

### Bug Fixes
- Fixed tag autocomplete deleting tags on lines below the cursor: newlines are now treated as tag delimiters when accepting a suggestion.
- Fixed generation parameters resetting when switching tabs or restarting the app: model family presets now apply only when the selected model actually changes.
- Fixed Ctrl+V image paste into the interrogate drop zone in browser mode: the native clipboard event is used instead of a server-side clipboard read that fails on headless hosts.
- Hardened the browser-mode paste handler against null event targets.

---

## What's New in v1.4.10

### New Features
- **Refine-only upscale**: send an existing image directly into the upscale/refine chain without re-running it through img2img first. Available as a checkbox in the Upscale settings panel when in img2img mode; the gallery "Upscale" action now enables it automatically.
- **Segment prompt syntax**: SwarmUI-style `<segment:subject>` tags in the positive prompt trigger automatic detect-crop-refine-composite loops, applying per-region prompts to a masked area of the image without manual inpainting.

### Improved Model Detection
- **Richer base-model resolution**: model architecture is now resolved via a layered pipeline — safetensors header metadata, StabilityMatrix/Forge sidecar files, filename heuristics, and CivitAI hash lookup — with the result cached. Anima/Yume detection uses explicit markers to avoid false positives on Animation/Animagine models.

### Bug Fixes
- Fixed stuck blurry previews that could persist after generation completed; default refine upscaler changed to OmniSR 2x; corrected prompt overlay drift in the canvas.
- Fixed stale preview images overwriting final output in the lightbox when a fetch was in-flight on completion.
- Fixed img2img drag-drop in desktop mode; gallery favourites import from external formats; thumbnail assignment on fast generations.
- Fixed LAN mode auth gaps: SSRF via cached image proxy, session migration data loss on re-login.
- Fixed lock ordering inversion in LAN queue filter that could deadlock under concurrent prompt submissions.
- Fixed CivitAI and sidecar-JSON error propagation in model spec reading: offline or rate-limited CivitAI no longer fails the whole model info panel; a corrupted sidecar no longer blocks the fallback chain.
- Updated CSP to include Windows `http://{scheme}.localhost` forms for custom URI schemes and new allowed origins for connect-src.

---

## What's New in v1.4.9

### Fixes and maintenance
- **Browser mode proxies**: removed LAN authentication from Animadex and CDN proxy routes so artist previews and CDN assets load correctly in browser mode without a session token.

---

## What's New in v1.4.8

### LAN and Web Server Security
- **LAN Authentication & Accounts**: introduced a robust local account authentication system for LAN / browser-mode deployments. Supports password hashing with Argon2id, token-based session tracking, and user role management (Admin, Moderator, User).
- **Password Upgrade Migration**: transparently verifies and upgrades legacy SHA-256 password hashes to the modern Argon2id format on login. Prompts a warning when grace periods expire.
- **Port Binding Fix**: resolved a port-binding conflict when starting the Axum web server in TLS mode by explicitly dropping the HTTP listener socket before binding the TLS server.

### User Experience and Caching
- **Artist preview cache**: cached CDN preview images locally in the user's gallery directory, resolving CORS issues and speeding up subsequent views in browser mode.
- **Quickrelease configuration**: added automation tools for checkless git and version tagging workflows.

---

## What's New in v1.4.7

### Fixes and maintenance
- **Prompt tag highlighting**: fixed horizontal misalignment of tag overlays and clickable highlights in the prompt textarea when a vertical scrollbar is shown by dynamically tracking the scrollbar's width.

---

## What's New in v1.4.6

### Fixes and maintenance
- **Windows process termination**: resolved an issue where stopping or restarting ComfyUI could fail on non-English locales (e.g., German, Spanish) by making the `netstat` process/port check locale-independent.
- **Artist selection & gallery**: fixed automatic manifest loading and tag detection within the artist gallery BottomPanel.
- **Model preview actions**: improved checkpoint and LoRA gallery cards to use the `lastSelectedImage` helper for assigning thumbnails, ensuring reliability even when the lightbox is closed.
- **Model directory deduplication**: merged disk folders now deduplicate by basename against the ComfyUI API model list to avoid showing duplicates.

---

## What's New in v1.4.5

### Fixes and maintenance
- **PNG export**: saved files use the correct `.png` extension (#221).
- **Theme import**: existing themes are preserved when importing a theme pack (#224).
- **Browser mode**: sidecar thumbnail saves are scoped to the gallery and no longer accept unsafe paths (#238).

### Docs and CI
- **Contributing**: added `CONTRIBUTING.md` and a README link (#245).
- **Release CI**: Linux desktop build, server binary, and Docker image publish on the `blobnuc` self-hosted runner for official Mooshieblob1 releases; forks and other actors stay on GitHub-hosted runners (#247).
- **Deps**: `@sveltejs/vite-plugin-svelte` 6.2.4 (#208).

---

## What's New in v1.4.4

### Community feedback (issue #232)
- **Fast refine**: optional Refiner path that skips tiled diffusion and tiled VAE for a quicker upscale when you have enough VRAM (with an Anima warning in the UI).
- **Artist favourites**: clicking a favourite artist again removes their tag when the prompt uses underscores vs spaces in the gallery name.
- **Style transfer**: Generate is blocked with a clear message when Untwisting RoPE / Scale-Image nodes are missing; ComfyUI execution errors surface in the UI.
- **Model previews**: Civitai checkpoint/LoRA cards add Tags, Img2img, and Style ref actions; empty cards show a Thumb/Gallery hint.
- **Generation queue**: tooltips explain that **Generate (+N)** means jobs already queued and that you can click again to add another.

### Model picker and UI polish
- **Duplicate models**: merging extra disk folders dedupes by basename and prefers ComfyUI API paths (#242).
- **LoRA dropdown**: long names wrap instead of truncating (#240).
- **Quality tags**: badge and auto-tags cover Pony and Nanosaur as well as Anima/Illustrious (#241).
- **Browser mode**: sidecar thumbnail saves use the shared gallery PNG loader (#237).

---

## What's New in v1.4.3

### Prompt tag selection and highlighting
- **Schedule block boundaries**: MooshieUI `<from|to|range:…>…</…>` and SwarmUI `<fromto[…]:…>` blocks are treated as inert ranges so commas inside scheduled text no longer break clickable tag selection.
- **Expression tags (`:<`)**: colon-escaped angle tags (e.g. `:<`) stay clickable alongside schedule syntax, building on the v1.4.2 follow-up parser work.
- **Weighted tags with `<` in content**: parenthetical weights like `(tag:<broken:1.2)` parse correctly for click-to-select overlays.
- **Autocomplete in syntax blocks**: prompt autocomplete respects inert schedule, preset, LoRA, and region blocks—not only Swarm `fromto`.

### Model gallery and picker
- **Checkpoint and LoRA galleries**: richer grid cards with preview navigation, metadata actions, and sorting helpers.
- **Model selector**: improved dropdown UX and Pony quality-tag quick actions via shared `QualityTagsEditor`.
- **Stability Matrix paths**: extra model folders from Stability Matrix-style layouts resolve correctly.

### Build and platform
- **Arch AppImage support**: Linux packaging scripts and Tauri wrapper updates for Arch-based AppImage builds.

---

## What's New in v1.4.2

### Remote / cloud ComfyUI onboarding
- **Setup wizard remote path**: clearer copy that desktop mode skips local ComfyUI/Python/PyTorch install and connects to a public ComfyUI URL.
- **Settings connection hints**: remote mode now shows guidance for RunPod-style proxy URLs and the MooshieUI server Docker build requirement.
- **README cloud section**: new **Remote / cloud ComfyUI** guide for RunPod, Vast.ai, and similar deployments.

### Extra model path resolution
- **ComfyUI root normalization**: extra model paths pointing at a ComfyUI install root (with nested `models/checkpoints` etc.) now resolve to the `models` folder for structured category scanning, install dirs, and model lookup.
- **Stability Matrix compatibility**: flat and structured extra paths from Stability Matrix-style layouts are classified correctly at ComfyUI startup.

### Model picker reliability
- **Disk + API merge**: model lists now merge ComfyUI `/models` API results with on-disk files from configured paths so checkpoints, LoRAs, and other categories show files ComfyUI has not indexed yet.

### Developer tooling
- **`npm run tauri` wrapper**: detects npm/pnpm/yarn from `npm_config_user_agent` instead of hardcoding pnpm for dev/build invocations.

---

## What's New in v1.4.1

### Theme customization and branding
- **Custom theme creator modal**: adds a dedicated create/edit flow with full dark/light color controls, hex entry, linked tone syncing, and image/logo inputs.
- **Logo crop workflow**: uploaded theme logos now go through a 1:1 crop step before save so sidebar/app branding renders consistently.
- **Live theme/logo application**: custom logo and palette updates now propagate reliably across app surfaces, including navigation branding and custom palette token remaps.

### Theme token behavior fixes
- **Background vs panel separation**: `Background` now controls the canvas/backdrop behind panes while `Sub` controls panel/surface tinting.
- **Main accent visibility**: `Main` again drives primary accent ramps so button and highlight colors visibly reflect the chosen primary color.
- **Surface neutrality correction**: panel/border shades now derive from secondary tone instead of text tone to avoid unintended panel color shifts.

### Stability and security hardening
- **Settings remount stability**: removed the frontend `getConfig` timeout guard that caused false “settings timed out” failures after navigation/theme edits.
- **Config cloning resilience**: config cache/update paths now use safe cloning fallback to prevent `structuredClone` runtime crashes on non-cloneable reactive objects.
- **Gallery rename path safety**: backend rename command now rejects invalid target filenames that contain path traversal or directory components.

---

## What's New in v1.4.0

### Generation workflows and creative controls
- **Regional prompting foundations**: introduces new regional prompt tooling and supporting workflow/state plumbing for region-aware prompt composition.
- **Style transfer path**: adds style transfer template and UI wiring for image style-transfer generation flows.
- **Generation UX expansion**: broad generation settings/page updates, including improved model/LoRA surfaces and prompt scheduling support.

### Prompt editing and autocomplete
- **Autocomplete interaction/performance fixes**: improves prompt autocomplete responsiveness and interaction reliability.
- **Clickable prompt overlay**: prompt boxes now support clickable tag/weight highlight segments for fast text-range selection, with a dedicated settings toggle.
- **Exact-match suggestion ordering**: exact tag matches are promoted to the top of autocomplete results instead of being filtered out.

### Setup, remote mode, and platform plumbing
- **Setup and remote onboarding improvements**: setup wizard flow/messages and remote startup path were refined for cleaner first-run setup.
- **Backend/webserver/tooling updates**: substantial Rust-side command/config/webserver/template changes to support new generation and browser/server behaviors.

### Internationalization and maintenance
- **Locale coverage updates**: new settings and feature text landed across all supported locale files.
- **Docs/repo cleanup**: release/PR draft artifacts removed, durable docs reorganized under `docs/`, and guidance documents cleaned up.

---

## What's New in v1.3.10

### Characters and LoRA metadata stability
- **Animadex search hardening**: character and facet lookups now debounce more aggressively, cancel stale in-flight requests, and avoid short facet-query spam to reduce 429 rate limits.
- **LoRA metadata flood protection**: LoRA gallery now detects access-denied responses, stops queueing repeated failing requests, and shows a clear retryable warning state instead of log spam.
- **Browser auth parity for metadata lookup**: `get_lora_civitai_info` and checkpoint metadata lookup are no longer gated behind Model Hub access, so authenticated users can load local model metadata without 403s.

### Generation dependency verification
- **Face Detailer dependency check**: added backend `check_python_import` plumbing and frontend validation so MooshieUI verifies `ultralytics` imports successfully after install before continuing generation.
- **Improved generation error messaging**: generation failures now surface localized, explicit error text.

### Release workflow resilience
- **Immutable release handling**: release workflow now tolerates immutable GitHub release assets by skipping clobber failures only for that case while still failing on real upload errors.

---

## What's New in v1.3.9

### Mobile UI (browser / LAN)
- **Desktop parity on phone**: Generate, Gallery, and Settings reuse the same pages as desktop via a shared `mobileFriendly` layout — new desktop settings and generation sections appear on mobile automatically.
- **Generate panels**: swipeable left/right/bottom panels with drag handles that stay fixed while you scroll panel content; mode switcher stays on one line.
- **Mobile shell**: Characters tab, hidden scrollbars, settings **Go to top** button, app/browser mode switch hidden on mobile, full-screen **Model Manager** with card layout.

### Characters (Animadex)
- **Characters browser** in Artist Gallery (desktop and mobile) with search, facets, and lightbox.
- **Insert into prompt** flow with duplicate detection and solo/multi-character handling.
- **Animadex proxy** on the embedded server and Tauri desktop for CORS-safe character API access.

### Gallery
- **Shared `GalleryPage`** component used by desktop and mobile instead of duplicated markup.

---

## What's New in v1.3.8

### Settings & pip installs
- **PyPI mirror URL**: optional `pip_index_url` in Settings → Connection for pip/uv installs (ControlNet node requirements, custom nodes, optional packages); works together with the existing network proxy.

### ComfyUI startup
- **ControlNet nodes optional**: missing ControlNet custom nodes no longer block ComfyUI startup or kill an external instance on your port; failures are logged as warnings and core MooshieUI generation still works.
- **Resilient ControlNet setup**: per-package install failures during ControlNet node deployment are logged instead of aborting the whole ensure step.

---

## What's New in v1.3.7

### Model detection
- **Anima-family model detection**: custom Wan/Anima fine-tunes (e.g. `animayume`) are recognized via filename heuristics, ModelSpec/Wan tensor layout, and CivitAI hash `baseModel` lookup — Anima autocomplete tags and `@artist` prompts apply automatically when metadata loads.

---

## What's New in v1.3.6

### Release / CI
- **Docker publish fix**: release workflow now frees runner disk space before building the GHCR server image, fixing v1.3.5 CI failures caused by `No space left on device` during the CUDA/PyTorch Docker build.

---

## What's New in v1.3.5

### Model picker
- **Custom diffusion/UNET models in the checkpoint list**: locally installed files under `diffusion_models/` (and `unet/`) that are not curated presets—such as custom Anima fine-tunes—now appear in the generation model dropdown and wire up split-model CLIP/VAE automatically.

### External ComfyUI
- **Startup recovery**: improved detection and recovery when another ComfyUI instance is already bound to your port, with clearer server/build parity for headless mode.

---

## What's New in v1.3.4

### Release Fix
- Fixed the headless server release build by using the library crate path for the ComfyUI startup error payload.

---

## What's New in v1.3.3

### External ComfyUI & Startup
- **Detect external ComfyUI on your port**: when another ComfyUI is already listening (or is missing MooshieUI custom nodes), MooshieUI shows a guided modal with kill-and-restart instead of failing silently.
- **Clearer missing-node errors**: startup failures now include a ComfyUI log excerpt and structured payloads for the UI.

### Internationalization
- **Major UI string sweep**: generation, settings, gallery, mobile, model hub, canvas, and auth strings are localized across all 11 languages.
- **Localized notifications**: model-request and generation-failure toasts use translated titles and bodies with locale-aware relative timestamps.

### Settings & Network
- **Network proxy for custom-node installs**: optional proxy setting is used when cloning ControlNet nodes or installing their Python requirements via pip/git.

### Dependencies
- Bumped rusqlite, zip (Windows), svelte, marked, konva, axum, rand, and open; updated Docker workflow actions.

---

## What's New in v1.3.2

### Documentation
- Update README (`b015944`): minor documentation improvements and clarifications.

---

## What's New in v1.3.1

### Build Fixes
- Fixed Svelte 5 event-handler inconsistency that could break the frontend build by standardizing event handlers to `onclick=` across `src/App.svelte` and `src/lib/components/generation/PromptTextarea.svelte`.
- Bumped app version to `1.3.1` in `package.json`, `src-tauri/Cargo.toml`, and `src-tauri/tauri.conf.json`.
- Ran pre-commit checks and validated `npm run build` and `cargo check` locally.

---

## What's New in v1.3.0

### Internationalization
- Added missing Spanish translations for notifications and generation-ready messages; ensured key parity between `en` and `es`.

### Release
- Bumped app version to v1.3.0 across `package.json`, `src-tauri/Cargo.toml`, and `src-tauri/tauri.conf.json`.

### Maintenance
- Ran pre-commit checks and resolved the blocking i18n gate; documented minor clippy and a11y warnings for follow-up.

---

## What's New in v1.2.11

### LoRA Compatibility Fix
- **Fixed `LoraLoader` JSONDecodeError on server deployments**: the server-side workflow builder now filters LoRA entries with empty or whitespace-only names before constructing the ComfyUI prompt, preventing a `json.decoder.JSONDecodeError` crash when a custom `LoraLoader` node attempts to parse the `lora_name` field.
- **Added workflow JSON logging for LoRA diagnostics**: when any LoRA is active in a generation, the full workflow JSON is now written to the server logs (previously logged only for ControlNet and facefix). This makes it possible to inspect the exact prompt sent to ComfyUI for debugging format issues.

---

## What's New in v1.2.10

### Generation Toast Notifications
- **Get notified when generation finishes while away**: a toast now appears when an image finishes generating and the user is on a different tab or page, so nothing is missed after navigating away mid-queue.
- **Mobile UI carries the same notification**: the mobile shell now accepts navigation state as props and surfaces the generation-done toast in the same way as the desktop layout.
- **All 11 languages supported**: the new notification string is fully translated across English, German, Spanish, French, Italian, Japanese, Korean, Portuguese, Russian, Traditional Chinese, and Simplified Chinese.

---

## What's New in v1.2.9

### Model Manager
- **Manage local model files from Settings**: browse configured model directories, search model files, refresh the inventory, and move or delete models without leaving MooshieUI.
- **Model operations stay inside configured folders**: backend checks keep move/delete/list actions constrained to known ComfyUI model directories and supported model file types.

### Mobile and Generation UX
- **The dedicated mobile UI is back**: mobile browser sessions now use the bottom-sheet mobile shell again, while desktop keeps the new floating app layout.
- **Paste buttons act immediately**: Ctrl+V paste controls for image inputs, ControlNet, and interrogation now paste directly instead of opening a second paste affordance.
- **Gallery-to-generation actions are smoother**: image loading and normalization paths now better support staging gallery and preview images for inpainting, refiner, and other generation inputs.

### Model Hub and Updates
- **Direct model links pick better filenames**: direct URL installs now infer filenames from URL paths, query parameters, and disposition-style values while preserving supported model extensions.
- **Browser-mode update messaging is clearer**: local browser sessions can switch to App Mode for desktop updates, while server/LAN browser sessions are told to redeploy or restart the server.
- **Release workflow checks updater artifacts more strictly**: updater bundles and signatures are published directly, and the workflow now fails when required signatures are missing.

---

## What's New in v1.2.8

### Browser Mode Image Saves
- **Generated images no longer disappear after save**: browser-mode temp images stay available long enough for gallery persistence, manual saves, and retrying clients instead of turning into late 404s.
- **Save and export actions recover from stale temp URLs**: generated image actions now fall back to the in-session blob when a temp handoff has expired.
- **JXL export metadata is preserved**: JXL-to-PNG save and copy paths keep generation metadata while using the safer browser-mode fallback pipeline.

### Artist Gallery
- **CDN previews work in browser mode**: artist gallery images now route through the embedded CDN proxy when needed, avoiding browser CORS failures.
- **CDN proxy URLs keep query strings**: proxied CDN requests now preserve the original query parameters for future cache and asset variants.

### Generation Reliability and Hardening
- **Stale blob retries are cleaned up**: thumbnail retry timers are cancelled when image URLs change, preventing old revoked blob URLs from retrying forever.
- **Reconnect recovery is more immediate**: SSE reconnects now force pending prompts through the recovery check so missed outputs are picked up sooner.
- **Queue updates stay accurate after errors**: execution errors emit the real remaining queue positions instead of clearing unrelated prompts.
- **Model metadata lookups reject unsafe paths**: model category and filename inputs are validated before filesystem access in desktop and browser mode.
- **Temporary output recovery caches now expire**: cached output references remain available for missed-event recovery, then clear automatically to avoid long-session memory growth.

---

## What's New in v1.2.7

### Ordered Wildcard Cancellation
- **Left-click now skips the current ordered wildcard item**: ordered wildcard runs keep moving after skipping only the active item instead of canceling the whole batch.
- **Right-click now cancels the full ordered wildcard run**: full-run cancellation invalidates stale async submissions, clears the visible queue immediately, and uses the backend user-scoped cancel path.
- **Canceled ordered runs no longer revive stale UI state**: token guards prevent late generation responses from re-enabling old runs or enqueueing canceled prompts after a new generation starts.

---

## What's New in v1.2.6

### Ordered Wildcard Cancellation
- **Left-click cancel recovers cleanly**: cancelling an ordered wildcard run now wakes backend held-prompt tasks, removes queued prompts, and leaves MooshieUI ready for another generation.
- **Canceled previews no longer freeze the generation pane**: active prompt cancellation now clears the live preview, progress, active node, and queue state.

---

## What's New in v1.2.5

### Prompt Preset Wildcards
- **Inline ordered wildcards are now stable per generation**: prompt presets used inline keep a fixed wildcard choice for the whole prompt, so repeated references resolve consistently during ordered runs.
- **Active preset injection avoids inline duplicates**: active presets are skipped when the same preset is already referenced inline, preventing doubled prompt text during generation.

### Generation Cancellation
- **Ordered wildcard batches can be cancelled cleanly**: generated prompt IDs are tracked through the run, allowing cancellation to delete queued prompts and interrupt only the active prompt instead of affecting unrelated work.

### Export Reliability
- **Prompt preset and style text exports use the backend writer**: `.txt` exports now save through MooshieUI's Tauri file-write command after the save dialog returns a path, fixing exports that failed in desktop mode.

### Browser Mode Startup
- **First-run Web Browser Mode opens immediately**: choosing Web Browser Mode during setup now starts the embedded web UI and opens the browser right away instead of continuing in the desktop window until the next launch.
- **Browser launch failures keep the app visible**: if the system default browser cannot be opened, MooshieUI restores App Mode and reports the error rather than hiding the window.
- **Diagnostics show the UI mode**: exported logs now include whether MooshieUI is running in App Mode or Browser Mode, separate from the ComfyUI server mode.

---

## What's New in v1.2.4

### JXL Image Saves
- **Browser-mode JXL gallery saves no longer fail with a 500**: server-mode saves now use the pre-built WebP display copy instead of forcing an on-demand transcode path.
- **JXL clipboard copies keep metadata**: copying generated JXL output now re-embeds prompt, sampler, seed, and other generation metadata into the PNG clipboard image.

### Dependency Updates
- **Core Rust dependencies refreshed**: `rusqlite`, `axum`, `open`, and `zip` were updated to current stable versions.

---

## What's New in v1.2.3

### Port Conflict Recovery
- **Kill and restart from the port-conflict modal**: the "Another ComfyUI is already running" flow now offers a direct kill-process-and-restart action.

### Generation Cancellation
- **Cancel no longer leaves ghost runs behind**: cancelling clears only the current user's prompts from the queue.
- **Ordered wildcard GPU scheduling is more reliable**: fixed a race where later ordered wildcard images could fail after the first image succeeded.

### Browser Mode
- **Preview menu saves and copies work in browser mode**: fixed a browser/server-mode security error when saving or copying images from the preview menu.

### Gallery and Permissions
- **Small Gelbooru fallback artist sets stay visible**: artists with fewer than 50 posts now appear as `<=50` instead of disappearing.
- **Moderators can operate the server**: moderator accounts now have access to operational actions like custom-node installs, model downloads, ComfyUI restarts, and filesystem commands.

---

## What's New in v1.2.2

### Prompt Scheduling
- **`<fromto[N]:A||B>` parsing fixed**: scheduled prompt blocks now parse correctly.
- **Double-encoding fixed for scheduled prompt blocks**: `<fromto>` content is no longer encoded twice.

### JXL Pipeline
- **JXL metadata is preserved on save and copy**: browser-mode JXL output keeps generation metadata through gallery and clipboard paths.
- **Browser JXL handling improved**: display and download behavior is more reliable, including Edge downloads.

### Generation UI
- **Recommendation panels are collapsible**: Anima, Illustrious, and NanoSaur guidance panels can be collapsed.
- **Tag autocomplete can be toggled**: users can disable tag autocomplete when it gets in the way.
- **Artist tags read more naturally**: artist tag underscores are displayed as spaces.
- **Session image grid overlap fixed**: generated image cards no longer overlap in the session grid.

---

## What's New in v1.2.1

### Browser Mode Startup
- **ComfyUI already-running warning is desktop-only**: the "Another ComfyUI is already running" toast is silenced in Docker and LAN browser mode where a pre-running ComfyUI server is expected.

---

## What's New in v1.2.0

### Anima Base v1.0
- **Anima now uses `anima-base-v1.0.safetensors`**: downloads point at the current model from `circlestone-labs/Anima`.
- **Old Anima preview options removed**: Preview 3, FP8, and Preview 2 options were removed from model downloads.
- **Compute capability gate fixed**: Anima download availability now respects the detected GPU capability correctly.

### External ComfyUI Detection
- **Port conflicts are surfaced clearly**: startup now shows a port-conflict modal and persistent warning when another ComfyUI is already using the configured port.
- **Missing-node errors are detected earlier**: startup paths report missing node problems before generation fails later.

### ControlNet Preview
- **Live preprocessor preview added**: the new `generate_controlnet_preprocessor_preview` command supports on-demand preview generation, including browser mode.

### Startup Reliability
- **Tokio reactor panic fixed**: desktop and server modes now spawn async work with the correct runtime APIs.

### Internationalization
- **New UI strings are localized**: new release UI text was routed through the locale system across all supported locales.

---

## What's New in v1.1.11

### Prompt Presets
- **Ordered wildcard presets** — prompt preset wildcards can now cycle through their lines in document order, wrapping back to the first entry after the last option. This makes it much easier to test every wildcard entry without manually selecting each one.

### Startup Reliability
- **Missing MooshieUI custom nodes are caught before generation** — MooshieUI now verifies every vital bundled node class (`MooshieSaveImage`, `MooshieFaceDetailer`, `MooshieSoftGuidance`, `MooshieSmartGuidance`, `NanoSaurLoader`, and `ApplyTiledDiffusion`) before treating an existing, newly spawned, worker, or reachable remote ComfyUI server as ready. If ComfyUI was already running and has not loaded the updated nodes, startup now shows a clear restart/install message instead of letting generations fail later with a missing-node error.

---

## What's New in v1.1.10

### Docker ControlNet Startup Fix
- **Required ControlNet nodes are installed before ComfyUI boots** — the Docker image now bakes in `comfyui_controlnet_aux` and `ComfyUI-Anima-LLLite`, so Anima LLLite generations no longer fail with `Node 'AnimaLLLiteApply' not found` after a pod redeploy.
- **Startup verification on every managed restart** — MooshieUI now checks required ControlNet and Anima node classes after ComfyUI starts and before reporting the server as ready, catching missing or broken custom-node imports early.
- **Desktop/server self-healing install path** — managed ComfyUI launches now ensure required ControlNet custom-node packages exist and install their Python requirements when needed.

### Release Pipeline
- **Docker publish cache export no longer blocks releases** — release Docker builds now use a smaller, non-fatal GitHub Actions cache export while keeping the actual GHCR image push required.

---

## What's New in v1.1.9

### Anima LLLite ControlNet
- **First-class Anima LLLite support** — Anima models now route through the new `AnimaLLLiteApply` node with a curated preset list (Depth Map + AnyTest v1 step 1000/2000 + inpainting), downloaded from the public `Mooshie/Anima-LLLite` Hugging Face mirror.
- **Per-preset defaults** — strength, start %, and end % are tuned per Anima preset so depth and AnyTest work out of the box without manual tweaking.
- **OpenPose / LineArt / Scribble hidden for Anima** — the LLLite weights for these tasks are intentionally weak per the model card, so they're no longer surfaced for Anima checkpoints.
- **Wider strength slider for Anima** — the ControlNet strength slider now extends to 4.0 when an Anima checkpoint is detected.

### Preprocessor Preview
- **Preview preprocessor button** — preset preprocessors (depth, openpose, lineart, etc.) now run on demand via a dedicated preview action. The preprocessed image only replaces the control image after you confirm it, instead of swapping silently after the first generation.
- **Re-run and retry controls** — quick re-run and retry buttons surface when the preview is ready or failed.

### Installer & Downloads
- **One-click AnimaLLLite extension install** — when an Anima checkpoint is selected but the `ComfyUI-Anima-LLLite` extension is missing, MooshieUI prompts to clone and restart ComfyUI automatically.
- **Hugging Face token support** — gated model downloads pick up the user's HF token when provided.

### Internationalization
- **ControlNet preset names and descriptions are now translatable** — preset labels, descriptions, and preprocessor preview controls route through the locale system instead of being hardcoded English.

---

## What's New in v1.1.8

### Theme Customization
- **Paired light and dark palettes** — MooshieUI now supports free, built-in Mooshie, Nord, Solarized, Gruvbox, and Catppuccin palettes, with matching light and dark variants.
- **Theme controls on desktop and mobile** — the Settings pages now include persisted theme mode and palette selectors, with the palette label routed through the locale system.
- **Dropdowns follow the active palette** — select boxes, option text, focus rings, and selected-option states now use the active theme colors instead of retaining the Mooshie yellow tint.

### Browser Generation Reliability
- **Server WebSocket reconnects are idempotent** — repeated browser startup calls now reuse an active ComfyUI WebSocket bridge instead of aborting it mid-generation, preventing lost final output frames.
- **Final image recovery cache** — preview and final output temp files are cached by prompt ID so the browser UI can recover an image if the final SSE event is missed during a reconnect.

### Model Loading Cleanup
- **Optional model categories no longer log noisy 500s** — ComfyUI installs without optional `diffusion_models`, `text_encoders`, `clip`, `controlnet`, or `ultralytics` folders now return empty lists for those probes instead of surfacing server errors.

---

## What's New in v1.1.7

### Generation Reliability
- **Recover from ComfyUI WebSocket drops** — the Tauri, browser/SSE, and per-worker WebSocket bridges now reconnect with backoff instead of exiting permanently. If a prompt finishes while the socket is down, MooshieUI checks ComfyUI history and emits a synthetic completion event so the UI can finalize the image instead of hanging.

### Cancel & Queue Fixes
- **Cancel releases multi-GPU workers cleanly** — cancelling a generation now removes the prompt from internal queue tracking, deletes placeholder and real ComfyUI prompt IDs from every worker queue, interrupts/frees the affected worker, and marks it idle so the next generation does not briefly sit behind a stale cancelled prompt.
- **Cancel-before-active race fixed** — clicking cancel before ComfyUI reports an active prompt now targets the first pending prompt, covering the fast cancel-and-requeue path.

### Internationalisation
- **Generation error toasts use locale keys** — generation failure, model/VAE configuration, detailed error, and cancellation messages now route through the locale system across all supported languages.
- **Locale duplicate-key cleanup** — duplicate bottom-panel/gallery locale stubs were removed while preserving translated bottom-panel tab labels.

---

## What's New in v1.1.6

### Bug Fixes
- **Multi-GPU model/sampler/embedding queries no longer 500** — `AppState::api_get` and `api_post` previously hit the configured `server_url` (default `127.0.0.1:8188`), which in multi-GPU server-mode deployments doesn't host ComfyUI — workers run on per-GPU ports listed in `gpu_workers`. Read-only API calls now delegate to `GpuManager`, which dispatches to the first ready worker. This fixes the recurring `/internal-api/get_models` 500s and the `/object_info/*` lookups used by the dynamic node introspector.

## What's New in v1.1.5

### Bug Fixes
- **Cancel actually cancels in multi-GPU mode** — clicking cancel previously only interrupted the first ComfyUI worker, so on multi-GPU deployments (e.g. `mooshieui.gpu.garden`) other workers kept running and the UI appeared to "switch between" two simultaneous generations. Cancellation is now worker-aware: the active prompt's worker is interrupted, the prompt is removed from that worker's pending queue, and `/free` is issued to flush VRAM. Held prompts that never reached ComfyUI are cancelled locally without an HTTP roundtrip.
- **Split-model VAE auto-correction** — when an Anima/Qwen/WAN/Flux/Klein diffusion model was selected with a stale SDXL VAE in the persisted settings, generation produced a channel-mismatch error. Defaults application now detects the diffusion model family and rewrites the VAE choice (Qwen VAE for Anima/Qwen/WAN, Flux VAE for Flux/Klein, otherwise SDXL VAE) before saving.
- **Artist gallery thumbnails in browser mode** — manifest URLs pointing at `cdn.mooshieblob.com` were blocked by CORS when MooshieUI is served from a different origin. The artist-gallery store now rewrites `imageBaseUrl` to `/internal-api/_cdn` in browser mode so all `<img>` tags load through the existing CDN proxy.

### Internationalisation
- **Setup wizard logo, title, and tagline keyed for i18n** — the last three hardcoded English strings on the first-run setup screen now use `setup.logo_alt`, `setup.title`, and `setup.subtitle`. The new `setup.logo_alt` key has been translated into all 11 supported locales.

---

## What's New in v1.1.4

### Bug Fixes
- **LAN/web server input validation** — the input-image and ControlNet guards added in v1.1.2 / v1.1.3 only ran inside the Tauri `generate` command, so users connecting through the embedded web server (`mooshieui.gpu.garden` and other LAN deployments) still hit `[Errno 21] Is a directory` from ComfyUI's `LoadImage` node when generating without a required input image. The validation has been extracted into a shared `validate_generation_params` helper and is now called from both the Tauri command and the LAN web server's `generate` route.
- **Refine without an image** — the validator now also rejects `refine_only` requests submitted without an input image, and rejects `inpainting` mode submitted without a mask.

---

## What's New in v1.1.3

### Flux Model Support
- **Flux Guidance slider** — when a Flux Dev or Flux 2 Klein checkpoint is selected, the Smart Guidance toggle is replaced with a dedicated Flux Guidance slider (range 0–10, default 3.5). The value is plumbed through to the `FluxGuidance` node in the workflow, replacing the previously hardcoded `3.5`. The setting is persisted alongside other generation defaults and round-trips through PNG metadata as `mooshie_flux_guidance`.
- **Negative prompt is greyed out for Flux models** — Flux is guidance-distilled and ignores the negative conditioning, so the textarea is now visually disabled (40% opacity, no pointer interaction) with an inline "ignored by Flux models" hint when a Flux checkpoint is active.
- **Flux 2 Klein 9B (NVFP4) detection** — the model selector now correctly detects `flux-2-klein-9b-nvfp4.safetensors` in `diffusion_models/`, its `qwen_3_8b_fp4mixed.safetensors` text encoder in either `clip/` or `text_encoders/`, and the `flux-vae.safetensors` VAE. Hashes are auto-cached on first activation so subsequent loads resolve instantly.

### Bug Fixes
- **ControlNet input validation** — the backend now rejects generation requests when ControlNet is enabled but no reference image has been uploaded, returning a clear `Invalid workflow` error instead of crashing the server with `[Errno 21] Is a directory` from the `LoadImage` node. Mirrors the existing img2img / inpainting guard.
- **Text encoder discovery** — model lookup now searches both `clip/` and `text_encoders/` ComfyUI directories and falls back through both during hash resolution, fixing missing-encoder errors when ComfyUI installs split a model's CLIP across the two folders.

---

## What's New in v1.1.2

### Bug Fixes
- **img2img / inpainting input validation** — the backend now rejects generation requests for `img2img` and `inpainting` modes when no input image has been provided, returning a clear `Invalid workflow` error instead of letting ComfyUI fail deep in the graph with a confusing `[Errno 21] Is a directory` error from the `LoadImage` node.

---

## What's New in v1.1.1

### Mobile Browser UI
- **Touch-optimized shell** — when accessed through the embedded web server from a mobile device, MooshieUI now renders a native-feeling mobile layout with bottom tab navigation (Generate / Gallery / Model Hub / Artists / Settings) instead of the desktop side panels. Activation is automatic via user-agent detection and can be overridden from Settings.
- **Mobile generate page** — vertical layout with a 3-segment pill mode switcher (txt2img / img2img / inpaint) in the top bar, large preview area, prompt history strip below the preview, and a floating bottom dock containing the generate button and a chevron to expand/collapse the parameters bottom sheet.
- **Side rail extras panel** — LoRAs, Checkpoints, Session images, Styles, Schedule, and Compare are now reachable from a 48-px vertical icon rail on the generate page, each opening as a full-height bottom sheet.
- **Mobile gallery & lightbox** — touch-friendly grid with a filters bottom sheet (board / sort), pinch-to-zoom lightbox, and an action sheet (Send to Generate / Use for Upscale / Copy / Download / Delete).
- **Mobile settings page** — language picker, "Use desktop layout" pill toggle, generation defaults sliders (Steps, CFG), account sign-out, and About section.

### Polish & Fixes
- **Integer-only progress percentages** — generation progress no longer displays repeating decimals like `33.333%`; values are rounded to whole percent.
- **Artist gallery error diagnostics** — `JSON.parse` failures now surface the URL, content-type, and a preview of the response body instead of an opaque parse error.
- **Mobile artist gallery** — wired the missing `manifestUrl` prop so the artist tab loads correctly in browser mode.
- **i18n coverage** — every new mobile UI string is routed through the locale system; 22 new keys added to `en.ts` with English-fallback stubs synced to all 11 other locales. Duplicate locale keys were removed from `it.ts`, `ja.ts`, `ko.ts`, `ru.ts`, `zh.ts`, and `zh-tw.ts` (translated values restored).

---

## What's New in v1.1.0

### Refine Button (SwarmUI-style)
- **One-click image refinement** — the **Refine** button on the preview panel now runs a SwarmUI-style second pass over the generated image without regenerating it from scratch. The output is uploaded to ComfyUI, fed directly into the upscale chain, and processed at low denoise — sharpening detail and adding texture while preserving the original composition completely.
- **No redundant sampling** — `refine_only` mode skips the main img2img KSampler/VAE round-trip; only the upscale chain (VAEEncodeTiled → optional TiledDiffusion / SoftGuidance → KSampler at `upscale_denoise` → VAEDecodeTiled) runs.
- **Reliable image sourcing** — previously the button passed a blob/preview URL directly as `LoadImage` input, causing a `value_not_in_list` validation error (surfaced as "a model or VAE may not be configured correctly"). It now fetches the bytes from the displayed preview URL and uploads them to ComfyUI's `input/` folder before queuing.
- **Respects Refiner settings** — scale factor, denoise strength, step count, tiling, SoftGuidance multiplier, and quality-only prompts are all taken from the Refiner panel.
- **ControlNet disabled for refine pass** — re-conditioning a refine pass against the original control input is rarely intended and is suppressed automatically.

### Model Selection Consistency Fix
- **Displayed model = loaded model** — switching from a split-model (e.g. Anima Preview 3) to a regular checkpoint in the Checkpoint Gallery now correctly clears `useSplitModel`, `diffusionModel`, `clipModel`, and `clipType`. Previously, selecting a checkpoint while a split model was active left those fields set, so the workflow loaded the old Anima diffusion/CLIP/VAE files while the UI showed the new checkpoint name.

### Terminal Log Panel (Developer Mode)
- **Live log viewer** — a scrollable terminal log panel is now available in the Settings page under Developer Mode (unlock with 10 taps on the version number). Streams the last N Rust log lines via `get_log_buffer` and a live `log:line` event subscription, with a copy-to-clipboard button. Gated behind developer mode so it doesn't surface in normal use.

---

## What's New in v1.0.9

### Account-Based Preference Sync
- **Cross-device settings sync** — user preferences are now stored server-side per account, so switching OS or device with the same MooshieUI login yields the same configuration. Synced state includes: generation parameters, prompt history, prompt presets, artist styles, artist favourites, gallery boards, autocomplete settings, accessibility options, and locale.
- **Seamless sync on login** — on startup or login, MooshieUI fetches the server snapshot and applies it to all stores. If no server snapshot exists yet, the current local state is seeded to the server.
- **Debounced background push** — every settings save triggers a debounced 2-second sync push to the server, collapsing rapid consecutive saves into a single request.
- **Desktop mode unaffected** — sync is only active in browser/LAN mode; the Tauri desktop app continues to use local-only persistence as before.

### New Tauri Command
- **`get_compute_capability`** — exposes the host GPU's CUDA compute capability as a float (e.g. `8.9` for RTX 4090), used for model compatibility hints in the UI.

---

## What's New in v1.0.8

### New Features
- **Artist Styles** — bundle artist tags (with per-tag weights + overall multiplier and optional thumbnails) into reusable styles. Activating a style injects its tags into the positive prompt non-destructively at generation time. Styles support duplicate, JSON export/import, and click-to-deactivate badges above the prompt.
- **Prompt Presets** — non-artist prompt variables with three activation modes: **Prepend**, **Append**, and **Wildcard** (splits content on commas/newlines and picks one entry per generation). Active presets show as badges with ↑/↓/🎲 indicators.
- **Styles tab in the bottom panel** — the Styles + Prompt Presets manager is now a dedicated bottom-panel tab with a live active-count badge, replacing the previous floating modal.
- **Prompt Scheduling builder** — new **Schedule** tab in the bottom panel with a GUI for all four scheduling syntaxes (`<fromto[N]:A || B>`, `<from:N>...</from>`, `<to:N>...</to>`, `<range:A:B>...</range>`): text fields + sliders with a live preview and plain-English "applies from X% to Y%" description. Actions to append to positive/negative prompt or copy to clipboard, plus a collapsible syntax cheat-sheet.

### Autocomplete Improvements
- **Anima-aware artist autocomplete in Style editor** — artist search now uses the active model's tag list (Anima tags for Anima-architecture models, Danbooru for everything else) and adds/strips the `@` prefix to match each architecture's convention.
- **Full autocomplete in Preset editor** — preset content uses the same `PromptTextarea` as the main prompt (tag autocomplete, scheduling highlight, NAI brackets, Ctrl+↑/↓ weights).

### i18n
- Added `bottom_panel.tab.styles` and `bottom_panel.tab.schedule` keys across all 11 supported locales.

---

## What's New in v1.0.7

### Critical Fixes
- **Desktop app launches again (fixes #102, #124)** — v1.0.6 shipped a regression where the installed app closed instantly on Windows (and would have panicked on any desktop platform). The prompt-cleanup reactor and stuck-worker watchdog in `webserver.rs` were swapped from `tauri::async_runtime::spawn` to `tokio::spawn` to unblock the server-only Docker build, but those reactors are started from Tauri's synchronous `.setup()` hook, which runs *before* any Tokio runtime is entered on that thread — so `tokio::spawn` panicked with "there is no reactor running" and killed the process during startup. The spawns are now cfg-gated: desktop builds use `tauri::async_runtime::spawn` (Tauri's runtime handle, works outside a runtime context), while the headless server build (which always calls these from `#[tokio::main]`) keeps using `tokio::spawn`. No other behavioural changes.

---

## What's New in v1.0.6

### Build Fixes
- **Docker image publish restored** — the `build-server` job (which produces the headless Linux server binary that the Docker image wraps) was failing because three `tauri::` references leaked into the server-only build path, which doesn't link the `tauri` crate. The `#[tauri::command]` attribute on `load_gallery_image_png` is now gated behind `#[cfg(feature = "desktop")]`, and the two `tauri::async_runtime::spawn` calls in the prompt-queue cleanup reactor and stuck-worker watchdog (in `webserver.rs`) have been swapped for `tokio::spawn`. No user-visible changes; the desktop installers are functionally identical to v1.0.5.

---

## What's New in v1.0.5

### Bug Fixes
- **Browser mode no longer shows "Not found"** — production installs of MooshieUI couldn't serve the UI in browser mode because the frontend `dist/` directory isn't unpacked next to the installed binary. The embedded web server now falls back to assets compiled into the binary at build time (via `rust-embed`), so opening the browser-mode URL works on every install, not just dev checkouts.
- **Diagnostic logs now include frontend + Rust state** — the "Export Diagnostic Logs" button in Settings previously only captured ComfyUI's stderr. Exported logs now also contain a bounded ring buffer of Rust-side `log::info!`/`warn!`/`error!` output plus a capture of the frontend console (including uncaught errors and unhandled promise rejections). This is critical for diagnosing "button does nothing" bug reports on Windows app mode where users can't open dev tools.

---

## What's New in v1.0.4

### Features
- **JPEG XL (JXL) output support** — generated images can now be saved as `.jxl`, cutting file sizes roughly in half at visually-lossless quality compared to PNG while preserving full metadata. Available as a new format option alongside PNG/JPEG/WebP.
- **Artist Gallery i18n** — the full Artist Gallery page, favourites manager, hover previews, and related prompts are now translated into every supported locale (de, es, fr, it, ja, ko, pt, ru, zh, zh-tw) instead of being English-only.
- **Parallel multi-file model downloads** — when installing split-file models like Anima Preview 3, the diffusion model, text encoder, and VAE now download in parallel with a dedicated progress bar per file that stays visible (with a green ✓) until the whole batch completes. Previously the single shared progress bar blanked out between files, making it look like later downloads had been dropped.

### Bug Fixes
- **"Generation was lost" toast no longer misfires on long queues** — queuing 20+ images would sometimes raise `A Generation was lost due to a connection issue` for pending prompts that were still healthy. The reconciler was comparing activity timestamps against `undefined` (after `enqueue` upgraded an SSE-injected placeholder and dropped `enqueuedAt`), producing `NaN` time differences that bypassed the 30-second grace guard. Both `enqueue()` and `restoreFromSnapshot()` now preserve/stamp `enqueuedAt` correctly, and the reconciler falls back to `enqueuedAt` when no live activity has been recorded yet.
- **Python install recovers from partial extracts** — the one-click setup wizard no longer fails with `failed to create file '...\Lib\EXTERNALLY-MANAGED': The system cannot find the path specified (os error 3)` when a previous run was interrupted mid-extract. The installer now pre-scans `python/cpython-*/` for a missing `python.exe`/`Lib` directory, purges partial extracts before retrying, and falls back to `uv python install --reinstall 3.11` if uv still refuses to re-extract.
- **Artist favourite chips appear in app mode** — typing `@artist_name` in the prompt now surfaces the same favourite heart chips in the Tauri desktop app that already worked in server/browser mode. Direct `fetch` calls to `cdn.mooshieblob.com` were being blocked by the webview's CORS enforcement, so the artist-tag search index silently failed to load. Those JSON fetches are now proxied through a new `cdn_proxy_fetch` Tauri command that reuses the shared reqwest client (scoped to the Mooshieblob CDN origin only — not an open proxy).

---

## What's New in v1.0.3

### Bug Fixes
- **Visual double-queue on single generate fixed** — the queue counter no longer shows 2 when only 1 image is being generated. An SSE `queue_update` event could arrive before the HTTP response from `/prompt`, causing the same prompt_id to be inserted twice in the pending queue (once by `restoreFromSnapshot` and again by `enqueue`). `enqueue` is now idempotent by `promptId`: if an entry already exists (e.g. injected by the SSE snapshot), it's upgraded in place with the real params/mode instead of appending a duplicate.

---

## What's New in v1.0.2

### Bug Fixes
- **Double-queue on single generate fixed** — queuing one image no longer results in two generations. The Generate button now has an in-flight guard that prevents re-submission while a request is in progress, closing a race window between the button click and the server response.
- **Crash in progress store fixed** — `completePrompt` no longer throws `TypeError: can't access property "seed", params is null` when a prompt was restored from the server queue snapshot after a page refresh. Restored prompts have `params: null` by design; the seed is now read safely.
- **Reconciler no longer loops on null-params prompts** — the crash above prevented the restored prompt from being removed from the pending list, causing the reconciler to retry completion every 5 seconds indefinitely. Both issues are resolved together.

---

## What's New in v1.0.0

### Bug Fixes
- **Cancel + requeue no longer triggers a false error** — cancelling the active generation (left-click Cancel) and immediately requeuing previously caused the reconciler to fire a spurious error toast and corrupt the progress state. The cancelled prompt is now removed from the pending queue immediately so the reconciler never acts on it.
- **Admin queue-clear no longer leaves stale reconciler timestamps** — when a moderator or admin clears the queue via the Settings panel, `promptLastActivity` is now flushed alongside the pending prompt list, preventing ghost reconciler completions.

---

## What's New in v0.9.9

### Silent Generation Recovery After Reconnect
- **Images are no longer silently lost on reconnect** — if the SSE connection dropped mid-generation, output images could vanish with no error and no toast. A server-side cache now preserves each output image's temp filename keyed by prompt ID. If the reconciler detects a completed generation with no locally tracked images, it automatically fetches the cached images from the server and finalises the output as normal.
- **Error toast on total recovery failure** — if the server-side cache is also empty (e.g. the server restarted mid-generation), a clear error toast is shown: "A generation was lost due to a connection issue — please try again."

### Error Feedback for Failed Generations
- **Toast on `comfyui:execution_error`** — when ComfyUI reports a generation error (invalid VAE, missing model, validation failure), a descriptive error toast is now displayed rather than silently clearing the queue.

### Auto-Fix for Empty VAE in Split-Model Configurations
- Users with Anima / split-model checkpoints and an empty VAE setting now have the correct VAE automatically selected on next load, preventing the `vae_name: '' not in list` validation error.

---

## What's New in v0.9.5

### Queue Management for Moderators & Admins
- **Clear Queue button** — a new "Queue Management" card in Settings lets admins and moderators wipe the entire generation queue with a two-step confirmation. All held and pending prompts are cancelled, all running workers are interrupted, and every connected client receives a `mooshie:queue_cleared` event so their UI resets immediately.

### Queue Reliability Fixes
- **Faster stuck-job detection** — the reconciler that catches generations lost during SSE downtime now runs every 5 seconds (previously 15s) with a 10-second inactivity threshold (previously 30s). Missed completions are surfaced in roughly 15 seconds instead of up to 45.
- **SSE reconnect sync** — when the SSE connection drops and reconnects, last-activity timestamps are reset so the reconciler picks up in-flight prompts immediately on the next tick rather than waiting for the next inactivity window.

### UX: Password Change No Longer Shown Automatically
- The "Change Password" form in the Account section is now collapsed by default. A single button reveals the three input fields on demand, preventing users from mistaking the always-visible form for a forced password-change prompt.

### CDN CORS Fix (Browser Mode)
- Artist gallery manifest and image index requests are now proxied through the MooshieUI server at `/internal-api/_cdn/…` instead of fetching directly from `cdn.mooshieblob.com`. This eliminates the CORS block that prevented the gallery from loading in browser mode.

---

## What's New in v0.9.4

### Artist Gallery — State Persistence & Tag Display Fixes
- **Gallery state now persists** — switching to the generation screen and back returns you to exactly where you were: same sort mode (including Uniqueness ranking and jitter), page, search query, category filter, and scroll position. If you had a lightbox open, that is also restored.
- **Fixed tag display with escaped parens** — artists like `@mitsu \(mitsu art\)` now render as `mitsu (mitsu art)` in gallery cards, the bottom panel, and the prompt chips, instead of the raw slug form.
- **Category picker z-order fix** — the "Assign category" dropdown no longer slides under the card below it in the grid.

### Artist Favourites — Heart Chip in Generation Settings
- **Heart chip on detected artist tags** — when the positive prompt contains a recognised artist tag (whether typed manually, accepted via autocomplete, or inserted from the gallery) a heart chip appears in the prompt header row. Click it to toggle the artist as a favourite without leaving the generation screen. The chip shows the artist's category colour dot when one is assigned.

### Favourite Artists Quick-Access Tab
- **New "Artists" tab in the bottom panel** — all your favourited artists are available as a scrollable thumbnail grid alongside LoRAs, checkpoints, and images. Click any card to apply the tag to your positive prompt, using the same replace/append confirmation modal as the gallery.
- **Search and filter** — a search box and category filter chips let you find the right artist instantly.
- **Card size slider** — resize the thumbnail grid independently from the gallery, persisted across sessions.

---

## What's New in v0.9.3

### Artist Gallery — Image Caching, Auto-Sort by Artist & Tag Detection
- **Persistent image cache** — artist preview images are now stored in the browser's Cache API so they load instantly on every subsequent visit without re-fetching from the CDN. Works in both the Tauri desktop app and browser mode.
- **Auto-sort gallery by artist** — the gallery can now automatically sort images by the detected artist from generation metadata, grouping your outputs by creator.
- **Improved artist tag detection** — backslash-escaped parentheses in prompts (`@artist \(tag\)`) are now correctly unescaped and matched against the artist index. A secondary slug-form lookup catches additional variants.
- **Clear artist cache** — a new "Artist preview cache" button in Settings → Gallery lets you see how many images are cached and clear them on demand.

### Webserver
- LAN access toggle: the embedded web server now binds to `0.0.0.0` when LAN mode is enabled, and `127.0.0.1` otherwise.

---

## What's New in v0.9.2

### Artist Gallery — Persistent Favourites, Categories & Backup
- **Favourites now persist** across app restarts. Previously the heart button only affected the current session; favourited artists are now saved to disk and restored on launch.
- **User-created categories** — group favourite artists into named categories with custom colours. A 10-colour palette plus a custom colour picker are provided.
- **Per-card category assignment** — a coloured dot next to the heart opens a quick picker to assign/change the category for any favourite. Right-click the heart for the same shortcut.
- **Category filter chips** — when the Favourites filter is active, a chip row lets you narrow to All, Uncategorised, or any specific category, each with its live count.
- **Manage modal** — the new ⚙ Manage button opens a full editor for creating, renaming, recolouring, and deleting categories. Deleting a category keeps its favourites (marks them Uncategorised).
- **Export / import** — back up your entire favourites library (artists + categories + metadata) to a `.json` file, and restore it later with Merge or Replace modes. Uses the native save/open dialog in the desktop app.

---

## What's New in v0.9.1

### Artist Gallery
A new full-screen gallery for browsing Anima-style artists, powered by a Cloudflare R2 CDN index.

- **Paginated grid** — thumbnail cards auto-sized with a logarithmic size slider (100–400 px). Card count and layout adjust automatically.
- **Live search** — typing in the search box filters the grid in real-time; results replace the normal paginated view without a dropdown.
- **Sort modes** — sort by post count, alphabetical name, or **Uniqueness** (a log-normal hidden-gem score that surfaces artists with a distinctive style not yet overexposed). Uniqueness can be reshuffled with ↻ Rotate.
- **Pagination controls** — Prev/Next buttons, a **⚄ Random** button to jump to a random page, and a direct page-number input (press Enter or ↵ to jump).
- **Favourites** — heart (♡/♥) toggle on every card; a toolbar button filters the grid to show only favourited artists. Session-scoped.
- **Copy on hover** — a **Copy** button appears on each card on hover; right-clicking also copies the tag. The card border flashes green on copy.
- **Card slide-in animation** — cards animate in with a staggered slide-from-right effect whenever the sort, direction, or favourites filter changes.
- **Lightbox** — click any card to open an instant full-screen preview (shown immediately from cached index data; aliases are patched in from the shard in the background).
  - Click the image to zoom (1× → 1.5×, spring easing). **Zoom state persists** across lightbox close/reopen.
  - Artist name links to Danbooru for quick tag lookup.
  - Prev/Next navigation with keyboard arrow-key support.
- **Generation parameters modal** — an ℹ gen params link in the gallery header shows the exact model stack, sampler settings, and prompt template used to generate the preview images.

---

## What's New in v0.9.0

### Fix: Flashing Console Window on Windows
- **Eliminated the flickering window** that appeared every 5 seconds while the GPU Status panel was open. `nvidia-smi.exe` was being spawned without the `CREATE_NO_WINDOW` flag, causing Windows to briefly show a console window each cycle.
- Applied `CREATE_NO_WINDOW` to all subprocess spawns in the Windows build: `nvidia-smi`, `detect_compute_capability`, export-logs diagnostics (python/nvidia-smi), and the PowerShell clipboard reader.

### ComfyUI No Longer Opens a Browser Window
- Added `--disable-auto-launch` to every ComfyUI process spawn (single-GPU and multi-GPU worker paths). ComfyUI previously attempted to open a browser tab on startup; MooshieUI is the frontend so this was unnecessary.

---

## What's New in v0.8.9

### Attention Backend Selection
- **Configurable attention backends** — choose between SageAttention v1/v2 and FlashAttention v1/v2 for faster inference on NVIDIA GPUs (Ampere+).
- **Setup wizard integration** — optional Advanced Options section during first-run install lets you pick an attention backend before installation.
- **Settings page control** — switch attention backends at any time from Settings → Performance. Packages are installed/uninstalled automatically.

### Setup Wizard Language Selector
- **Language picker on first page** — a globe-icon dropdown at the top of the setup wizard lets you choose your language before installation begins.
- **Automatic system language detection** — on first launch, the wizard detects your OS language and selects it if supported (11 languages available). Falls back to English otherwise.

### Model Architecture Detection
- **Tensor-based architecture inference** — models without ModelSpec metadata now get their architecture detected from safetensors tensor key patterns (Flux, SDXL, SD 1.5, SD3, AuraFlow, PixArt, HunyuanDiT, Stable Cascade, Kolors).
- **No more "unknown" architecture** — the vast majority of safetensors models will now show correct architecture automatically.

### Model Hashes
- **AutoV2 hash display** — the model info panel now shows the CivitAI-compatible AutoV2 hash (first 10 chars of SHA256) with a copy-to-clipboard button.
- **Computed on model load** — hash is calculated when you select a checkpoint and displayed alongside other model metadata.

### i18n
- All new features fully localized across all 11 supported languages.

---

## What's New in v0.8.8

### Case-Insensitive Usernames

- **Usernames are now case-insensitive** — logging in as "Alice", "alice", or "ALICE" all resolve to the same account. New accounts are stored in lowercase.
- **Automatic migration on startup** — existing accounts, sessions, and gallery directories are normalized to lowercase on first launch. Duplicate accounts that collapse to the same name are deduplicated (first occurrence wins).
- **Gallery directory rename** — mixed-case per-user gallery folders (e.g., `users/Alice`) are automatically renamed to lowercase (`users/alice`) so images remain accessible after the migration.

---

## What's New in v0.8.7

### Logout Button

- **Logout in Settings** — browser-mode users now have a "Log Out" button in the Account section of Settings. Clicking it invalidates the server-side session token and returns to the login screen. Localized in all 11 languages.
- **Backend logout endpoint** — new `POST /internal-api/_auth/logout` route properly invalidates the session token on the server, not just the browser.

### Bug Fix

- **Face Detailer pip install error in browser mode** — `FaceFixSettings.svelte` no longer attempts to run `installPipPackage()` in browser mode, which previously failed with "No such file or directory" because `pip`/`uv` don't exist on the web server. The `isBrowserMode` guard already existed in `GenerateButton.svelte` but was missing from the settings component.

---

## What's New in v0.8.6

### Bot Review Fixes (from v0.8.5 PR feedback)

- **Rust API error propagation** — `api_post()` in both `client.rs` and `gpu_manager.rs` now uses `?` instead of `unwrap_or_default()` when reading response text, so transport/body-read errors properly propagate instead of being silently swallowed as empty responses.
- **Whitespace-tolerant empty body check** — `text.trim().is_empty()` replaces `text.is_empty()` so whitespace-only responses from ComfyUI endpoints (e.g. `/interrupt`, `/free`) are correctly treated as empty rather than failing JSON parse.
- **Clipboard MIME type consistency** — Canvas fallback in `copyBlobToClipboard()` now explicitly resets `mimeType` to `"image/png"` so the clipboard item's declared type always matches the actual PNG bytes produced by the canvas.
- **Face detector SHA256 verification** — `GenerateButton.svelte` now passes the expected SHA256 hash when downloading the default Anzhc YOLO11n Face Seg model, matching the integrity verification already used in `FaceFixSettings.svelte`.
- **Title case fix** — "face detailer" → "Face Detailer" in the downloading message across 5 locale files (en, fr, it, pt, es) for consistency with the rest of the UI.

### Release Workflow Improvement

- **Bot review triage step** — The `/release` prompt now includes a structured assessment framework for bot review comments (gemini-code-assist, Copilot) with classification categories, rather than blindly trusting all suggestions.

---

## What's New in v0.8.5

### UI Terminology & Tips Improvements

- **"Upscale" renamed to "Refiner"** in all UI labels across 11 languages — buttons, tooltips, history panel, and context menus now consistently say "Refiner" to better reflect what the feature does (re-denoising at higher resolution, not simple upscaling). Internal variable names and API keys are unchanged.
- **"Face Fix" renamed to "Face Detailer"** in all UI labels across 11 languages — aligns with the community-standard "ADetailer" terminology. The feature title, tooltips, downloading messages, and settings paths all use the new name.
- **Tip #4 (CFG) rewritten** — replaced the misleading "7-10 is best" advice with architecture-aware guidance: "CFG depends on model architecture and sampler. Start with the model's recommended range — higher isn't always better."
- **Tip #5 (Sampler) rewritten** — replaced the inaccurate "DDIM fast, Euler stable, DPM++ flexible" ranking with correct advice: "Sampler choice rarely matters — the Euler family works well with most models. Only change if the model architecture requires it (e.g. Turbo, LCM)."
- **Tip #8 updated** — wording now references "refiner" instead of "upscale" for consistency with the renamed UI.

### Face Detection Model Upgrade

- **Default face detector changed to Anzhc YOLO11n Face Seg** — replaces YOLOv8m as the recommended model. The new model uses YOLO11 architecture with face segmentation (not just bounding boxes), producing cleaner masks for the face detailer pipeline. Commit-pinned to a specific HuggingFace revision with SHA256 verification.
- **YOLOv8n kept as lightweight fallback** — users who prefer a smaller/faster model can still select it from the dropdown.
- **Download URL handling updated** — the generate button now uses a URL lookup map for models from different HuggingFace repos, instead of assuming all detectors come from `Bingsu/adetailer`.

### Bug Fixes

- **Fix interrupt generation 500 error (browser mode)** — `api_post()` in both the single-client and multi-GPU code paths unconditionally called `resp.json()`, but ComfyUI's `/interrupt` and `/free` endpoints return empty bodies. This caused a deserialization error surfaced as HTTP 500. Now reads response as text first and returns `null` for empty bodies.
- **Fix clipboard copy SecurityError through Cloudflare** — `fetch()` on `blob:` URLs is blocked by CSP policies injected by Cloudflare proxies. Added an `<img>` + canvas fallback that bypasses `connect-src` restrictions by using the `img-src` CSP directive instead. Both `copyBlobToClipboard` and the browser-mode `copyToClipboard` path now gracefully fall back when `fetch` fails on blob URLs.

---

## What's New in v0.8.4

### Quality Tags for All Users

- **Quality tags settings accessible to all users** — the auto quality tags controls (toggle, customization, per-model tag editing for Anima/Illustrious/Nanosaur) were previously hidden inside the admin-only Performance section. They are now in their own standalone "Quality Tags" section visible to all users, regardless of role.

---

## What's New in v0.8.3

### Bug Fixes

- **Fix image not displaying after generation (browser mode)** — two related bugs caused `ERR_FILE_NOT_FOUND` for generated images when running through Cloudflare/browser mode:
  1. **Backend alias race condition** — the cleanup reactor removed the prompt ID alias mapping before SSE streams could resolve it for the `node: null` completion event. Alias cleanup is now deferred by 5 seconds.
  2. **Stale blob URL in PreviewImage** — `embedTempMetadata` replaced and revoked the output image's blob URL without updating `progress.lastOutputImage` or `modeLastOutput`. Now updates all progress store references before revoking.

---

## What's New in v0.8.2

### Bug Fixes

- **Fix upscale method label** — the upscale method dropdown was showing a raw locale key (`generation.upscale.method_label`) instead of the translated label. Corrected to use the existing `generation.upscale.method` key.
- **Fix lightbox blob URL crash on metadata rescan** — `rescanMetadata()` now closes the lightbox before revoking session blob URLs, preventing `ERR_FILE_NOT_FOUND` errors when the lightbox was displaying a blob-backed image during a gallery rescan.

---

## What's New in v0.8.1

### Reconciler Alias Resolution Fix
- **Queue query aggregates all GPU workers** — the `get_queue` handler now queries every GPU worker's ComfyUI queue instead of only the primary, ensuring prompts on any worker are visible to the frontend reconciler.
- **Prompt ID alias resolution in queue responses** — real ComfyUI prompt IDs are now translated back to the `gen-*` placeholder IDs the frontend tracks, preventing the reconciler from falsely concluding a running prompt has vanished.

### Activity-Guarded Reconciler
- **30-second activity window** — prompts that received an SSE event (executing, progress) within the last 30 seconds are never reconciled, even if the queue query momentarily misses them. This prevents tab-switching within the app from killing in-progress generations.
- **Proper cleanup** — the activity timestamp map is cleaned up on prompt completion and error, preventing unbounded memory growth.

---

## What's New in v0.8.0

### Non-Blocking Generation (Cloudflare 524 Fix)
- **Instant HTTP response** — the `generate` command now returns a placeholder prompt ID immediately and submits to ComfyUI workers in the background. Previously the request blocked for up to 300 seconds waiting for a GPU worker, which caused Cloudflare 524 timeout errors on LAN/cloud deployments.
- **Prompt ID alias system** — an alias layer maps ComfyUI's real prompt IDs back to the placeholder IDs the frontend received, so all SSE events (progress, preview, completion) are transparently rewritten. No frontend changes required.
- **Background error handling** — if submission fails after the response was already sent, an `execution_error` event is emitted so the frontend clears the stuck generation state.

### Stuck-Worker Watchdog
- **Automatic recovery** — a periodic watchdog (every 60 seconds) detects GPU workers that have been reserved for longer than 10 minutes with no corresponding queue entry, and forcibly releases them back to idle. This prevents the "generate button does nothing" bug caused by missed WebSocket completion events.

### Clipboard Copy Fix (Browser Mode)
- **Server URL preferred over blob URLs** — the copy-to-clipboard flow now constructs a proper `/internal-api/_gallery/` URL when the image's `fullImageUrl` hasn't been set yet, instead of falling back to a blob URL that fails with `SecurityError` through Cloudflare's proxy.
- **Graceful fetch fallback** — blob URL fetch errors are now caught and handled instead of throwing to the user.

### Tauri Plugin Version Sync
- **`@tauri-apps/plugin-fs` bumped to 2.5.0** — syncs the npm package with the Rust crate (Dependabot had bumped only the Rust side), fixing the CI build failure in v0.7.9.

---

## What's New in v0.7.9

### Multi-GPU Worker Backend
- **SwarmUI-style multi-GPU dispatch** — new `GpuManager` distributes generation prompts across multiple ComfyUI worker processes, each pinned to a specific GPU via `CUDA_VISIBLE_DEVICES`. Workers are selected using LRU (least-recently-used) scheduling with atomic reservation to prevent double-dispatch.
- **Per-worker process lifecycle** — each GPU worker spawns its own ComfyUI subprocess on a dedicated port with independent health checks, WebSocket connections, and graceful shutdown.
- **Auto-detection and configuration** — `detect_gpus()` queries `nvidia-smi` to discover available GPUs; `auto_configure_workers()` generates a default `gpu_workers` config array. Workers can be individually enabled/disabled with custom labels and VRAM modes.
- **Transparent fallback** — when only one worker is configured, the system behaves identically to the previous single-process model with zero overhead.

### GPU Status Panel (Settings)
- **Live GPU monitoring** — new "GPU Workers" section in Settings displays real-time stats for every GPU: VRAM usage bar, GPU utilization %, temperature, power draw, and worker status badges (idle/running/starting/error).
- **Visible to all users** — the GPU panel is not admin-gated, so every user can see system GPU health without needing `nvidia-smi` access.
- **Auto-refresh** — stats poll every 5 seconds via `nvidia-smi` merged with internal worker status.
- **Dual-mode support** — works in both Tauri desktop and browser/server mode via a dedicated `GET /internal-api/_gpu_stats` endpoint.

### Backend Infrastructure
- **Worker-aware prompt queue** — `PromptQueue` now tracks which worker is handling each prompt, enabling correct idle/error state transitions on completion.
- **Configurable GPU workers** — `AppConfig` gains a `gpu_workers` array (`GpuWorkerConfig` structs) with `gpu_index`, `port`, `enabled`, `label`, and `vram_mode` per worker.
- **Server mode multi-worker startup** — `mooshieui-server` starts all configured workers in parallel with health-check gates before accepting requests.

---

## What's New in v0.7.8

### Model Hub Access Control
- **Per-user Model Hub permission** — new `can_use_modelhub` field on account records lets admins toggle Model Hub access per user. Backend enforces gating on all model-hub commands; frontend hides the nav button when access is denied.
- **Account actions modal** — admin and moderator account lists now surface action buttons (role change, delete, storage limit, Model Hub toggle) behind a cog-icon modal instead of inline buttons.

### Upscaler Model Migration
- **Safetensored upscaler models** — upscaler dropdown now recommends 7 models from the `AshtakaOOf/safetensored-upscalers` HuggingFace repo: SPAN 2×/4×, OmniSR 2×/3×/4×, and DAT 4×. Each entry includes a short description.
- **Scale-factor regex updated** — `extractScaleFromModel` now handles prefix-style names (e.g., `2x_OmniSR`) in addition to suffix patterns.

### Security Hardening
- **Command ACL expansion** — `save_image_file` and `upload_image` added to `ADMIN_ONLY_COMMANDS`, preventing non-admin users from writing arbitrary files.
- **Path traversal sanitization** — `save_to_gallery_in_dir` now strips directory separators, dots, and backslashes from `prompt_id` and extracts only the basename from filenames before joining paths.
- **Mod privilege-escalation guard** — moderators can no longer set storage limits on admin accounts.
- **Blob URL memory-leak fixes** — preview and lightbox blob URLs are now revoked when replaced or closed, preventing unbounded memory growth.
- **Clipboard copy response check** — `copyBlobToClipboard` now verifies `resp.ok` before reading the blob.
- **Prompt-schedule regex tightened** — weight patterns narrowed from `[\d.]+` to `\d+(?:\.\d+)?` to reject malformed values like `1.2.3`.
- **Autocomplete `<fromto>` fix** — `getCurrentTagFragment` now detects `<fromto>` blocks and avoids splitting on commas inside them.

### Clipboard Read for HTTP Contexts
- **Native OS clipboard read** — when the browser Clipboard API is unavailable (HTTP, non-secure contexts), clipboard image reads fall back to server-side native tools (`wl-paste`/`xclip` on Linux, `osascript` on macOS, PowerShell on Windows).

### Docker
- **FaceDetailer libxcb fix** — added `libxcb1` to the Docker image so FaceDetailer's OpenCV dependency loads without missing-library errors.

### Dependencies
- Merged 7 Dependabot PRs — `@tauri-apps/plugin-updater` 2.10.1, `serde` 1.0.219, `serde_json` 1.0.140, `reqwest` 0.12.15, `tokio` 1.44.2, `uuid` 1.16.0, `tauri-plugin-updater` 2.7.0.

---

## What's New in v0.7.7

### Full i18n Coverage
- **40+ hardcoded English strings localized** — toast messages, context menu labels, panel collapse/expand titles, drop overlay texts, alt attributes, ON/OFF toggles, ControlNet install status messages, and clipboard errors are now all routed through the `locale.t()` system with translations for all 11 supported languages (English, German, Spanish, French, Italian, Japanese, Korean, Portuguese, Russian, Chinese, Traditional Chinese).

### Browser-Mode Clipboard Improvements
- **Interrogate from clipboard in browser mode** — the "Interrogate Clipboard" feature now works on headless servers by reading images directly via the Web Clipboard API instead of relying on the unavailable Tauri clipboard command.
- **`readClipboardImageSafe` fallback** — new clipboard utility that automatically falls through from the native Tauri command to the browser Clipboard API, used by both ControlNet image paste and generation input paste.
- **Simplified gallery clipboard flow** — removed redundant `navigator.clipboard?.write` feature-detection guard in favor of the unified `writeBlobToClipboard` helper, which already handles insecure-context fallback internally.

### Bug Fixes
- **Face fix model hash updated** — the YOLOv8n face detection model SHA-256 hash was corrected to match the current upstream file, preventing false integrity failures during download.
- **Docker OpenCV fix** — added `opencv-python-headless` to the Docker build so ControlNet preprocessors that depend on OpenCV work out of the box.

---

## What's New in v0.7.6

### Pip Install Fix
- **Fixed pip path resolution** — custom node and pip package installs failed with "No such file or directory (os error 2)" when the `uv` tool wasn't available. The fallback pip path was constructed with string formatting instead of proper OS path joining, breaking on paths with spaces or unusual separators. All 4 affected locations now use `PathBuf::join()`.

### Moderator Account Creation
- **Moderators can now create accounts** — the "Add Account" button was only visible to admins despite the backend already permitting moderators to create accounts. The button now appears in the moderator account management section.

### Browser-Mode Clipboard Copy
- **Image copy works on headless servers** — copying images in browser mode failed on servers without `xclip`/`wl-copy` installed. The copy flow now falls through from server-side clipboard to the browser's native Clipboard API (available over HTTPS), so copy works without any tools installed on the server.

### UI Polish
- **Username tooltip on hover** — account list entries now show the full username on mouseover, so long names truncated by narrow windows are still readable.

---

## What's New in v0.7.5

### Generation Reliability Fix
- **SSE race condition resolved** — fixed a timing bug where the `output_image` handler (async HTTP fetch) could lose the race against the synchronous `executing: node=null` completion event, causing generated images to silently disappear despite successful execution. In-flight image fetches are now tracked and awaited before finalizing output.

### Right-Click Copy with Metadata
- **MooshieSaveImage outputs RGBA** — the custom ComfyUI output node now produces RGBA PNGs (alpha=255) instead of RGB, ensuring the alpha channel is available for stealth metadata embedding
- **Server-side metadata embedding** — new `_embed_temp_metadata` endpoint allows the browser to embed stealth alpha metadata into temp images without serializing multi-MB image data over JSON
- **Automatic blob URL upgrade** — in browser mode, generated images are displayed immediately and then silently upgraded with metadata-embedded versions in the background, so right-click → Copy Image includes stealth alpha metadata from the start

### Clipboard & Lightbox Reliability
- **Persist promise tracking** — gallery image persistence is now tracked with per-image promises, eliminating race conditions where clipboard copy or lightbox display tried to use gallery URLs before the image was saved
- **Lightbox URL upgrade** — lightbox now shows the blob URL immediately and upgrades to the gallery URL once persistence completes, instead of waiting or showing a broken reference

---

## What's New in v0.7.4

### Image Storage Limits & Expiry
- **Per-user storage limit** — 2 GB default storage quota per user; admins and moderators can adjust limits per account via the API
- **Automatic image expiry** — gallery images expire after 7 days and are cleaned up automatically every 30 minutes
- **Expiry warning banners** — amber warning banners in the gallery and bottom panel remind users to download images before they expire, with a count of images expiring within 24 hours
- **Storage usage display** — users see their current storage usage and limit in the gallery UI
- **Admin exemption** — admin and localhost galleries are exempt from both expiry and storage limits

### Server-Mode Bug Fixes
- **Model commands in browser mode** — `hash_model_file`, `get_model_install_dirs`, `find_model_by_hash`, `read_modelspec`, and Civitai info commands now work correctly in headless server mode
- **Interrogation in server mode** — WD14 tagger / interrogation feature now available in headless server mode (previously desktop-only)
- **SSE connection stability** — reduced SSE keepalive interval from 30s to 15s to prevent Cloudflare Tunnel disconnects
- **Expanded moderator permissions** — moderators can now manage accounts, view system info, and access model tools (with privilege escalation guards)
- **YOLOv8m face model hash** — corrected the SHA256 hash for the face detection model used by FaceFix

### i18n Updates
- Added gallery expiry and storage translation keys across all 11 supported languages

---

## What's New in v0.7.3

### Headless Server Mode + Docker/K8s Support
- **Headless server binary** — `mooshieui-server` runs without Tauri/webkit, serving the Svelte frontend via embedded axum. Designed for Docker and K8s deployments
- **Dockerfile** — multi-stage build (Node → Rust → CUDA runtime) with ComfyUI + PyTorch pre-installed
- **docker-compose.yml** — GPU passthrough, persistent volumes, optional Cloudflare Tunnel sidecar
- **K8s manifests** — namespace, PVCs, configmap, secret, deployment + service with GPU resource limits and health probes
- **Cargo feature gating** — all Tauri dependencies behind `desktop` feature flag; `server` feature for headless binary
- **CI/CD** — release workflow builds server binary, publishes Docker image to GHCR with semver + latest tags

### Auth Lockdown
- **No open access** — remote users must authenticate; self-registration disabled (admin creates accounts)
- **Stored admin role** — accounts can now have `"admin"` role for full remote access (account management, settings, filesystem operations)
- **Env-var admin seeding** — `MOOSHIEUI_ADMIN_USER` + `MOOSHIEUI_ADMIN_PASS` environment variables seed the initial admin account on first boot
- **Model downloads for users** — `download_model` command moved from moderator-only to user level

### Server Update Notifications
- **Update check endpoint** — `GET /internal-api/_check_update` queries GitHub Releases API for newer versions (admin/moderator only)
- **Redeploy banner** — admin and moderator users in browser mode see a notification when a new version is available: "MooshieUI vX.Y.Z is available — please redeploy to update!"
- **Desktop updater unchanged** — Tauri auto-updater continues to work as before for desktop users

---

## What's New in v0.7.1

### Prompt Scheduling (FromTo)
- **Timestep-based prompt scheduling** — apply specific prompt tags only during certain portions of the denoising process, giving you fine-grained control over when concepts appear during generation
- **MooshieUI syntax** — `<from:0.5>text</from>` (apply from 50% onward), `<to:0.8>text</to>` (apply up to 80%), `<range:0.2:0.8>text</range>` (apply between 20%–80%)
- **SwarmUI syntax** — `<fromto[0.5]:cat, dog>` swaps between two phrases at the specified timestep, with `,`, `|`, and `||` separators supported
- **Visual highlighting** — scheduling blocks glow with a gold border in the textarea so you can see at a glance which tags are scheduled
- **Visual helper panel** — collapsible panel below the prompt shows each scheduled segment with a mini range bar and percentage labels
- **Full autocomplete support** — tag autocomplete works normally inside scheduling blocks, preserving the wrapper syntax when accepting suggestions
- **Clean metadata** — prompts in image metadata show all tags without scheduling syntax; scheduling info is stored in a separate `mooshie_prompt_schedule` field for round-trip clarity
- **Zero overhead** — when no scheduling tags are used, the workflow is identical to before (no extra nodes)
- **Backend support** — uses ComfyUI's built-in `ConditioningSetTimestepRange` + `ConditioningCombine` nodes; works with txt2img, img2img, and inpainting

### i18n Updates
- Added `generation.prompts.scheduling` and `generation.prompts.scheduling_segments` translations across all 11 supported languages

---

## What's New in v0.7.0

### Enhanced Account Management
- **Searchable account list** — filter accounts by username with a real-time search box
- **Sortable columns** — sort by Name, Date Joined, or Last Online with ascending/descending toggle
- **Online-first grouping** — online users always appear at the top regardless of sort column
- **Scrollable account list** — shows 6 accounts at a time with smooth scrolling for larger lists
- **Account timestamps** — tracks when each account was created and when they were last active (persisted to disk every 60 seconds)
- **Delete confirmation with data retention** — deleting an account now shows a confirmation dialog with a "Keep user data" checkbox; when checked, gallery images are preserved and restored when an account with the same username is re-created

### SSE Image Delivery Fix
- **Temp-file based image delivery** — preview and output images are now saved to temporary files and delivered via lightweight JSON references over SSE, fixing dropped images when using Cloudflare tunnels or reverse proxies that reject large SSE payloads
- **Dual-path emission** — Tauri desktop mode still receives full base64 inline for maximum performance; browser/LAN mode uses the temp-file path

### Windows GPU Detection Fix
- Fixed GPU detection and CUDA mismatch error on Windows systems

### i18n Updates
- Added missing `gallery.saving` and `gallery.toast.copying` translations across all 10 supported languages

---

## What's New in v0.6.9 — The "Nice" Update

### Compare Grid Fixes
- **Model switching actually works now** — compare grid cells now properly capture and apply split-model fields (`diffusionModel`, `clipModel`, `clipType`, `modelspecArchitecture`), so each cell truly generates with its own model instead of silently reusing whichever model was last selected
- **Smart generation order** — cells are sorted by model before queuing so all cells using the same model generate consecutively, minimizing expensive ComfyUI model swaps

### Compare Grid Visual Improvements
- **Full-coverage color borders** — cell color coding now renders as an overlay that covers the entire panel including the sticky mode selector and generate button sections (previously hidden behind opaque backgrounds)
- **Pulsing glow effect** — active cell border has a subtle animated glow that pulses to clearly indicate which cell is being edited
- **Rounded corners** — compare border overlay uses 6px rounded corners for a polished look

---

## What's New in v0.6.8

### Anima Preview 3 Support
- **One-click Anima Preview 3 setup** — added to the recommended models list with split-model auto-download (diffusion model, Qwen 3 CLIP, and Qwen Image VAE) and tuned defaults (30 steps, CFG 4, er_sde sampler)
- Optimized upscale and face fix defaults for Anima Preview 3 (10 upscale steps at 0.3 denoise, 10 face fix steps)

---

## What's New in v0.6.7

### Security: Supply Chain Hardening
- **SHA256 verification for YOLOv8 model downloads** — `face_yolov8m.pt` and `face_yolov8n.pt` are now verified against known-good hashes after download; a mismatch deletes the file and returns an error rather than silently running a corrupt or tampered model
- **SHA256 check on cached files** — previously downloaded models are re-verified on next use; a tampered cached file is re-downloaded rather than trusted
- **Pinned `ultralytics` version** — the face fix dependency is now installed as `ultralytics==8.4.34` instead of an unpinned `ultralytics`, preventing a malicious future PyPI release from being pulled automatically
- **`npm audit` and `cargo audit` in CI** — release builds now run dependency vulnerability scans for both frontend and Rust crates
- **Pre-commit enforcement** — the pre-commit agent now flags any `installPipPackage()` call that omits a `==version` pin as a blocking error

### Docs Fix
- Corrected README: MooshieFaceFix uses the `ultralytics` Python package with `.pt` PyTorch weights for YOLOv8 detection (not ONNX Runtime). ONNX Runtime (`ort` crate) is used only for the WD EVA02 image tagger (Describe feature)

---

## What's New in v0.6.6

### Compare Grid
- **XYZ compare grid** — new Compare tab in the bottom panel lets you create a grid of cells, each with its own generation parameters. Change prompts, checkpoints, samplers, seeds, or any setting per cell to compare results side by side
- **Grid generation** — pressing Generate with multiple cells queues all cells sequentially with a shared random seed for consistent comparisons
- **Grid stitching** — completed grids are automatically stitched into a single image with per-cell labels showing only what differs (e.g., "blue eyes" vs "green eyes") and a MooshieUI watermark
- **Spreadsheet-style naming** — cells use A1/B1/C1 labels; position-stable colors so each grid slot always has the same ring color
- **Add/remove columns & rows** — new cells clone the adjacent neighbor for quick parameter tweaking

### Face Fix Compositing Fix
- Fixed a square-box artifact in the face fix node caused by incorrect mask compositing — replaced hard-cutoff blending with smooth cosine falloff

### i18n
- Compare Grid strings fully localized in all 11 languages

---

## What's New in v0.6.5

### Scroll-to-Adjust Sliders
- **Click-to-capture scroll wheel** — click any slider thumb or its value label to "capture" it, then use the mouse scroll wheel anywhere on the page to adjust the value. Click outside the slider to release
- **Glow indicator** — a pulsing indigo glow animation highlights the captured slider so you always know which control the scroll wheel is adjusting
- Applied to all 20 range inputs: Steps, CFG, Batch, Denoise, Scale, Tile Size, Soft Guidance, Face Fix (denoise/steps/guide size), ControlNet (strength/start%/end%), LoRA strengths, and card size sliders

### Windows Updater Fix
- Changed Windows update installer to `quiet` mode — the previous `passive` mode still showed the uninstall/reinstall wizard on some systems. Quiet mode runs the update entirely in the background with no UI

---

## What's New in v0.6.4

### UI Polish
- **Card size sliders** — bottom panel Images and LoRA tabs now each have a range slider to adjust card size on the fly (persisted across sessions)
- **Always-visible cancel button** — the Cancel button is now always shown in the generation footer; greyed out when idle, red when a generation is running
- **Swap panels button** — new horizontal-arrows button next to the mode selector to swap left/right generation panels
- **Autocomplete mid-prompt fix** — tag autocomplete now works correctly when the cursor is in the middle of a prompt, not just at the end
- **Button spacing** — slightly increased gap between Generate and Cancel buttons; Cancel button is wider for easier targeting
- **Taller generation footer** — increased bottom padding on the sticky footer to prevent overlap with the Windows taskbar

### Open Model Folders
- New "Open Model Folders" section in Settings → Paths with buttons to open each model category directory (Checkpoints, LoRAs, VAE, Upscalers, Face Fix, Embeddings, ControlNet, CLIP/T.Enc, Diffusion) directly in the native file explorer
- If a category has multiple configured directories, a picker dialog lets you choose which one to open
- Directories are created automatically if they don't exist yet

### Windows Updater Fix
- Reverted Windows update installer to `passive` mode — fixes a regression in v0.6.2 where the installer showed a full uninstall/reinstall wizard instead of updating silently

### i18n
- Added all new UI strings to all 11 supported languages (de, es, fr, it, ja, ko, pt, ru, zh, zh-tw, en)

---

## What's New in v0.6.3

### Nanosaur 1.2B Support
- Full support for the Nanosaur 1.2B-Preview model — a 1.2B parameter DiT with 96-channel DINOv3 VAE and Gemma 3 text encoder
- Custom ComfyUI nodes (NanoSaurLoader, NanoSaurLatentFormat, VAE wrapper) are auto-deployed on startup
- Architecture auto-detection applies recommended settings: 40 steps, CFG 7, euler sampler, simple scheduler, 896×1152 resolution
- Sampler settings panel shows a Nanosaur recommendation bar with one-click apply
- Quality tag customization in Settings for Nanosaur models
- Latent preview support with Ridge-regularised RGB factors derived from the full VAE encoder

### Windows Clipboard Performance
- Clipboard copy on Windows is now instant — uses `SetFileDropList` instead of decoding/re-encoding the image through .NET `System.Drawing`
- Preserves PNG metadata (generation parameters) in the copied file

### Bug Fixes
- Fixed error messages being invisible on dark theme (text-red-800 → text-red-400)

### i18n
- Added Nanosaur locale keys to all 11 supported languages

---

## What's New in v0.6.2

### Update Reliability Improvements
- Added version mismatch detection: if an update is applied but the running version doesn't match the expected version, a warning is shown with a link to download manually
- Windows update installer now uses `basicUi` mode instead of silent `passive` mode, making the update progress visible and reducing cases where the installer appeared to hang

### i18n
- Added `updater.version_mismatch` translation key to all 11 supported locales (de, es, fr, it, ja, ko, pt, ru, zh, zh-tw)

---

## What's New in v0.6.1

### Fixed Lightbox Metadata for Session Images
- Fixed metadata panel showing empty in the lightbox when viewing images from the preview pane or bottom panel
- Session images now display their generation parameters (prompt, model, sampler, seed, etc.) immediately without waiting for the async gallery save to complete
- Previously the lightbox only loaded metadata from disk, ignoring in-memory metadata that session images already had

---

## What's New in v0.6.0

### Fixed Clipboard Copy
- Fixed image clipboard copy silently failing on Linux — the "Copied to clipboard" toast appeared but pasting produced nothing
- Restored native platform clipboard tools (`xclip`/`wl-copy` on Linux, `osascript` on macOS, PowerShell on Windows) replacing the broken `arboard`-based Tauri clipboard plugin which doesn't work reliably on Linux/Wayland
- Affects all copy actions: preview pane, bottom panel, and gallery lightbox

### Custom Gallery Storage Path
- New **Gallery location** setting in Settings › Gallery lets you choose any directory to store generated images
- Useful for pointing the gallery at a larger drive or a shared network folder
- Browse to select a folder or reset to the default `{data_dir}/gallery` location
- When moving installations, the gallery is preserved in place (not copied) to avoid duplicating potentially hundreds of gigabytes of images

### Prevent Recursive Installation Move
- Installation move now detects and blocks recursive nesting (moving into a subdirectory of itself or to a parent directory)
- Added a depth limit safety net (`MAX_COPY_DEPTH = 64`) to `copy_dir_recursive` to prevent infinite loops if overlap detection is somehow bypassed
- The copy function now skips the destination directory if it appears inside the source tree

---

## What's New in v0.5.9

### Bug Fix: Import Images from Directory
- Fixed a bug where "Import images from directory" in Settings showed an "Importing..." status but images never appeared in the gallery
- The gallery now refreshes automatically after a successful import without requiring a manual reload

---

## What's New in v0.5.8

### Manual Save Mode
- New **Manual save mode** setting in Settings › Gallery: when enabled, generated images are not auto-saved to the internal gallery
- A **Save to folder** button appears on each image (grid hover, list view, and lightbox) to write the image — with full embedded metadata — to a directory of your choice
- Configure one or more save directories; if multiple are set, a picker prompts you to choose on each save
- Per-directory browsing via the native folder picker
- All 11 locales fully translated

### LoRA Panel Image Caching
- CivitAI preview images in the LoRA bottom panel now load through the Rust backend with your CivitAI API key, fixing the white question-mark placeholder caused by unauthenticated CDN requests
- Images are cached to disk (`{data_dir}/image_cache/`) with a 7-day TTL so they load instantly on subsequent app launches without re-downloading
- Navigating between preview images (next/prev) pre-resolves the adjacent image in the background

---

## What's New in v0.5.7

### Mugen Model Support
- Added support for Mugen (CabalResearch/Mugen) — an SDXL architecture model using a Flux2 VAE and rectified flow scheduling
- MooshieUI automatically detects Mugen checkpoints by filename and applies the correct generation pipeline: `ModelSamplingSD3` (shift=10) for rectified flow and `VAEDecodeTiled` for the Flux2 VAE
- Bundled the SDXL-Flux2VAE custom node as a flat deployment to fix a circular import issue that prevented the model-loading patch from applying

### PI-Chan Discord Bot Support
- MooshieUI images now embed `mooshie_extra` metadata alongside the existing `sui_image_params` block
- PI-Chan will display "MooshieUI Parameters" instead of "SwarmUI" for MooshieUI-generated images
- `mooshie_extra.software` acts as the detection marker; future MooshieUI-exclusive params prefixed with `mooshie_` appear automatically in PI-Chan embeds
- Full backward compatibility — SwarmUI and other parsers ignore the new key

### Model Hub Download Hardening
- Pasting a HuggingFace model page URL (without `/resolve/`) now shows a clear error before attempting any download
- Downloads that return `Content-Type: text/html` are rejected with a user-facing error instead of silently writing an HTML file as `.safetensors`
- Zero-byte leftover files from failed downloads are cleaned up and re-downloaded rather than being treated as complete
- Error messages now include a formatted example of the correct `/resolve/main/` URL format

---

## What's New in v0.5.6

### LoRA Metadata Fetching — Path Resolution Fixed
- Fixed LoRA metadata and CivitAI images not loading for models stored in extra model directories (`extra_model_paths`)
- `resolve_model_path` now searches all known subdirectory variants (`loras/`, `Lora/`, `LoRA/`, `LyCORIS/`, etc.) matching the same paths ComfyUI itself scans — previously only the canonical `loras/` subdirectory was checked
- Flat directories (models stored directly in the root with no subdirectory) now also work correctly
- Error display in the LoRA gallery now shows the actual error message (e.g. "LoRA file not found") instead of always showing "Not on CivitAI"
- LoRA file hashing (`full_sha256`) moved to a background thread (`spawn_blocking`), preventing async runtime stalls on large model files

### Windows Venv Auto-Repair After Directory Move
- Fixed startup failure when users move their MooshieUI data directory: `uv trampoline failed to spawn Python child process — entity not found (os error 2)`
- On startup, MooshieUI now detects stale venv paths by checking both whether the Python binary exists and whether `pyvenv.cfg`'s `home` key points to a valid directory
- If stale paths are detected, `uv venv --allow-existing` is run automatically to regenerate trampoline executables and fix path references — no manual intervention required
- The in-app Move Directory feature also now runs venv repair immediately after copying files to the new location

---

## What's New in v0.5.5

### Gallery Performance
- Gallery now renders progressively — first 48 images load immediately, additional batches load as you scroll, eliminating the initial lag spike when opening large galleries
- An `IntersectionObserver` sentinel at the bottom of the grid seamlessly loads the next 48 images as needed
- Sort, filter, and group changes reset to the first page, keeping the initial render instant
- Reduced thumbnail pre-fetch distance (`rootMargin`) from 200 px to 100 px, cutting simultaneous network requests in half when the gallery opens

---

## What's New in v0.5.4

### Re-Release Stability
- Re-issued the prior release payload as `v0.5.4` after the cancelled `v0.5.3` run to ensure a clean, complete release pipeline execution
- Preserved the same MooshieUI metadata compatibility behavior introduced previously, including `mooshie_extra` identification and backward compatibility with SwarmUI parsers

### Release Pipeline Integrity
- Re-ran version synchronization and build validation (`cargo check` + frontend production build) before tagging
- Published a fresh release tag to guarantee CI artifacts and GitHub Release assets are generated from a finalized main branch state

---

## What's New in v0.5.3

### MooshieUI Metadata Identity
- PNG metadata now includes a `mooshie_extra` object alongside the existing SwarmUI-compatible `sui_image_params` — images are identified as "MooshieUI" by parsers like PI-Chan instead of generic "SwarmUI"
- Detection marker `"software": "MooshieUI"` is always present in embedded metadata
- Full backward compatibility preserved — SwarmUI and other parsers ignore `mooshie_extra`

### Extended Metadata Parameters
- **Model Architecture** — now embedded in image metadata (SD1.5, SDXL, Flux, etc.)
- **Smart Guidance** — recorded when enabled
- **Differential Diffusion** — recorded when enabled (inpainting)
- **ControlNet** — preset name, model, and strength now embedded when ControlNet is active
- **Upscale details** — tiling, tile size, upscale steps, and soft guidance multiplier now included
- All MooshieUI-exclusive params round-trip correctly when re-importing images

---

## What's New in v0.5.2

### Bug Fix: Guidance Nodes Not Installed
- Fixed `MooshieSoftGuidance` and `MooshieSmartGuidance` nodes failing with "Node not found" error because `nodes_guidance.py` was not deployed to ComfyUI's `custom_nodes/` directory
- The Rust auto-deploy in `nodes.rs` now embeds and writes `nodes_guidance.py` alongside `nodes_tiled_diffusion.py` on every launch

---

## What's New in v0.5.1

### Guidance Nodes — Anti-Hallucination for Upscale
- New **Soft Guidance** (CFG Rescale) toggle in Upscale Settings — reduces extra hands, objects, and other hallucinations at low denoise by rescaling classifier-free guidance
- Adjustable multiplier slider (0.0–1.0, default 0.4) for fine-tuning hallucination suppression
- New **Smart Guidance** (Positive-Biased Adaptive) toggle in Sampler Settings — patches the model to bias toward positive conditioning across all generation passes
- Custom ComfyUI nodes (`MooshieSoftGuidance`, `MooshieSmartGuidance`) auto-installed alongside existing tiled diffusion nodes

### Comprehensive Internationalization
- Wired **39 new i18n keys** across 11 components: SetupWizard, SettingsPage, CanvasEditor, ColorPicker, ControlNetSettings, GenerationPage, LoraGallery, ModelSelector, PromptInputs, ModelHubPage, EditableValue
- All 11 locales (EN, DE, ES, FR, IT, JA, KO, PT, RU, ZH, ZH-TW) now at **789 keys** with full parity
- Eliminated all remaining hardcoded UI strings from component templates

### Dependency Updates
- Bumped `png` 0.17 → 0.18 (adapted to new `output_buffer_size()` API)
- Bumped `dirs` 5 → 6, `rand` 0.9 → 0.10, `zip` 2 → 4
- Bumped `actions/upload-artifact` 4 → 7 in CI release workflow

---

## What's New in v0.5.0

### Expanded Model Architecture Support
- Added detection and optimal presets for **10 model architectures**: SD1.5, SDXL, Illustrious/NoobAI, SD3/SD3.5, Flux, Pony Diffusion, AuraFlow, PixArt, HunyuanDiT, Stable Cascade, and Kolors
- Each architecture auto-applies optimal sampler, scheduler, steps, CFG, and resolution when selected

### Accelerated Model Detection (Turbo/Lightning/LCM/Hyper)
- SDXL, SD1.5, and Pony models with "turbo", "lightning", "lcm", or "hyper" in the name are detected automatically
- Accelerated variants get reduced steps (4–6), lower CFG, and appropriate sampler settings instead of incorrect full-step defaults

### Rectified Flow Scheduling
- SD3/SD3.5 models inject `ModelSamplingSD3` (shift 3.0, discrete flow matching)
- Flux models inject `ModelSamplingFlux` (resolution-dependent shift: base 0.5, max 1.15)
- AuraFlow models inject `ModelSamplingAuraFlow` (shift 1.73)
- Stable Cascade models inject `ModelSamplingStableCascade` (shift 2.0)

### FluxGuidance for Flux Dev
- Flux Dev models automatically get a `FluxGuidance` node (guidance 3.5) injected into the positive conditioning
- Flux Schnell (guidance-distilled) is detected and skipped — no unnecessary guidance node

### SD3 Latent Support
- txt2img uses `EmptySD3LatentImage` (16-channel) for SD3, Flux, and Anima/WAN models instead of the standard 4-channel `EmptyLatentImage`

### Pony Diffusion Quality Tags
- Auto-applied score-based quality tags: `score_9, score_8_up, score_7_up, source_anime` (positive) and `score_1, score_2, score_3` (negative)
- Customizable via Settings, persisted alongside existing Anima and Illustrious quality tags

### Flux & SD3 ControlNet Presets
- Added Flux ControlNet models: XLabs-AI Canny v3 and Depth v3
- Added SD3.5 ControlNet models: Stability's official Canny and Depth controlnets
- ControlNet preset system now supports Flux and SD3 architectures with automatic model selection

---

## What's New in v0.4.9

### Bug Fix: Aspect Ratio Input
- Fixed aspect ratio inputs in the Dimensions panel randomly changing values while typing
- Custom ratios like `5:3` or `7:4` now stay exactly as entered instead of being overwritten by GCD-reduced equivalents

### Security: GlassWorm Supply-Chain Protection
- Added pre-commit hook and CI workflow to scan for obfuscated supply-chain attack patterns
- New PR annotation workflow highlights suspicious Unicode or encoded payloads in pull requests

### Maintenance
- Added Dependabot configuration for automated dependency updates
- Bumped Tailwind CSS, svelte-check, and uuid dependencies
- Added CODEOWNERS for automatic PR review routing

---

## What's New in v0.4.8

### Full Internationalization
- Added 9 new languages: Japanese, French, Korean, Chinese (Simplified), Chinese (Traditional), German, Portuguese, Russian, and Italian
- Language selector in Settings → Appearance now lists all 11 supported locales

### Complete i18n Coverage
- Replaced all remaining hardcoded English strings across 11 generation, settings, and canvas components with `locale.t()` calls
- Added 100+ new locale keys covering tooltips, placeholders, ControlNet presets, model selectors, autocomplete settings, and more
- Every key (743 total) is now present in all 11 locale files with proper native translations

### Locale Cleanup
- Removed unused duplicate locale keys across all locale files
- Verified key parity: 0 missing keys across all languages

---

## What's New in v0.4.7

### PyTorch Install Heartbeat
- Long PyTorch downloads (multi-GB CUDA wheels) now show periodic progress messages every 30 seconds so you know the installer hasn't stalled
- Applies to both first-time setup and PyTorch reinstall from Settings

### PyTorch Install Reliability
- Added `--extra-index-url https://pypi.org/simple/` fallback to all PyTorch install commands (NVIDIA, Intel XPU, CPU)
- Fixes installs that failed when non-PyTorch dependencies weren't available on the GPU-specific index

### Info Tips Toggle
- New "Show Info Tips" setting in Settings → Accessibility to hide/show the (?) tooltip icons throughout the interface
- Useful for experienced users who no longer need the contextual help hints

### Dimension Calculation Fix
- Improved the area-faithful aspect ratio formula to pick the dimension pair closest to the target area
- Fixes edge cases where certain aspect ratios produced dimensions slightly off from the expected pixel count

### Anima Minimum Resolution
- Anima models now auto-clamp to at least 1024² total pixel area before generating
- Preserves your chosen aspect ratio while ensuring the model operates at a resolution where it produces good results

---

## What's New in v0.4.6

### Wayland AppImage Fix (Issue #3)
- Fixed white screen on Wayland-based Linux distros (CachyOS, Arch, etc.) when running the AppImage
- The app now automatically detects Wayland sessions, locates the system `libwayland-client.so.0`, and preloads it so WebKitGTK can render correctly
- Removes the forced `GDK_BACKEND=x11` set by the AppImage GTK plugin, allowing native Wayland rendering
- Searches versioned `.so.0` first (required on Arch-based distros), with unversioned `.so` fallback

### AMD Multi-GPU Detection Fix (Issue #2)
- Fixed ROCm GPU architecture detection on systems with both integrated and discrete AMD GPUs (e.g. Ryzen 9950X3D + RX 9070 XT)
- Fixed incorrect RDNA 4 device ID prefix — was checking `0x15xx` but RX 9070 series uses `0x75xx`
- Detection now collects all GPU architectures from rocm-smi and sysfs instead of returning the first match
- Prefers `gfx120X` (RDNA 4 discrete) over older architectures, ensuring the correct PyTorch ROCm index is used

### Code Formatting
- Applied `cargo fmt` across the entire Rust codebase for consistent formatting

---

## What's New in v0.4.5

### Full Internationalization (i18n)
- Added a complete localization system — every user-facing string in the app now goes through a translation layer
- Ships with **English** and **Spanish** out of the box; adding a new language only requires creating one translation file
- Language selector in Settings → Appearance lets you switch instantly — no restart needed
- 618 translation keys covering all UI areas: generation controls, gallery, lightbox, Model Hub, settings, setup wizard, canvas tools, downloads, and toast messages
- Reactive translated dropdown labels in Model Hub (sort, period, file format, model type) update live when switching language

### Customizable Quality Tags
- Quality tags for Anima and Illustrious/NoobAI models are now **editable** in Settings instead of hardcoded
- Separate positive and negative tag fields for each model family (Anima, Illustrious)
- Defaults ship with the recommended tags — customize them to match your preferred style
- Changes persist across sessions

### Tiled Upscale Quality Prompts
- Tiled upscales now use **quality-only prompts** for the KSampler pass instead of the full creative prompt
- Reduces visible tile seam artifacts by preventing the KSampler from trying to generate new content at tile boundaries
- When quality tags are enabled, the upscale pass automatically uses your quality tag settings as its conditioning
- New `upscale_positive_prompt` and `upscale_negative_prompt` fields in the workflow template

### Native Clipboard Image Paste
- New `read_clipboard_image` Tauri command reads images directly from the OS clipboard
- Bypasses WebView clipboard restrictions that prevented `navigator.clipboard.read()` from working on Linux
- Converts clipboard RGBA data to PNG and returns it to the frontend for use in img2img, inpainting, or ControlNet

### Pre-Commit Validation Agent
- Added i18n-specific checks to the pre-commit validation agent
- Automatically verifies locale key parity (en ↔ es), interpolation variable matching, key naming conventions, and detects hardcoded UI strings in changed files

---

## What's New in v0.4.4

### Native Drag-and-Drop for Image Import
- Dragging images from your file manager onto MooshieUI now works reliably via Tauri's native OS drag-drop API — replaces the flaky HTML5 drag-drop that WebKitGTK silently blocked
- Drop an image onto any section (Prompts, Sampler, Dimensions, Model) to import its embedded metadata into that section, or onto the preview area to import everything
- Drop onto the ControlNet zone to set a control image, or onto the Interrogate zone to auto-caption
- Each drop zone highlights with a dashed border and label so you can see exactly where you're dropping

### Path-Based IPC Optimization
- Native file drops now send just the file path (~50 bytes) to Rust instead of serializing the entire image as a JSON number array over IPC
- Metadata extraction, ControlNet uploads, and interrogation all use path-based Tauri commands — eliminates redundant multi-megabyte IPC round-trips
- New `read_image_metadata_path` Rust command reads and parses metadata directly from an OS file path

### Tiled Diffusion Node Fix
- Fixed "Node 'ApplyTiledDiffusion' not found" error by deploying the tiled diffusion custom node to ComfyUI's `custom_nodes/` directory instead of the wrong location
- Updated both the setup installer and the node deployment script

### Editable Number Inputs Fix
- Fixed Steps, CFG, and Batch Size value labels not being editable — clicking the number now properly opens a text input for direct keyboard entry
- Root cause: the `EditableValue` component was inside a `<label>` that stole focus from the text input before it could receive keystrokes
- Also improved the edit input styling with a visible background and border so it's clearly in edit mode

### Range Slider Fix on Linux
- Fixed range sliders (Steps, CFG) being unresponsive on Linux — WebKitGTK was intercepting slider thumb drags as OS drag-drop gestures after `dragDropEnabled` was turned on
- Added `-webkit-user-drag: none` to all range inputs and their thumb pseudo-elements

---

## What's New in v0.4.3

### Automatic CUDA 13.0 PyTorch for Blackwell GPUs
- The setup wizard and **Reinstall PyTorch** button now auto-detect NVIDIA Blackwell GPUs (compute capability ≥ 12.0) and install PyTorch with the `cu130` CUDA toolkit instead of `cu128`
- Fixes the "You need pytorch with cu130 or higher to use optimized CUDA operations" warning that disabled the optimized `triton` and `cuda` execution backends
- Detection uses `nvidia-smi --query-gpu=compute_cap` — silently falls back to `cu128` if nvidia-smi is unavailable

### VRAM Flush After Interrupt
- Interrupting a generation now also calls ComfyUI's `/free` endpoint to fully unload models and flush the execution cache
- Prevents corrupted VRAM state from rapid cancellations that could cause subsequent generations to produce **all-black images** — especially on Blackwell GPUs with `cudaMallocAsync`

### All-Black Image Detection
- MooshieSaveImage now detects when an output image is entirely black (pixel max < 1e-6) and prints a diagnostic warning to the ComfyUI log
- Helps identify VRAM corruption issues that produce zero-valued tensors (as opposed to NaN-based black images caught in v0.4.1)

---

## What's New in v0.4.2

### Import Images from External Directories
- New **Gallery** section in Settings lets you import image output folders from ComfyUI, SwarmUI, or any other tool
- Recursively scans for PNG, JPG, and WebP files and copies them into MooshieUI's gallery
- Skips duplicates automatically — safe to re-import the same directory
- Metadata embedded in imported images (prompts, settings) is preserved and readable in the gallery lightbox

### SwarmUI Metadata Compatibility
- When importing metadata from images generated by SwarmUI, inline syntax like `<segment:...>`, `<lora:...>`, `<random:...>`, and `<wildcard:...>` is now automatically stripped from prompts
- Prevents garbled prompt fields when browsing or re-using metadata from SwarmUI-generated images

### Export Diagnostic Logs
- New **Export Logs** button in Settings > About for troubleshooting
- Saves a single file containing: ComfyUI subprocess log, GPU info, Python/PyTorch versions, and app configuration
- Users can share this file when reporting issues — no more hunting through temp directories

---

## What's New in v0.4.1

### Black Image Fix (NaN Guard)
- Fixed a critical issue where generated images could come out **entirely black** due to NaN (Not-a-Number) values in the VAE output tensor
- Root cause: fp16 VAE decode overflow under VRAM pressure (especially with WanVAE and large batches) produces NaN values that `np.clip()` cannot catch
- Added `np.nan_to_num()` guards in all three image encoding paths:
  - **MooshieFaceDetailer**: input image frames are now sanitized before face detection
  - **MooshieSaveImage (8-bit PNG)**: output tensor is checked and clamped before uint8 conversion
  - **MooshieSaveImage (16-bit PNG)**: `_encode_16bit()` sanitizes before the 65535 multiply
- When NaN values are detected, a warning is printed to the ComfyUI log identifying the affected batch index

### Automatic BF16 VAE for Blackwell GPUs
- MooshieUI now **auto-detects NVIDIA Blackwell GPUs** (compute capability ≥ 12.0) at launch and automatically applies `--bf16-vae` to ComfyUI
- BFloat16 VAE uses the same exponent range as fp32 (preventing overflow/NaN) at half the VRAM cost — the best of both worlds
- This prevents the fp16 VAE overflow that causes black images in the first place, without the VRAM penalty of `--fp32-vae`
- Detection uses `nvidia-smi --query-gpu=compute_cap` — silently skipped if nvidia-smi is unavailable (e.g. AMD/Intel GPUs)
- **User override**: if you've manually set any VAE precision flag (`--bf16-vae`, `--fp16-vae`, `--fp32-vae`, `--cpu-vae`) in Settings > Extra Args, the auto-detection is skipped

### Black Image Fix (NaN Guard)
- Fixed a critical issue where generated images could come out **entirely black** due to NaN (Not-a-Number) values in the VAE output tensor
- Root cause: fp16 VAE decode overflow under VRAM pressure (especially with WanVAE and large batches) produces NaN values that `np.clip()` cannot catch
- Added `np.nan_to_num()` guards in all three image encoding paths:
  - **MooshieFaceDetailer**: input image frames are now sanitized before face detection
  - **MooshieSaveImage (8-bit PNG)**: output tensor is checked and clamped before uint8 conversion
  - **MooshieSaveImage (16-bit PNG)**: `_encode_16bit()` sanitizes before the 65535 multiply
- When NaN values are detected, a warning is printed to the ComfyUI log identifying the affected batch index

### Automatic BF16 VAE for Blackwell GPUs
- MooshieUI now **auto-detects NVIDIA Blackwell GPUs** (compute capability ≥ 12.0) at launch and automatically applies `--bf16-vae` to ComfyUI
- BFloat16 VAE uses the same exponent range as fp32 (preventing overflow/NaN) at half the VRAM cost — the best of both worlds
- This prevents the fp16 VAE overflow that causes black images in the first place, without the VRAM penalty of `--fp32-vae`
- Detection uses `nvidia-smi --query-gpu=compute_cap` — silently skipped if nvidia-smi is unavailable (e.g. AMD/Intel GPUs)
- **User override**: if you've manually set any VAE precision flag (`--bf16-vae`, `--fp16-vae`, `--fp32-vae`, `--cpu-vae`) in Settings > Extra Args, the auto-detection is skipped

---

## What's New in v0.4.0

### Image Interrogator
- Added image interrogation using the WD EVA02 Large v3 ONNX model — automatically captions images with tags
- Supports drag/drop, browse, paste, gallery images, and session history as input sources
- New interrogator threshold settings in Settings page

### Right-Click Context Menus
- Right-click any gallery or session history image to access actions (upscale, copy, delete, interrogate, etc.)

### Lightbox Redesign
- Compact icon-only toolbar with grouped action buttons
- Cleaner layout with more screen space for the image

### Other Improvements
- Release notes in About page now rendered as proper markdown (via `marked`)
- LoRA cards scale proportionally by panel height with a constant 3:4 ratio
- Auto-detects upscale scale factor from model name in UpscaleSettings and metadata import

---

## v0.3.9

**UI Density, Click-to-Edit Values, Dynamic Release Notes**
- Tightened spacing across all generation sections, sticky headers, and controls to reduce scrolling
- Added collapsible left, right, and bottom panels with toggle buttons — panels remember their size
- Narrower sidebar (cleaner layout with smaller nav buttons and icons)
- Sampler settings reworked into compact 2-column grid layout
- Click-to-edit slider values — click any slider readout (Steps, CFG, Batch, Denoise, Scale, Tile Size, etc.) to type an exact value
- Settings page now uses responsive masonry layout (1/2/3 columns)
- Release notes in Settings now fetched live from GitHub Releases instead of hardcoded changelog
- Fixed pip install errors when using uv-created virtual environments (uv pip install fallback)
- Quality prompts badge moved inline with Positive Prompt label

---

## v0.3.8

**Metadata Import, Face Fix Auto-Setup, Windows Fixes**
- Drag-and-drop or Ctrl+V images onto generation sections to import metadata (prompts, sampler, dimensions, model, upscale) — or drop on the preview area to apply all parameters
- Imported prompts automatically strip quality tags already applied by the app to avoid duplication
- Face fix now auto-downloads the detection model and installs ultralytics before generating — no manual setup needed
- Toggling off "Random" seed now recalls the last generated seed instead of resetting to 0
- Fixed drag-and-drop not working on Windows (disabled Tauri native drag handler intercepting HTML5 events)
- Fixed gallery thumbnails not loading on Windows (cross-platform protocol URL fix via `convertFileSrc`)
- Smooth scroll improved with time-based interpolation for consistent frame rates

---

## v0.3.7

**Model Integrity & Thumbnail Recovery**
- Fixed recommended models (Anima, SIH) incorrectly showing as installed when VAE or text encoder components are missing — all components are now verified
- Selecting a recommended model now downloads only the missing components instead of skipping entirely
- Fixed gallery thumbnails appearing broken/dead after app update or relaunch (added retry logic, fixed query param parsing, removed aggressive caching)
- Added SwarmUI `Models/` and `dlbackend/comfyui/models/` paths to external model directory scanning for broader compatibility
- App now stops ComfyUI before restarting during updates, preventing orphan processes

---

## v0.3.6

**Quality Tag Controls**
- Added option to disable automatic quality tag injection (Settings > Performance)
- Confirmation popup warns users about quality impact before disabling
- Removed quality tags from prompt placeholder text (tags are auto-applied, no need to suggest them)
- Added preview tip for users with auto quality tags disabled suggesting to re-enable if results are poor

---

## v0.3.5

**Model Category Filtering**
- Fixed LoRAs, upscale models, VAEs, and other non-checkpoint files appearing in the checkpoint dropdown when using external model directories (SwarmUI, A1111, etc.)
- Added server-side path-prefix filtering to exclude models whose directory path indicates they belong to a different category (e.g. entries starting with `Lora\`, `upscale_models\`, `yolov8\` are excluded from checkpoints)
- Same filtering applied to LoRA list to exclude checkpoint/VAE/upscale entries

---

## v0.3.4

**Extra Model Paths Fix**
- Fixed LoRA files in external model directories (SwarmUI, A1111, etc.) incorrectly appearing as checkpoints
- Removed wildcard `.` base scan from all categories in extra_model_paths YAML — each category now only scans its specific subdirectories, preventing cross-contamination
- Added `Stable-Diffusion` (SwarmUI naming) to checkpoint path detection

---

## v0.3.3

**Anima Quality Tags + Changelog Fix**
- Fixed Anima positive quality tags (`year 2025, newest, masterpiece, ...`) now prepended before the user prompt instead of appended after — matches the correct tag ordering for Anima/COSMOS models
- Fixed custom node deployment unreachable when ComfyUI is started externally (non-AutoLaunch mode)
- Fixed in-app changelog in About section stuck on v0.2.6–v0.2.9 — now shows all versions through v0.3.3

---

## v0.3.2

**Custom Node Deployment Hotfix**
- Fixed "Node MooshieSaveImage not found" error caused by silent failure during custom node deployment
- `ensure_mooshie_nodes` now returns a proper error instead of silently continuing when node files can't be written

---

## v0.3.1

**Updater Hotfix**
- Fixed updater 404 issue caused by release tag/version filename mismatches in `latest.json`
- Release pipeline now generates updater URLs/signature references from actual built artifact names
- Bumped app versioning to `0.3.1` across frontend, Tauri config, and Rust crate for consistent release metadata

---

## v0.3.0

**Streaming Output Pipeline + 16-bit Support**
- Added `MooshieSaveImage` output node to stream final PNG bytes over WebSocket instead of relying on ComfyUI disk output round-trips
- Added optional 16-bit PNG output mode (`8-bit` / `16-bit`) exposed in generation settings and passed through workflow params
- Added Rust-side `save_to_gallery_bytes` command so streamed images can be persisted directly from in-memory bytes
- Added WebSocket binary event handling for Mooshie output payloads, including prompt association and 16-bit timing diagnostics

**Metadata Embedding + Compatibility**
- Added metadata mode options: `Text Chunk`, `Stealth Alpha`, and `Both`
- Implemented SwarmUI-compatible stealth alpha embedding/reading with gzip payload support and 8-bit/16-bit handling
- Added automatic compatibility policy for 16-bit PNGs: if `Stealth Alpha` is selected, effective save mode upgrades to `Both`
- Added UI feedback for the upgrade so users can see effective metadata behavior while 16-bit is active

**Queueing + Gallery Workflow**
- Reworked generation progress state to support queued prompts and active-prompt tracking
- Updated generate/cancel controls to support queueing, cancel current, and cancel-all behavior
- Switched output finalization path to use streamed images and persist metadata-rich gallery entries from memory
- Added lightbox metadata actions: `Reuse Settings`, `Remix` (random seed), and `Reuse Seed`

**Sampler + Model UX Improvements**
- Added model-aware recommendation cards for Anima and SIH in sampler settings
- Updated Anima defaults to practical baseline values: 30 steps, CFG 4, sampler `er_sde`, scheduler `sgm_uniform`
- Face-fix and upscale steps now track model recommendations (1/3 of primary steps in recommendation paths)
- Added sampler-aware recommended ranges for steps/CFG with one-click fix actions

**Preview + Readability Improvements**
- Replaced idle preview placeholder with a rotating tips carousel (manual arrows + scroll wheel + auto-cycle)
- Added progress indicator for tip auto-cycle and tuned dwell time for readability
- Added light/dark support in preview idle UI styling

**Other UI/Behavior Updates**
- Simplified `InfoTip` to native title/aria tooltip behavior
- Improved dimension-control synchronization to reflect persisted/updated generation dimensions

---

## v0.2.9

**Face Fix (FaceDetailer)**
- Added built-in face detection and re-denoising — detects faces with YOLOv8, crops each to a configurable guide size, re-denoises, and composites back seamlessly with feathered blending
- Lightweight custom `MooshieFaceDetailer` node bundled with the app — replaces the heavyweight Impact Pack dependency entirely
- Node auto-deploys to ComfyUI's `custom_nodes/` on every startup via Rust `include_str!` embedding — no manual installation or restarts needed
- Configurable settings: denoise strength, steps, guide size, and detector model selector
- Auto-download YOLOv8 face detection models (yolov8m recommended, yolov8n lightweight) with progress bars
- Compatible with video VAEs (WanVAE/Anima) — handles 5D tensor output gracefully

**UI Improvements**
- Mode selector (Text to Image / Image to Image / Inpainting) now stays pinned at the top of the panel when scrolling
- Session history paginated to 4 images per page with prev/next controls — auto-jumps to first page on new generations
- Session history images are now clickable to open in the lightbox — action buttons moved to bottom of thumbnail overlay
- Removed horizontal scrollbar from the left panel
- ControlNet section auto-hidden for Anima/COSMOS models (not supported)

---

## v0.2.8

- Fix installation move breaking setup and path resolution

---

## v0.2.7

**Separate Model/Sampler Sections, Auto-Start Toggle, Performance Fixes**
- Split "Model & Sampler" into two independent collapsible/draggable sections
- Section collapse states persist to localStorage across sessions
- Added "Auto-start ComfyUI" toggle in Connection settings — when off, a manual "Start ComfyUI" button appears in the status banner
- Image panning now works with left click and middle mouse at any zoom level
- Added "What's New" patch notes to About section in Settings
- Fixed event listener leak in ModelSelector (accumulated on every mount)
- Debounced all localStorage writes (300ms) to reduce synchronous I/O
- Pre-computed recommended filenames Set outside search-filtered derived
- Removed backdrop-blur-sm from gallery overlays and sticky elements to eliminate GPU compositing bottleneck causing scroll jank

---

## v0.2.6

**Install Location Chooser, Model Auto-Detection, Model Hub Fixes**
- Setup wizard now lets users pick any drive/folder for the ~5–10 GB installation instead of defaulting to AppData/C: drive
- Supports `MOOSHIEUI_DATA_DIR` environment variable override
- Existing users can relocate their entire installation to a new drive via Settings > Paths > Data Location
- Auto-detects existing model directories from ComfyUI, A1111/Forge, SwarmUI, and StabilityMatrix — one-click to share models without duplicating files
- Added ControlNet settings, presets, and mask editor UI
- Added download manager banner component for tracking model downloads
- Fixed Model Hub file format filter — CivitAI API expects array params (`fileFormats[]`), was sending as plain string causing 400 errors
- Fixed Model Hub infinite scroll — IntersectionObserver now uses reactive `$effect` instead of one-shot `onMount`
- Removed non-functional Model Hub status filter (CivitAI public API doesn't support it)
- Fixed collapsed settings sections resetting on tab switch — collapse state now persisted in localStorage
- Fixed checkpoints not loading from custom model folders — YAML generation now quotes paths and includes root dir as search path
- Fixed app reinstalling when data directory was moved

---

## v0.2.5

**AppImage Startup Fix, Manual Update Check**
- Fixed AppImage on Linux failing to start ComfyUI with "No module named 'encodings'" — the AppImage's bundled `PYTHONHOME`/`PYTHONPATH` env vars were poisoning the venv's Python interpreter; now cleared when spawning ComfyUI
- Added About section in Settings with current version display and a manual "Check for Updates" button with download progress and restart

---

## v0.2.4

**Model Hub, SwarmUI Metadata, ModelSpec, Native Clipboard**
- Added Model Hub: browse and download CivitAI models with image previews, NSFW filtering, API key setup, and expanded base model filters (NoobAI, Pony, Illustrious, SD 3.5, Flux, etc.)
- Switched image metadata from A1111 to SwarmUI JSON format with backward-compatible reading; lightbox metadata panel is now resizable
- Added ModelSpec support: reads Stability AI ModelSpec metadata from safetensors headers and displays model title, author, architecture, resolution, trigger phrases, tags, and usage hints in the model selector
- Fixed clipboard copy on Linux with native Wayland/X11 detection (`wl-copy` / `xclip`)
- Fixed seed showing -1 in metadata (return resolved seed from generate)
- Fixed denoise incorrectly included in txt2img metadata
- Fixed preview image save/copy using saved gallery image instead of blob
- Improved gallery scroll performance with RAF throttling and CSS containment
- Added missing ControlNet template module (`controlnet.rs`)

---

## v0.2.3

**Tier-1 Features, Metadata, Queue, Boards**
- Drag & drop image/mask inputs for img2img and inpainting
- PNG metadata embed, read, and apply (SwarmUI-compatible generation params in PNG text chunks)
- Prompt history and favorites — auto-saves generated prompts with quick reload and starring
- Style presets (Fooocus-style) — now optional via settings toggle, disabled by default
- Gallery boards — assign images to named boards, filter by board, manage boards in gallery/lightbox
- Shared model directory support — point to an external/shared models folder via extra model paths
- Queue management page — view running/pending queue with interrupt and remove actions
- Model-aware presets — auto-applies generation defaults based on detected model architecture
- Tooltip/help content filled out across remaining generation controls
- Fixed Linux inpainting responsiveness — removed per-stroke mask uploads to eliminate brush lag

---

## v0.2.2

**Hash-Based Model Detection, CivitAI Integration, Installer UX Overhaul**
- Added full SHA256 / AutoV2 hash-based model identification (CivitAI-compatible) — renamed files are still detected
- Added CivitAI hash lookup command for model metadata (name, version, preview images)
- Rewrote installer to stream terminal output as a matrix-style backdrop with per-step progress bars
- Suppressed all terminal windows on Windows (setup, ComfyUI server, cleanup)
- Added download progress bars for model downloads (checkpoint, VAE, upscale)
- SIH-1.5 now auto-downloads on selection (same as Anima) with file size display
- Regenerated app icons from logo
- Added version display in sidebar below connection status
- Expanded gallery with lightbox improvements and metadata support

---

## v0.2.1

**Blackwell GPU Fix**
- Upgraded PyTorch CUDA index to `cu128` for RTX 50-series (Blackwell) support — RTX 5070/5080/5090 require CUDA 12.8+; the previous `cu124` index only supported up to sm_90

---

## v0.2.0

**Anima Support, Settings Page, Live Preview, Cross-Platform Builds**
- Added Anima Preview 2 as a recommended model with split model loading (UNETLoader + CLIPLoader + VAELoader), auto-download of 3 component files, quality prompt injection, and optimized defaults (steps=30, CFG=4)
- Added settings page with collapsible sections and search bar
- Added config read/write commands (`get_config`, `update_config`)
- Added InfoTip tooltip component with hover persistence
- Added CFG++ sampler auto-detection (soft-sets CFG to 1.4)
- Fixed 5D latent tiled diffusion for Anima/COSMOS models — MultiDiffusion and SpotDiffusion now handle both 4D and 5D tensors
- Enabled live generation previews (`--preview-method auto`)
- Added phase-aware progress display (Generating / Upscaling / Preparing)
- Added lightbox zoom (scroll-wheel at cursor) and dismiss (Escape / click-outside)
- Fixed clipboard copy — copies gallery file as URI reference, preserving format and metadata
- Added Windows and Linux cross-platform CI release builds
- Auto-downloads SIH-1.5 checkpoint and SDXL VAE on first run when no model is installed
- Added persistent gallery with save, load, list, and delete commands
- Added toast notifications for image operations
- Added resizable panels and enhanced LoRA management

---

## v0.1.0

**Initial Release**
- Core text-to-image, image-to-image, and inpainting generation modes
- ComfyUI integration via REST API and WebSocket bridge
- One-click setup wizard — installs uv, Python, ComfyUI, and PyTorch automatically
- Auto GPU detection (NVIDIA CUDA / AMD ROCm / CPU)
- Sampler, scheduler, steps, CFG, seed, batch size, and dimension controls
- Aspect ratio presets and custom ratio with resolution slider
- Upscaling with MultiDiffusion tiled diffusion (MultiDiffusion and SpotDiffusion)
- LoRA support with per-LoRA strength sliders
- Real-time progress bar and live latent preview via WebSocket
- Cancel button to interrupt generation
- Basic gallery grid
- Cross-platform CI release workflow (Linux `.deb` / `.AppImage`, Windows `.msi` / `.exe`)
