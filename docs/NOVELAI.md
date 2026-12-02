# NovelAI backend

MooshieUI can generate through the NovelAI image API as a second backend
alongside ComfyUI. This document records what the integration is and why it is
built the way it is. Sections 1–6 describe the current source implementation; section 7
retains dated development/test history, including behavior later superseded.
**Since v2.3.2:** NovelAI face detailing runs after the local refiner and enforces
a 1024×1024 face-request ceiling.
For setup and everyday use, see the [NovelAI wiki guide](https://github.com/Mooshieblob1/MooshieUI/wiki/NovelAI-Backend).

## 1. What the user gets

1. An API key field in Settings, in its own NovelAI section.
2. Four new entries in the model dropdown: NovelAI V5 Full, V5 Curated,
   V4.5 Full, V4 Full.
3. Selecting a NovelAI model adapts the UI. Controls that do not apply to
   NovelAI are hidden, NovelAI-only controls appear.
4. NovelAI inpainting and img2img replace ComfyUI's while in NovelAI mode.
5. A free local upscale, so a paid image can be enlarged without spending
   Anlas. Anima at denoise 0.15 to 0.2 is the suggested refiner.
6. A dedicated NovelAI Face Detailer: local detection followed by either NovelAI
   crop repainting (subject to Anlas/allowance limits) or a local checkpoint pass.
   NovelAI detailing follows the enabled local refiner. Oversized face crops
   are downscaled to fit within 1024×1024 before repainting.
7. Anlas remaining, Opus subscription status and the Opus generation
   allowance bar, in the Settings NovelAI section. An option there also pins a
   compact version of the same readout to the generation page, directly above
   the generate button.
8. The Anlas cost of the pending request, on the generate button.
9. An Enhance button in the gallery lightbox, and a matching gallery
   context menu entry. It redraws an existing image at up to 3MP, using the
   prompt already in the generation panel.
10. An Enhance for V5 button that opens a chat with the configured LLM, which
    writes prompts in the V5 format and applies them in one click or through
    a per-field review diff. Up to four reference images can be attached to a
    message, so a look the user cannot word can be shown instead of described.
11. Personal encrypted API keys for hosted users and moderators. Desktop and
    admin accounts use the owner's config key; named accounts never fall back
    to it. See section 5.
12. Style Creator rounds using NovelAI, with sequential candidate generation
    and an estimated per-round Anlas cost. See the [Style Creator guide](https://github.com/Mooshieblob1/MooshieUI/wiki/Prompting-Guide#style-creator).

NovelAI's recommended sampling defaults are applied when a NovelAI model is
selected: 23 steps, guidance 7.0, Euler Ancestral, Karras, CFG rescale 0.

## 2. Architecture

The client is Rust, not JavaScript. It lives in `src-tauri/src/novelai/`:

| File | Responsibility |
|------|----------------|
| `models.rs` | The `MODELS` table: model ids, inpainting ids, per-model capability flags |
| `params.rs` | `NovelAiParams` and its sub-structs (characters, vibes, director references, coordinates) |
| `payload.rs` | Builds the request body NovelAI expects |
| `response.rs` | ZIP image unpacking, msgpack stream decoding, the subscription shape |
| `client.rs` | Generation, streaming, subscription, vibe encoding, upscale and augmentation HTTP calls |
| `mod.rs` | Orchestration: prompt ids, the event sink, `run()`, image delivery |
| `detect.rs`, `face_detail.rs`, `face_pass.rs` | Local face detection, sequential crop repainting, geometry and compositing |
| `infill.rs` | 8x8 latent mask quantization, Focused Inpainting crop/upscale/remap, and feathered compositing |
| `local_refine.rs` | Private ComfyUI result collection before the NovelAI face stage |
| `metadata.rs`, `reference_canvas.rs` | NovelAI metadata import and reference-image letterboxing |
| `augment.rs` | Director Tools request preparation |

Endpoints used by the integration include:

- `https://image.novelai.net/ai/generate-image`
- `https://image.novelai.net/ai/generate-image-stream`
- `https://image.novelai.net/user/subscription`
- `https://image.novelai.net/ai/encode-vibe`
- `https://image.novelai.net/ai/upscale`
- `https://image.novelai.net/ai/augment-image`

Generation, subscription, vibe encoding, Director Tools and (since 2026-10) the
upscaler use the image host; `api.novelai.net` now answers `/ai/upscale` with 404. The subscription record used to be served
from `api.novelai.net`, which now answers with 400 "Please refresh
NovelAI.net. If using a third-party tool, update to the image URL."

Keeping the client in Rust means one code path serves both the desktop app and
browser mode, outbound API calls carry credentials from the backend, and generation reuses the
existing event, image and queue plumbing rather than duplicating it.
The Settings UI does not redisplay a saved token, but trusted admin config
reads can include the owner's key; see section 5 for the access boundary.

### 2.1 NovelAI reuses the ComfyUI event contract

A NovelAI generation mints a synthetic prompt id `nai-{uuid}` and emits the same
events the frontend already handles:

- `comfyui:progress`
- `comfyui:preview`
- `comfyui:output_image`
- `comfyui:executing` with `node: null`, which means completion
- `comfyui:execution_error`

So `App.svelte` needs no new event handlers. The generate command returns the
prompt id immediately and does the work in a spawned task, exactly like
`queue_prompt`, so the frontend's pending-prompt state is populated before the
first event lands.

### 2.2 Output images reuse the ComfyUI pipeline

`process_output_image` parses a MooshieSaveImage binary frame (a 4-byte
big-endian event id, a 4-byte format tag, then the payload). `deliver_image()`
synthesises such a frame and hands it to that existing function, which buys temp
file handling, JXL encoding, the SSE payload shape and the output cache without
duplicating any of it.

### 2.3 NovelAI is deliberately outside the ComfyUI fair queue

A NovelAI request uses no local GPU, so it does not compete for a worker slot
and does not take one. It still creates a queue entry. Optional local stages
reserve a GPU worker; they either bind an alias for the usual final handoff or
collect the refiner image privately before continuing with NovelAI faces.

### 2.4 Paid work is never silently lost

Anlas is real money, so every failure mode degrades rather than discards:

- `generate_stream` keeps the last preview it saw per sample. If the stream dies
  before its final frames, those previews are delivered instead of nothing.
- Malformed stream frames are skipped, not treated as fatal.
- `normalise_action()` degrades `infill` to `img2img` to `generate` when the
  required image or mask is missing, so a malformed request never burns Anlas on
  a guaranteed 400.
- If the local post-process cannot start, the NovelAI image remains available
  for face detailing or final delivery. With a following NovelAI face stage,
  refiner execution failures also fall back to this image. A face-stage failure
  retains the refined image and any successfully completed face work.

### 2.5 Precise Reference and vibe transfer are mutually exclusive

NovelAI rejects a request carrying both. `apply_director_references()` removes
the vibe arrays before writing the director arrays, and the UI mirrors the same
rule. Note that "Precise Reference" and "character reference" are two names for
the same `director_reference_*` system.

#### Precise Reference is never free

Each reference adds 5 Anlas to every image, on top of the generation's own
price and whether or not Opus covers that price (official Precise Reference
page; the anime scene prototype on Opus paid exactly 5 per single-reference
generation). `estimateNovelAiCost()` adds it through `preciseReferences`,
which callers set only when the selected model supports Precise Reference,
since other models drop the references from the request.

#### Reference image preparation (V4.5 vs V5)

- **V4.5 (`ReferenceCanvasMode::Letterbox`)** only accepts `1024x1536`,
  `1536x1024` or `1472x1472`. Anything else comes back as
  `Error encoding v4 director references: non-200 response: 400`, which is the
  whole of issue #665. `novelai::reference_canvas::letterbox_reference()` picks
  the closest canvas, scales to fit and centres on opaque black (transparent
  borders read as content to the encoder).
- **V5 (`ReferenceCanvasMode::Bucket`)** replaces those three canvases with a
  97-entry aspect-ratio bucket table (`256x4096` through `4096x256`).
  `novelai::reference_canvas::bucket_reference()` picks the closest bucket in
  log-aspect space, scales to cover, and centre-crops while preserving real
  alpha transparency and scrubbing NovelAI's column-major `stealth_pngcomp`
  alpha LSB flips (`254 -> 255`, `1 -> 0`) when present.

Both run in `apply_director_references()` rather than in the file picker, so
references already sitting in a user's settings and ones that arrive through
the metadata import modal are fixed on the way out instead of only newly-picked
files. Images that already sit on an accepted size (and on V5, carry no
stealth-PNG alpha noise) are returned untouched, and undecodable inputs pass
through unchanged so an error surfaces rather than silently dropping the
reference.

Vibe transfer does not go through this. Vibes are encoded server-side by
`/ai/encode-vibe`, which accepts any size.

#### V5 vs V4.5 reference controls, outfits, infill and Effort

- **Fidelity vs Strength.** The character-reference request always sends five
  length-matched arrays, and shipping four of them is a 400.
  `director_reference_information_extracted` is pinned to `1.0`. On V4.5,
  Strength runs `0..1` and Fidelity is sent inverted as
  `director_reference_secondary_strength_values = 1 - fidelity`. V5 removed the
  Fidelity slider (Strength extends to `0..5.0` in the slider, plus custom
  editable values), so V5 sends `0.0` (`fidelity = 1.0`).
- **Outfit Reference and "Prefer same outfit" (V5 only).** V5 adds
  `costume` (Outfit) alongside `character`, `style`, and `character&style`, plus
  a **Prefer same outfit** toggle on Character (`character_mainoutfit` vs
  `character`) and Character & Style (`character&style` vs
  `character&style_anyoutfit`). On V4.5, `costume` entries are skipped and the
  `*_mainoutfit` / `*_anyoutfit` tags downgrade back to `character` /
  `character&style`.
- **Inpainting (`action = "infill"`).** V5 does not support Precise Reference
  with inpainting/outpainting yet: `apply_director_references()` omits all
  `director_reference_*` arrays on V5 `infill`, cost estimates exclude the 5
  Anlas surcharge there, and the UI warns when references are attached. V4.5
  still supports Precise Reference during infill.
- **Infill parity, Focused Inpainting, and compositing (`infill.rs`).**
  `encode_upload_for_novelai()` and `resolve_upload_images()` snap masks to
  NovelAI's 8x8 VAE latent grid (`quantize_mask_to_latent_grid`), scrub stealth
  alpha LSBs (`254..=255`) from opaque images, send `inpaintImg2ImgStrength`
  (default `1.0` via `inpaint_strength`) with `noise: 0.0` and nested
  `img2img: { strength, color_correct: true }` when strength is below `1.0`,
  and include `straight_alpha: true` on V5 models. Outpainting and non-focused
  inpainting automatically fit oversized canvases into NovelAI's 3 MP
  (`3,145,728` px, max side `4096`, multiples of 64) request ceiling
  (`fit_infill_dimensions` / `max_resolution_for_aspect`) using uniform source
  scaling so source proportions are never distorted, and composite back onto
  the full-resolution canvas when keeping the area outside the mask (unless
  `outpaint_upscale_2x` is active, which chains `/ai/upscale` in one job on a
  `<= 3,145,728` px result and falls back to delivering the outpainted image
  with a warning notification if the upscale call fails). Optional **Focused
  inpainting** crops around the mask bbox and upscales to ~1 MP with remapped
  character coordinates; **Keep the area outside the mask** uses client-side
  dilated + finite-box-blurred feathered compositing (`composite_infill_patch`)
  with outbound `add_original_image: false` so surrounding pixels (and exact
  non-64-multiple source dimensions on full-canvas runs) remain bit-identical
  without latent-grid seams. Canvas **Regular paint** strokes over an inpaint
  base are composited into the uploaded input before mask application, and
  NovelAI upload helpers carry an in-memory local fallback (`nai_upload_*`)
  when ComfyUI is offline.
- **V5 Curated infill fallback alignment.** While `nai-diffusion-5-curated`
  routes `action: "infill"` to `nai-diffusion-4-5-curated-inpainting`,
  `models::effective_for_action` and frontend `effectiveNovelAiModelForAction`
  automatically apply V4.5 Curated's capabilities (`params_version: 3`,
  6-character cap, no V5 `alpha`/`auto_text`, V4.5 Curated quality/UC presets,
  and V4.5 Opus billing).
- **V5 Full Medium effort.** NovelAI requires High effort while Precise
  References are active. When active Precise References apply (i.e. non-infill),
  both the payload builder and UI force High effort (`nai-diffusion-5-full`,
  user steps/sampler/UC/CFG rescale) without overwriting the stored `effort`
  setting, so removing or disabling references restores Medium automatically.
- **Per-reference enable, uploader, and send-to parity.** Each
  `NovelAiDirectorReference` carries `enabled` (default `true`; muted entries
  stay in the panel without sending or billing). `NovelAiReferences.svelte`
  provides multi-file drag-drop, clipboard paste, browse, and gallery pick
  alongside **Add to Precise Reference** actions in gallery, lightbox, session,
  live preview, Model Hub, and Characters; V5 Prompt Enhance, Image Enhance, and
  Style Creator keep references attached (including across Curate Undo) and warn
  when active references apply.
- **Experimental multi-character isolation.** Enabled via Settings -> Appearance
  (**Experimental: Multi-character Precise Reference**), this lets each
  character reference bind cleanly to a Character Prompt slot (`Auto`, explicit
  `Character N`, or `Global`) and offers three strategies: **Combined sheet
  (1-pass)** stitches targeted refs onto an aspect-matched RGBA/V5-bucket sheet
  (or V4.5 white canvas) synced with Character Prompts X/Y or interactive
  drag/scale with optional YOLO person-mask background cutout (works in
  `txt2img`, `img2img`, `batch > 1`, and transparent background); **Separate
  passes (img2img)** strips targeted refs from base `txt2img` and repaints
  each character via local YOLO segmentation (`MooshieFaceDetect` with
  `include_masks`) or Voronoi coordinates inside the 1 MP Opus window; and
  **Hybrid** uses the sheet on the base pass followed by isolated `img2img`
  passes. Pass-based modes run on single-image non-transparent `txt2img` only;
  `mcp/setups.rs` clears `multi_char_pr.enabled` in both `snapshot()` and
  `apply()`.

### 2.6 Model capabilities are data, not branches

`models.rs` carries per-model capabilities (`v4_prompt`, `precise_reference`,
`precise_reference_inpainting`, `precise_reference_canvas`,
`precise_reference_fidelity`, `precise_reference_strength_max`,
`outfit_references`, `vibe_transfer`, `character_negatives`, `inpainting_id`,
`alpha`, `auto_text`, `max_characters`). V5 Full and V5 Curated have
`precise_reference: true` with V5's bucketing, outfit, strength, infill, and
fidelity capabilities; `vibe_transfer` remains `false` on V5 until NovelAI
ships it.

The same table also encodes an upstream substitution: V5 Curated's own
inpainting model is still training, and NovelAI's client quietly uses V4.5
Curated's in the meantime, so `nai-diffusion-5-curated` carries
`inpainting_id: "nai-diffusion-4-5-curated-inpainting"` with a comment saying
to point it back at `nai-diffusion-5-curated-inpainting` once it ships. The TS
mirror in `src/lib/utils/novelaiModels.ts` says the same thing, but the Rust
table is the one `resolve_id` actually reads.

`max_characters` is 22 on both V5 models (the count NovelAI demonstrated with
free positioning) and 6 before them. The frontend reads it through
`novelAiMaxCharacters(checkpoint)` to gate the Add button, the enhance
character merge and metadata import; `payload.rs` truncates the active
character list to the same cap before the request goes out, because the API's
behaviour past it is untested and a 400 there costs the user a paid request.

### 2.7 The generation stream is msgpack, not SSE

`/ai/generate-image-stream` does not speak server-sent events. The request opts
in with `parameters.stream = "msgpack"`, and the response is a sequence of
frames, each a big-endian `u32` byte count followed by that many bytes of
msgpack:

| Key | Meaning |
|-----|---------|
| `event_type` | `intermediate`, `final` or `error` |
| `image` | the image bytes, as a msgpack binary |
| `samp_ix` | which sample of the batch this frame belongs to |
| `step_ix` | the zero-based step, on intermediate frames |
| `message` | the error text, on error frames |

`stream` is injected in `client.rs` on a copy of the body rather than in
`payload.rs`, because the non-streaming `/ai/generate-image` endpoint must not
receive it. `StreamDecoder` buffers until a whole frame is present, since chunk
boundaries have nothing to do with frame boundaries, and refuses a length
prefix beyond 64 MiB so a corrupt one fails loudly instead of waiting forever
for bytes that are never coming.

Finals are collected into a map keyed by `samp_ix`, because NovelAI interleaves
the samples of a batch and the images have to come back in order.

### 2.8 The Opus allowance is derived in Rust

`/user/subscription` returns `usage: { percent, isNegative, timeUntilNextPercent }`
for Opus accounts. `percent` is the allowance **remaining**: NovelAI's own web
app labels the same field "% of Opus Generations remaining".

`Usage::allowance()` reduces those three numbers to the `OpusAllowance` the bar
draws, mirroring the website's arithmetic so the two readouts agree:

- displayed percent is `isNegative ? 0 : percent`, floored at 0 and **not**
  capped: Anlatan grants bonus allowance from time to time (a 100% bonus most
  recently), so an account can legitimately sit above a full bar
- `barPercent` is that same value capped at 100, and it is the only thing the
  bar's width may use; `isBonus` (`percent > 100`) tints the fill emerald so an
  over-full bar does not just read as a plain full one
- "low" is `isNegative || percent < 5`
- refill rate is `86400 / timeUntilNextPercent`, rounded to one decimal
- the image estimate is `17.3` images per percent, which is the site's own ratio

Doing this in Rust rather than the component keeps it under test, since the
frontend has no test framework.

The allowance also feeds the cost badges. V4 and V4.5 are free for Opus
unconditionally inside the 1MP / 28-step window, but V5 draws from this timed
allowance instead, so once it is empty a V5 generation costs real Anlas even
on Opus. `OpusAllowance.isEmpty` (computed in Rust with the rest) surfaces as
`novelai.opusAllowanceEmpty`, and the three cost call sites (the generate
button badge, the Enhance modal, the free tags on the aspect-ratio presets)
pass `opusExhausted` into `novelAiOpusCovers()` only when a V5 model is
selected. `novelaiCost.ts` stays a leaf util: it takes the flag as data and
never imports a store.

### 2.9 The NovelAI panel is one section, not scattered options

Everything NovelAI owns that ComfyUI has no equivalent for lives in a single
collapsible NovelAI section on the generation page, shown only in NovelAI mode:
per-character prompts with a Position toggle (Let NAI decide / Custom) whose
Edit positions button opens a free-placement modal (numbered circles dragged
anywhere on a black rectangle drawn at the selected aspect ratio, with a
resizable panel and a warning when two circles sit closer than NovelAI's own
0.1 overlap threshold; the old 5x5 grid was a coarse picker for the same 0..1
space, so saved positions load unchanged), Precise Reference, Vibe
Transfer, the NovelAI-only sampling options (quality tags, undesired-content
preset, Variety+, dynamic thresholding, guidance rescale, undesired-content
strength) and the local post-process toggle. The img2img/inpainting strength
and noise sit under the image upload instead, in the slot the ComfyUI denoise
slider uses, so they stay next to the image they act on.

Sampler, steps and guidance are deliberately **not** in it. Those are top-level
generation params shared with ComfyUI, so they stay in the Sampler panel and do
not move when the backend changes. The panel adapts its contents instead: in
NovelAI mode the Sampler panel lists NovelAI sampler names and a noise
schedule, and labels CFG as Guidance.

Going the other way, ComfyUI controls with no NovelAI counterpart are hidden
rather than left to silently do nothing: ControlNet, Style Transfer, LoRAs,
VAE, the denoise slider, Differential Diffusion and the grow-mask slider.
Upscale remains available for the local post-process pass. The normal FaceFix
panel is replaced by NovelAI Face Detailer, whose engine determines whether
repainting uses NovelAI or a local checkpoint (section 3).

### 2.10 Vibe transfer is a two-step flow on V4 and later

V3 accepted a raw base64 PNG inline in `reference_image_multiple`. V4 and
V4.5 do not, and they say so with a bare `500 Error generating image, an
internal error occurred` that names nothing. The image has to be posted to
`/ai/encode-vibe` first, with `{image, model, information_extracted}`; the
reply is raw `.naiv4vibe` bytes whose base64 is the value the generate call
wants.

`encode_pending_vibes()` in `novelai/mod.rs` runs that pass before the payload
is built, which is why `run_inner` constructs the client before calling
`build_request`. A vibe that still has no token by the time `apply_vibes()`
runs is dropped rather than sent raw, so a failed encode costs a missing
reference and not an unexplained 500.

NovelAI bills 2 Anlas per encode, per image and per `information_extracted`
value, so results are cached for the life of the process, keyed on the model,
the extraction level and a SHA-256 of the image.

A restart used to pay again, because the token never left Rust. It does now.
`emit_vibe_encodings()` sends a `novelai:vibes_encoded` event carrying, per
vibe, the token plus the model and the extraction level it was minted for.
The frontend stores all three next to the image in `novelaiSettings`, which
is already persisted, and sends them back on the next generation.
`vibe_needs_encoding()` then re-encodes only when the token is missing, or
when the model or the extraction level no longer matches what the token was
minted for, so a stale token is paid for again rather than sent to a server
that would reject it. The process-lifetime cache still sits in front of all
of this. In browser mode every client sees the event, so the listener applies
it only when the prompt id is one of its own pending prompts, the same filter
previews already use.

The V4 key set also differs: `reference_information_extracted_multiple` is
gone (the value is baked into the token at encode time) and
`normalize_reference_strength_multiple` takes its place.

That last key is a decoy. NovelAI's team confirmed it is frontend logic and
that the backend does nothing with the flag at all, which matches the
measurement that first raised the question: a seed-1 pair on
`nai-diffusion-4-5-full` with two vibes at 1.0 each came back pixel-identical
with the flag true and false. So `normalize_strengths()` in `payload.rs` does
the division here instead, dividing each strength by their sum just before the
request goes out. A sum of zero is left alone rather than divided by, and a
set that already sums to 1 is skipped so two vibes at 0.5 stay a genuine
no-op. The flag itself is still sent, because NovelAI's own client sends it
and request parity is worth more than the byte. The sliders keep showing the
raw values the user set, which is also what the official client does.

### 2.11 Transparent BG is a prompt tag, not a request field

V5's custom VAE is the first NovelAI VAE with a real alpha channel, and their
site exposes it as a "Transparent BG" button beside the prompt box. That button
is a tag shortcut. There is no request field for transparency: the whole feature
is the tag `2.1::transparent background::`, at the weight NovelAI's own release
notes recommend, and the model does the rest.

MooshieUI copies the behaviour but not the placement. The toggle lives in the
NovelAI advanced section and the tag is appended by `payload::with_transparency`
while the request body is built, so it never appears in the user's prompt box.
That is the point of doing it in Rust: the toggle owns the tag, so turning the
toggle off takes the tag away again cleanly, and a saved prompt does not carry a
setting the user cannot see. Both copies of the prompt in the request body (the
`v4_prompt` caption and the top-level `input`) get the same appended text,
because NovelAI reads both.

Three guards sit around the injection:

- **`models.alpha` gates it.** Only the two V5 rows carry the flag. On V4.5 or
  V4 the toggle is hidden by `supportsNovelAiTransparency`, and the tag is
  dropped server side regardless, so a stale persisted setting cannot spend
  Anlas on a picture of a checkerboard.
- **A prompt that already says `transparent background` is left alone**, so a
  user who typed the tag themselves does not get a second copy fighting the
  first one's weight.
- **The free local post-process is skipped while the toggle is on.** That pass
  round-trips the image through ComfyUI's `LoadImage`, whose IMAGE output is RGB
  (alpha goes to the MASK output), so the transparency just paid for would come
  back flattened onto black. `transparency_requested()` in `novelai/mod.rs`
  mirrors the payload's condition exactly, and the panel warns before the
  request is sent rather than after the Anlas is gone.

Nothing else in the output path needed changing. The PNG NovelAI returns is
passed through byte for byte and the gallery encoders are RGBA already.

### 2.12 Enhance is an img2img pass, not a new endpoint

NovelAI's own Enhance panel is an image-to-image generation at a larger canvas,
not a separate upscaler, so nothing new was added on the Rust side. The modal
builds the same `GenerationParams` a normal generation sends, sets
`novelai.action` to `img2img`, attaches the source image, and hands it to
`requestGeneration`. The result comes back through the usual synthetic `nai-`
prompt id and `comfyui:*` events.

Three consequences follow from that, and they are the whole design:

- **The generation panel is the enhance prompt box.** Prompt, undesired content
  and characters all come from `generation.toParams()`, so whatever is typed in
  the panel is what the enhance draws. There is deliberately no prompt field in
  the modal: a second copy would have to be kept in sync with the character
  boxes and the V4/V5 prompt encoding, and NovelAI's panel works the same way.
- **Magnitude is a UI over strength and noise.** NovelAI exposes the raw pair;
  most users only want "change it a little" or "change it a lot". The modal
  shows a single Magnitude control from 1 to 5, defaulting to 3, and
  `magnitudeToDenoise()` in `src/lib/utils/novelaiEnhance.ts` interpolates the
  strength/noise pair from a five-row table. The advanced disclosure swaps in
  the two raw sliders, and while it is open they win, because a magnitude the
  user cannot see must not override the sliders they are looking at.
- **The quoted size must be the generated size.** `build_request` re-snaps every
  dimension to the nearest multiple of 64, so the frontend mirrors that rule in
  `snapDimension()` rather than quoting a size the backend will change.
  `maxEnhanceScale()` then walks the scale down in 1% steps until the *snapped*
  target fits under 3MP, because snapping can round a nominally-fitting scale
  back over the ceiling.

3MP is NovelAI's own ceiling for this path, the same figure the Director Tool
pricing note works against. A source already at or near it gets no usable
enlargement, so the Max button is hidden below 1.05x rather than offered as a
button that quotes the same resolution as 1x. A fixed 1.5x sits between the
two, matching NovelAI's own panel, and is hidden by the same rule when Max is
already below it.

Cost is quoted with the existing `estimateNovelAiCost()`, at the target size,
one sample, and the enhance's own strength (`strength < 1` scales the per-sample
cost). Unlike the Director Tools modal, this one *can* state a real figure,
because it has already decoded the source to learn its true pixel size.

Reading those dimensions is the one piece of work the modal does up front.
`OutputImage` carries no width or height, and `metadata.size` records what was
*requested*, which an upscaled or imported image no longer matches. The modal
therefore decodes the source once on open through
`loadOutputImageForGenerationInput()`, caches the base64 so submitting is
instant, and guards the write with an identity check on the store's `source` so
a stale in-flight decode cannot land in a re-pointed modal.

### 2.13 Upscale is a real endpoint, Variations is not

Enhance's neighbours in the same modal go two different ways, and which way
each goes is decided by NovelAI, not by us.

**Upscale is the one thing here that is its own endpoint.** `POST
{IMAGE_BASE}/ai/upscale` takes `{image, model: "nai-diffusion-5-curated",
declared_blur_sigma: 0}`, the body NovelAI's own web client sends, and returns
the same ZIP of PNGs every other image call returns, so
`response::unpack_images` handles it unchanged. It enlarges by a fixed 2x and
takes no prompt, seed, steps, sampler, size or factor. `NovelAiClient::upscale()`
in `novelai/client.rs` is the whole client side. (Until 2026-10 it was a 4x
route on `api.novelai.net` taking `{image, width, height, scale}`; see the
2026-10-07 entry in section 7.)

It still does **not** get a Tauri command of its own. `novelai_generate`
already owns the queue, the synthetic `nai-` prompt id, `deliver_image`, the
JXL gallery write and the browser-mode route, and an upscale needs every one of
them. So the request rides that command and is routed inside it: `run_inner`
checks `is_upscale_request()` before it builds a payload, and hands off to
`run_upscale()`, which emits one 0/1 progress frame, honours cancellation, and
finishes with the usual `comfyui:executing` `node: null`.

The routing flag is `novelai.action == "upscale"`, and the safety property that
makes that acceptable is in `normalise_action`: it collapses anything it does
not recognise to `generate`, and `"upscale"` is deliberately not one of the
values it recognises. A stray upscale action can therefore never fall through
into a generation payload and be billed as a fresh image. It either reaches
`run_upscale` or it becomes a plain generate, never a paid accident.

**The input ceiling is an area, not a pair of side limits.** One megapixel,
which is why the default 832x1216 portrait fits at 1,011,712 px despite being
past 1024 on one side. `UPSCALE_MAX_PIXELS` in `novelai/mod.rs` and
`upscaleFits()` in `novelaiEnhance.ts` are the same number twice on purpose:
the backend enforces it, and the frontend copy exists so the modal can say
"this image is 1467x2144, use Enhance instead" before the click rather than
after a rejected request. An already-enhanced image is normally over it, which
is the common case that message exists for.

The returned size is **not** snapped to the 64px grid. That grid is a property
of the diffusion path; the upscaler returns exactly four times the source,
odd dimensions included, so `upscaleTargetSize()` does no rounding beyond
`Math.round`.

**Variations is frontend-only.** NovelAI has no variations endpoint either;
its own panel sends a batch of img2img runs at the source size with a low
strength. So does this one: `batch_size` from the count slider, `strength` from
the variety slider, `noise` at 0, and a fresh `seed = "-1"` on every submit so
clicking twice does not re-buy the same set. `mode` is `image_edit`, not
`img2img`, for the same reason Enhance uses it: `img2img` would overwrite that
tab's last output.

**All three share one modal and one decode.** The store's `action` field picks
the tab, and `setAction()` deliberately leaves the decoded source and its
measured size alone: they describe the image, not the action. Switching tabs
re-prices, it does not re-read. The entry points (lightbox buttons, gallery
context menu) open the modal directly on the tab the user asked for, so landing
on the wrong action costs a click, not a reopen.

### Upscale and variations pricing

NovelAI publishes **no cost or quote endpoint**. There is nothing to ask. Every
Anlas figure in this app is computed locally by `novelaiCost.ts`, which is a
reconstruction of the cost function NovelAI's own web bundle ships, and the
only thing that confirms a real charge is the balance readout above the
generate button.

That reconstruction does not cover the upscaler at all, because the upscaler is
not a diffusion request and has no pixels-times-steps to price. `UPSCALE_COST`
is therefore a flat observed 1 Anlas, with a documented free case: Opus
upscales images of 640x640 or under (read as an area, like every other limit
here) at no charge. `novelAiUpscaleCost()` is those two rules and nothing else.

Variations, by contrast, falls straight out of the existing formula, and this
is where the commonly quoted "about 48 Anlas" comes from:

```
832x1216 @ 28 steps  ->  ceil(2.9863 + 16.2985) = 20,  x1.5 COST_FACTOR = 30
4 samples at strength 0.4  ->  4 * ceil(30 * 0.4) = 4 * 12 = 48
```

Which is exactly why `VARIATION_COUNT_DEFAULT` is 4 and `VARIETY_DEFAULT` is
0.4. The defaults were chosen to reproduce the figure, not the other way round.
Change either slider and the quote moves with it, because it is the same
`estimateNovelAiCost()` call the generate button uses, given `nSamples` and the
variety strength.

## 3. The free local post-process

NovelAI has already been paid for the pixels it returns, so upscaling and face
fixing them on the user's own GPU costs nothing extra. That pass is a normal
ComfyUI graph, built by `src-tauri/src/templates/upscale_standalone.rs`.

It does not hand-assemble a graph. It derives a refine-only img2img
`GenerationParams` and calls the ordinary `build_workflow`, because
`img2img::build` already short-circuits after `LoadImage` in refine-only mode.
That keeps the v-prediction, cascade, rectified-flow and smart-guidance
injections in one place.

Two details make it work:

- **The checkpoint has to be swapped.** In NovelAI mode `params.checkpoint`
  names a NovelAI model that ComfyUI cannot load, so the request carries a
  separate `local_checkpoint` (plus its architecture and v-pred flag). Without
  one, the pass is skipped and the image is delivered untouched.
- **The prompt is translated, not swapped.** The top-level prompt reaches Rust
  in the syntax the user wrote, NovelAI weights included (see section 4).
  `upscale_standalone::build_params` runs it through
  `prompt_syntax::from_novelai` so the local pass gets ComfyUI syntax. The
  request also carries optional `local_positive_prompt` and
  `local_negative_prompt` overrides, already in ComfyUI syntax, for a caller
  that wants the local pass to run on different text; when they are null the
  translated top-level prompt is used.

All stages report as one generation. With NovelAI face detailing enabled, the
local refiner uses a private ComfyUI websocket connected before submission. It
relays progress/previews under the original NovelAI prompt id and returns its
lossless PNG to the face stage. Its output and terminal events stay private,
and its GPU worker is released without finishing the NovelAI queue entry.
Without a following NovelAI face stage, the usual alias-bound ComfyUI
handoff continues to publish the final image and completion.

**Known limitation: the local pass runs on single-image generations only.** One
ComfyUI prompt maps to one alias and one GPU worker, and the first terminal
event finishes the queue entry. A multi-image NovelAI batch has no safe
single-prompt handoff, so batches are delivered untouched and a warning is
logged. Generating one image at a time is the way to get the free upscale today.

**It is also skipped while Transparent BG is on**, for the reason in section
2.11: the pass would flatten the alpha channel onto a solid background.

### 3.1 The NovelAI face detailer

The local pass above fixes faces with a *different* model than the one that drew
the image, which is exactly the thing NovelAI users notice. The NovelAI face
detailer keeps detection local and sends the repaint back to the selected
NovelAI model, including when a local checkpoint refined the image first.

It lives in its own panel (`NaiFaceDetailSettings.svelte`), sibling to the
NovelAI panel, visible only in NovelAI mode, and it **replaces** the FaceFix
panel there. Its settings are `novelai.face_detail.*`, never the persisted
`facefix_*` values, which belong to local mode and would otherwise drive a pass
the user cannot see.

**The pipeline**, per single-image generation: base render → enabled local
refiner/upscale → NovelAI face detection and repainting → final output. Without
a local pass, face detailing operates directly on the base render.

1. **Detect locally.** A detect-only ComfyUI graph (`templates/face_detect.rs`)
   runs `LoadImage` into the new `MooshieFaceDetect` node, which returns
   bounding boxes as JSON in its `ui` output. No checkpoint, VAE or CLIP is
   loaded, so this path needs a running ComfyUI with `ultralytics` and a
   detector weight, but **not** a local SD checkpoint. `novelai/detect.rs`
   submits and polls history for the result.
2. **Plan the crop in Rust.** `face_pass::plan_crop` squares up the box,
   applies the padding multiplier, clamps to the image, snaps to 64 and decides
   the request size using Guide Size, capped within 1024×1024. The source
   rectangle is retained so the result can be resized back to the same area.
3. **Build the face prompt.** Never the full positive prompt. See below.
4. **img2img on the same model**, one request per face, `n_samples = 1`,
   steps capped at `FREE_STEPS` for `fit_free`, or the requested detailer steps
   for `allow_paid`, and `seed + 2 + i`. Each crop streams preview and progress.
5. **Composite in Rust.** `face_pass::composite_face` does a cosine-ramp
   feathered alpha blend with a floor of `min(h, w) / 6`. Each result is first
   resized to its original crop dimensions. Each face crops from the running
   composite, preserving the final image dimensions.

**Why img2img and not infill.** Infill switches to the model's
`inpainting_id`. V5 Curated has no inpainting model of its own and borrows 4.5
Curated's, so a masked face pass on V5 Curated would be painted by a different
model than the image it is fixing, which defeats the whole point. NovelAI masks
are also hard-edged at latent resolution (8 px blocks), so a border-ring mask
buys no better seam than the pixel-space feather and costs the same.

**The free window is mirrored in Rust.** `face_pass::FREE_PIXELS` (1 MP) and
`FREE_STEPS` (28) are a deliberate duplicate of `OPUS_FREE_PIXELS` /
`OPUS_FREE_STEPS` in `src/lib/utils/novelaiCost.ts`, because the runtime
decision (guide sizing and step limits) happens in Rust while the cost badge
is computed in the frontend. A unit test pins the constants; change one side and
change the other.

`anlas_policy` controls the face-request step limit:

- `fit_free` (default): cap steps at 28 as well as fitting the size window. The crop is covered only when the account
  and model have an available free allowance; an exhausted V5 allowance still costs Anlas.
- `allow_paid`: retain the requested detailer steps, including values above 28.
  Crops still use Guide Size with a hard 1024×1024 ceiling, even under this
  policy; it does not send a large face at native dimensions.

**Oversized faces.** A padded face crop wider or taller than 1024 px is
downscaled for one NovelAI img2img request, then the result is resized back and
feathered into the original area. Guide Size still controls the working
resolution; smaller guide settings remain valid and small faces are enlarged
as before. The 1024×1024 ceiling also applies to imported settings above 1024
and to `allow_paid`. Aspect ratio is maintained subject to the 64 px request
grid. There is no tiled face pass.

Large source crops are possible after upscaling or in close-ups. For example,
a 768 px face at padding 1.5 produces a 1152 px crop; only its working copy is
reduced. Close-ups are still processed when face detailing is enabled; users
can turn it off when the original face already looks good.

Each face consumes its own model allowance or Anlas. The Generate button's
base estimate excludes these detector-dependent requests. Fitting the size
and step limits does not guarantee free use on every plan or with an exhausted
allowance. Completed faces remain in a partial result if a later request fails;
cancellation stops further requests and suppresses final output.

**The face prompt** comes from three sources merged, in priority order:

1. Identity from the user's prompt, via `prompt_assistant::grounding::extract_face_tags`.
2. Attributes read off *this crop* by the WD tagger, reusing the interrogator's
   model and its `wd-eva02-large-tagger-v3` default, at a higher threshold than
   the interrogator uses.
3. A fixed framing anchor, `portrait, close-up, face focus`.

A tagger run on a face crop structurally cannot emit `full body`, `standing` or
`cowboy shot`, because none of that is in the pixels. That is the whole reason
it beats parsing the prompt: the failure mode is removed by construction rather
than by a blocklist that has to stay complete. What is filtered is defect tags
(`blurry`, `lowres`, `bad anatomy`, `3d`, ...), plus ratings and copyright tags.

`FacePromptTier` is the fallback chain: full merge, tagger only, prompt identity
only, generic quality. It **never** falls back to the complete positive prompt.
That fallback is what puts full-body composition tags on a face crop, and a unit
test pins that it cannot happen. When the tagger model or the ORT library is
absent, `prompt_mode = auto` degrades down this chain silently rather than
downloading 1.26 GB mid-generation.

**Rate limits.** Faces are strictly sequential, with `FACE_GAP` (400 ms) between
requests and one retry after `RATE_LIMIT_BACKOFF` (6 s) on a 429. The backoff is
a fixed constant, not the response's `Retry-After`: `client::check_status` turns
the response into an `AppError` without reading headers, and threading the
header through would touch every `ApiError` construction site in the crate for
one call path. If the retry fails, the composite so far is delivered rather than
losing the paid base image.

**The `detailer_engine` dropdown** picks who paints: `novelai` (the above) or
`local` (the existing ComfyUI checkpoint pass, now driven by
`face_detail.*` instead of `facefix_*`). Under `local`, the Anlas controls are
hidden (nothing is billed), the local checkpoint is shown read-only because it
is owned by the NovelAI panel, and picking the engine implies
`local_post_process`, which gates the whole handoff. `auto` prompt mode degrades
to prompt identity only under `local`, because the local path never produces a
crop in Rust for the tagger to read.

**Same limits as the local pass:** single-image generations only, and skipped
while Transparent BG is on, since the crop path flattens alpha.

Skipped, failed and partially completed face passes emit notices; completed
crops remain in a partial result. Face steps follow the main Steps setting
until explicitly overridden, and changing main Steps synchronizes them again.
New face-detail settings use confidence 0.4 and strength 0.5. Compositing
preserves the original NovelAI PNG text chunks together with post-processing
information, as does copying the saved PNG to the clipboard.

## 4. Prompt syntax

The prompt box holds whatever the user typed or imported, in any of the
supported weight syntaxes, and nothing rewrites it there. It is translated only
when a request is built, and only as far as the backend needs
(`src/lib/utils/promptWeightSyntax.ts`):

- **Outside NovelAI mode** NovelAI weight syntax (`1.1::tag::`, `{tag}`,
  `[tag]`) is translated into ComfyUI syntax (`(tag:1.1)`).
- **In NovelAI mode** NovelAI syntax goes out exactly as written. A1111 or
  ComfyUI weights (`(tag:1.2)`) are converted to NovelAI syntax in Rust
  (`prompt_syntax::to_novelai`), which leaves text already in NovelAI syntax
  alone.
- **A prompt imported from a NovelAI image** keeps the syntax NovelAI wrote,
  in the base prompt, the undesired content and every character box.
- **The weight buttons** edit a weighted tag in the syntax it already has. A
  plain selection is wrapped as `(tag:1.05)`, or as `1.05::tag::` while a
  NovelAI model is selected.

Until 2026-11-13 a NovelAI prompt was converted to ComfyUI syntax in the
frontend and back to NovelAI syntax in Rust. That round trip changed the text
NovelAI received: `1.2::a, b::` became one span per tag, weights were rounded
to two decimals, and `-1::hat::` lost its sign and went out as `-hat`. Imports
were converted to ComfyUI syntax as well, so a prompt copied off novelai.net
never looked the way it was written.

The `@` sigil is also mode-dependent. In ComfyUI mode artist tags are inserted as
`@tag`. In NovelAI mode they are inserted bare, because there `@` is the
prompt-chunk reference sigil (`@[chunk name]`), not an artist marker.

That decision lives in one place: `generation.artistTagPrefix` and
`formatArtistTag()`, with the pure string work in `src/lib/utils/artistTag.ts`.
Matching and removal use the same prefix, and in NovelAI mode, where a bare
artist tag looks like any other danbooru tag, the artist index is what tells
them apart. Saved styles keep a narrower rule (`animaArtistTagPrefix`), because
only Anima-family checkpoints were trained on `@artist`.

The `artist:` prefix is dropped on the way out. Danbooru tags its posts with the
bare artist name; `artist:` is the search-box category filter, and NovelAI's
tag suggestion box uses the same word to filter suggestions to artists, which is
how it ends up in prompts. The model never saw it, so it only spends tokens.
`payload::strip_artist_prefixes` removes it (any case, plus spaces after the
colon) at tag boundaries in the base prompt, the negative prompt and every
character prompt and UC. It has to follow a comma, newline, `::`, `{`, `[`, `(`
or the start of the prompt, so `artist name`, `artist_name` and `subartist:`
survive. The `Text:` block is lettering and is left alone. The prompt box and
the saved metadata keep what the user typed; the NovelAI token bar counts the
typed text, so it reads a few tokens high when prefixes are present.

On V5, quoted prompt text is auto-formatted into a `Text:` block, mirroring
what NovelAI's own frontend does for V5's text rendering.
`payload::with_text_blocks` collects everything inside `"..."`, `“...”` or
`「...」` pairs and appends it as a single `Text:` line at the very end of the
prompt, multiple pieces separated by an empty line, the placement NovelAI's
docs prescribe. The quoted text also stays where it was typed, since the docs
recommend describing the text naturally in the prompt as well. Three
deliberate rules: pre-V5 models are untouched (`auto_text` in the model
table), a prompt that already contains a manual `Text:` line disables the
auto-formatting entirely (NovelAI's own behaviour), and the block is appended
*after* the transparent-background tag so it stays last. Straight quotes are
paired by toggle scanning, first `"` opens and the next closes, so an inch
mark like `5"` can start a false pair; NovelAI's client has the same
ambiguity, and typographic or CJK quotes avoid it.

## 5. Security

The NovelAI API key is a user secret. There are two paths for it depending on
who is asking, and the rules below apply to the desktop/admin path unless
stated otherwise.

- Desktop app, localhost callers, and admin accounts use the key stored in the
  app config, carried forward by `preserve_secrets()` so a config write that
  omits it cannot blank it. Clearing is explicit, through
  `set_novelai_api_key("")`. This is the same handling the existing Civitai key
  gets. Regular hosted accounts do not use this path at all; see "Per-account
  keys" below.
- Redacted to null in the config JSON sent to browser clients, alongside a
  `novelai_api_key_configured` boolean so the UI can show "key set" without ever
  receiving the value. For any account that `resolve_username`
  (`webserver.rs`) names, which includes moderators, that boolean now reports
  the CALLING ACCOUNT's own key state, not the instance owner's. Admin-role
  accounts are the deliberate exception: `resolve_username` returns `None` for
  an admin, so `scrub_nai_key_for_user` never runs on that response at all, and
  an admin sees the config key exactly as localhost and the desktop app do,
  including the real key in plain text when `include_secrets = true`. That is
  by design, since admins are treated as the instance owner. `get_config` used
  to hand moderators `include_secrets = true`, which meant a moderator received
  the host's real NovelAI key in plain text; `scrub_nai_key_for_user`
  (`webserver.rs`) now blanks `novelai_api_key` on that response and substitutes
  the caller's own `user_secrets::has_nai_key()` result before the payload
  leaves the server.
- Moderator settings saves also preserve the owner's NovelAI key, even if a
  full `update_config` payload supplies a replacement. Account keys can only
  be changed through `set_novelai_api_key` for the calling account.
- Never logged. `NovelAiClient` deliberately does not derive `Debug`. The
  resolved-credential wrapper `NaiCredential` (`novelai/mod.rs`) has a
  hand-written `Debug` that always prints `NaiCredential(***)`, regardless of
  which key it holds, so a stray `{:?}` on an enclosing struct cannot leak a
  key into the ring-buffer log or a diagnostic export.
- The NovelAI commands are open to any authenticated account; they are no
  longer moderator-gated. Anonymous (unauthenticated) callers are still
  rejected before a command is dispatched, same as any other command. What
  used to gate a LAN guest from billing the host's Anlas is now the key
  itself: an account with no NovelAI key of its own cannot generate, so it
  cannot spend anybody's balance but its own. See "Per-account keys" below.

### Per-account keys

A hosted MooshieUI instance can serve several accounts from one process.
Credential selection keeps regular users' and moderators' requests on their
own account instead of billing the instance owner:

- Every regular user and moderator supplies their own NovelAI key, added in
  Settings > NovelAI. Without one, NovelAI models are absent from the model
  list, and attempting to generate anyway fails with "No NovelAI API key on
  this account. Add your own key in Settings." (`novelai::resolve_credential`
  in `novelai/mod.rs`).
- Desktop and admin behavior is unchanged: they keep using the key in
  `config.json`, resolved the same way it always was.
- Promoting an existing account to `admin` changes which key it uses:
  `resolve_username` starts returning `None` for it, so it switches to the
  instance owner's `config.json` key and its own `secrets.json` is left on
  disk unread. Its NovelAI usage then spends the instance owner's Anlas, not
  its own subscription. Demoting it back restores its own key, because the
  file is deliberately not deleted on promotion.
- Keys are stored at `{app_data_dir}/users/{sanitized}-{8hex}/secrets.json`,
  encrypted with XChaCha20-Poly1305 and bound to the username as additional
  authenticated data. The directory name is not the raw username:
  `sanitize_username` (`src-tauri/src/user_secrets.rs`) filters the username
  down to alphanumerics, `_` and `-`, then appends a dash and the first 8 hex
  characters of the SHA-256 of the lowercased raw username. That suffix exists
  because account creation only lowercases usernames without otherwise
  restricting their character set, so two distinct accounts such as `bob` and
  `b.o.b` would otherwise filter down to the same `bob` directory and silently
  clobber each other's stored key.
- Storage paths and encryption bindings use the same ASCII lowercase username
  as authentication. Deleting an account with different capitalization also
  removes its credential on case-sensitive filesystems.
- The master key that encrypts every stored key comes from
  `MOOSHIEUI_SECRET_KEY` (base64 of 32 bytes) if set, otherwise
  `{app_data_dir}/secrets.key`, generated on first use.
- On Kubernetes, put `MOOSHIEUI_SECRET_KEY` in a Secret so one volume snapshot
  does not carry both the master key and the ciphertext it decrypts. Generate
  one with `openssl rand -base64 32`.
- Rotating or losing the master key makes every stored key unreadable:
  decryption fails closed, the same as a corrupt file or a wrong username.
  Affected users are simply prompted to enter their key again in Settings;
  nothing else breaks.

### Director Tool pricing

NovelAI's docs say nothing about what a Director Tool costs. This was worked
out from the cost function in NovelAI's own web bundle (the same one
`novelaiCost.ts` was fitted against, down to the shared
`5.753298233447344e-7` step coefficient), then checked against reported
charges.

`/ai/augment-image` normalises the input to between 1MP and 3MP and prices the
call as a 28-step generation at that size. Note the absence of `novelaiCost.ts`'s
1.5 `COST_FACTOR`: augmentation is billed off the raw figure.

```
base = ceil(2.951823174884865e-6 * px + 5.753298233447344e-7 * px * 28)
```

The cost therefore tracks the **source image's size**, not the tool:

| Source | Line Art / Sketch / Colorize / Emotion / Declutter | Background Removal |
|--------|---------------------------------------------------|--------------------|
| 1MP or under, e.g. 832x1216 | 20, or free on Opus | 65 |
| 2MP, e.g. 1024x1536 | 30 | 95 |
| 3MP upscale, e.g. 1467x2144 | 60 | 185 |

Two rules produce that table:

- Opus's free generation allowance is 1MP or under at 28 steps or fewer. A tool
  run on an image inside it is free; run on an upscale it is not, on any plan.
  The 1467x2144 row is a user-reported charge the formula reproduces exactly.
- Background Removal is excluded from the allowance outright and billed
  `base * 3 + 5`, so it costs Anlas on every plan at every size. The 832x1216
  row is a reported charge.

`toolAlwaysCostsAnlas()` in `directorTools.svelte.ts` encodes the second rule.
The first is deliberately not in code: the modal has no cheap way to learn the
source image's pixel size. `OutputImage` carries no dimensions, the preview it
is handed is a thumbnail, and a JXL gallery entry cannot be measured without a
full transcode. The UI states the 1MP threshold in words rather than showing a
figure it cannot compute. Wiring `gallery_index`'s `width`/`height` columns
through to the frontend would make a real per-image estimate possible.

## 6. Known unknowns

These are inferences, not confirmed facts. They are listed so the next person
does not mistake them for verified behaviour.

1. **The Anlas cost badge is an estimate, not NovelAI's number.** The formula
   in `src/lib/utils/novelaiCost.ts` was fitted from observed prices. NovelAI
   publishes no formula, though its web client does ship one: see the Director
   Tool pricing note above, where the same step coefficient turns up. What is
   still unverified is the 1.5 `COST_FACTOR` on top of it, which no extracted
   source accounts for. The badge is prefixed with `~` and the readout above the generate
   button remains the authority on what was actually spent.
2. **`n_samples` is clamped to 1 through 8** in `payload.rs`. NovelAI's real cap
   is unconfirmed.
3. **The image estimate on the Opus bar is NovelAI's own approximation.** The
   allowance is a percentage, not an image count; `17.3` images per percent is
   the ratio the website applies, and it is presented as approximate there too.
4. **The 22-character cap comes from NovelAI's announcement, not the API.**
   V5's free positioning was demonstrated with 22 characters, so that is what
   the model table seats, but the API's actual limit is unconfirmed and
   `payload.rs` truncates to the table's cap rather than find out on a paid
   request.
5. **Whether NovelAI's stealth PNG metadata survives a transparent
   background.** NovelAI hides generation metadata in the low bits of the alpha
   channel of images that have no meaningful alpha. A real cut-out uses that
   channel for picture data, so the stealth payload is either omitted or written
   somewhere the reader does not look. `novelaiPngMetadata.ts` also reads the
   visible `Comment` chunk, which is what the app actually relies on, so a
   missing stealth layer costs nothing here. It is listed because the
   interaction is unverified, not because it is known to break.

`Subscription.extra` captures any key the backend does not name, and
`fetch_subscription` logs them at debug level, so a field NovelAI adds later
shows up rather than being silently dropped.

Confirmed since the first draft, and no longer guesses: the four offered model ids
and the configured inpainting mappings, the subscription host, the `usage` field names
and the direction of `percent`, the streaming protocol, and that
`normalize_reference_strength_multiple` is inert server side (see section
2.10).

<a id="7-manual-test-checklist"></a>

## 7. Historical manual test checklists

The following dated entries preserve implementation notes and proposed manual
checks. They are not evidence that every listed check was run, and some describe
behavior that later releases changed. Use sections 1–6 and the wiki for current
behavior. Automated tests cover local logic, not live NovelAI account requests.

### 2026-11-25 - Precise Reference enabled for NovelAI V5 Full and V5 Curated

**What changed.** NovelAI shipped Precise Reference for V5 Full and V5 Curated on
2026-11-24. MooshieUI now enables `precise_reference` on both V5 models with the
V5 protocol differences verified against `novelai.net`:

- 97-entry aspect-ratio bucket cover-crop (`reference_canvas::bucket_reference`)
  with preserved alpha and stealth-PNG alpha LSB cleanup (`254 -> 255`, `1 -> 0`).
- New **Outfit** reference (`costume`) and **Prefer same outfit** toggle
  (`character_mainoutfit` / `character&style_anyoutfit`), downgraded or skipped
  cleanly on V4.5.
- Strength range expanded to `0..5.0` (with clickable numeric editing); Fidelity
  hidden on V5 and pinned to `0.0` secondary strength.
- Precise Reference omitted on V5 inpainting/outpainting (`infill`) with an inline
  warning, and V5 Full Medium effort automatically forced to High effort while
  active Precise References apply (restoring Medium once cleared).
- `face_detail::crop_request` clears `vibes` and `director_references` so per-face
  img2img crops never bill 5 Anlas/ref/face or receive full-body/outfit cues.

**Manual check.** With a live NovelAI key on V5 Full and V5 Curated:
1. Generate with Character + Outfit + Style references (Strength > 1.0, e.g. 2.5)
   and toggle **Prefer same outfit**; verify 5 Anlas/ref surcharge matches NovelAI.
2. Enable Medium effort on V5 Full with an active Precise Reference; confirm UI
   locks Medium to High effort and generation uses `nai-diffusion-5-full` (restoring
   Medium when the reference is removed).
3. Switch to Inpainting with a Precise Reference attached; confirm warning appears,
   Anlas quote drops the reference surcharge, and infill succeeds cleanly.
4. Click **Use** on a Characters card in V5 mode and verify the portrait attaches as
   a Precise Reference.

### 2026-10-07 - Upscale moved to the image host as a 2x V5 upscale

**Reported by:** the user: "Generation failed: API error (404): Cannot POST
/ai/upscale".

**Root cause.** NovelAI retired the standalone upscaler on `api.novelai.net`.
Unauthenticated probes show the API host still serving its other routes (for
example `/ai/generate-image` answers 400 for an empty body) but `/ai/upscale`
answers 404 "Cannot POST /ai/upscale", the generic missing-route reply. The
image host answers the same path with 401, so the route lives there now.
SillyTavern and `novelai-python` still post to the API host, so they are no
reference this time; NovelAI's own web client is. Its bundle defines
`UpscaleImage` as `ImageBackendUrl + "/ai/upscale"` and posts
`{image, model, declared_blur_sigma}` with `model = "nai-diffusion-5-curated"`
and `declared_blur_sigma = 0` (JSON when its legacy-request debug flag is on,
multipart otherwise; the image is base64 either way). It records the result as
`width * 2` by `height * 2`, so the factor dropped from 4x to 2x. The upscale
price table and the 3,145,728-pixel input limit are unchanged.

This also explains the 2026-08-25 entry: the image host's route at this path
was already the new upscaler, which is why it asked for a `model`.

**The fix.** `upscale()` posts to `IMAGE_BASE` with the web client's body,
built by `upscale_body()`; `API_BASE` is gone. `UPSCALE_SCALE` and the
frontend's `UPSCALE_FACTOR` are 2, and the upscale tab, subtitle and note take
the factor as `{factor}` instead of hard-coding 4. The subtitle and note no
longer promise that nothing is redrawn, since the upscaler is now a V5 model.

**Test.** `upscale_body_matches_the_web_client` pins the body. The live call
needs a NovelAI key, so it is covered by the manual check below.

**Manual check.** With a NovelAI key, open an image's NovelAI Enhance modal,
choose **Upscale 2x** and run it. Expect a new image at twice the width and
height, and the quoted Anlas price to match what NovelAI charges.

### 2026-09-10 - Per-account NovelAI keys

**Requested by:** the user: "for the API key input for NAI mode, if we're
hosting a server of it and people are accessing it remotely, make the NAI key
account specific to avoid breeching NAI's TOS", because several people sharing
one instance-wide NovelAI key breaches NovelAI's terms of service.

**What changed.** Architecture and the storage/redaction rules are in section
5. In short: each hosted account now supplies its own NovelAI key
(`user_secrets.rs`, encrypted with XChaCha20-Poly1305, keyed by
`MOOSHIEUI_SECRET_KEY` or a generated `secrets.key`); `novelai::resolve_credential`
resolves which key pays for a request at the edge, before a prompt id is
minted; the four NovelAI commands are no longer moderator-gated, so the key
itself is the only remaining gate; and `scrub_nai_key_for_user` stops a
moderator's `get_config` response from disclosing the instance owner's real
key.

**Automated coverage:** credential selection and missing-key rejection,
cross-account encryption and storage isolation, key clearing and deletion,
config redaction, moderator config-write protection, and command permissions
run in `cargo test`. Desktop requests without a key now fail before entering
the queue, matching hosted requests.

**Live testing still needed:** the UI and paid API flows below require a
running app and NovelAI account. Unit tests do not call NovelAI's servers.

| # | Step | Expected |
|---|------|----------|
| 1 | Desktop (`npm run tauri dev`): Settings > NovelAI | Shows the key input as before |
| 2 | Desktop: a saved key | Still generates, still shows Anlas, Director Tools still work |
| 3 | Desktop: the face detailer | Still runs and bills the same key |
| 4 | Hosted/LAN browser mode, regular (non-moderator) account: Settings > NovelAI | Now visible |
| 5 | Before adding a key | NovelAI models are absent from the model list |
| 6 | Generating anyway (if reachable) | Errors with "No NovelAI API key on this account", inline, and leaves nothing stuck in the queue |
| 7 | Add a key | Models appear, Anlas readout shows YOUR balance, generation works, Director Tools work |
| 8 | Clear the key (empty save) | Models disappear again |
| 9 | Cross-account isolation: log in as a second account with no key | NovelAI models are absent, and the Anlas readout does not show account one's balance |
| 10 | As a moderator account, open Settings > NovelAI | The key field is empty and "A key is saved" reflects the moderator's own key, not the host's |
| 11 | Delete an account that had a key | `{app_data_dir}/users/{sanitized}-{8hex}/secrets.json` for that account is gone |
| 12 | Restart the server | Each account's key still works (the master key file persisted) |

### 2026-09-09 - The NovelAI face detailer

**Requested by:** the user: "instead of using a local llm to inpaint a face
segment, what if we use NovelAI when in NAI mode for it?", then "the image
segmenter itself will still be a local model, it's just the model used to
generate within that masked segment is NAI", then "let's make this only
available in NAI mode ... a dedicated separate face detailer for NAI mode, in
it's own panel, not inside the NAI panel", with "let's use a detailer engine
dropdown inside the new panel".

**What changed.** Architecture in section 3.1. In short: a new panel
(`NaiFaceDetailSettings.svelte`) that replaces FaceFix in NovelAI mode, a
detect-only `MooshieFaceDetect` ComfyUI node feeding Rust-side crop and
composite (`novelai/face_pass.rs`, `novelai/face_detail.rs`,
`novelai/detect.rs`), per-face img2img on the same NovelAI model, a
tagger-derived face prompt that can never fall back to the full positive
prompt, a Rust mirror of the Opus free-window rule with a `fit_free` /
`allow_paid` policy, and a `detailer_engine` dropdown that keeps the old local
checkpoint pass available but now drives it from `face_detail.*` instead of the
stale `facefix_*` values. 44 new i18n keys across all 12 locales.

**Testing needed:** yes, and a lot of it. Every branch below spends either a
NovelAI request or a real Anlas balance, so none of it is covered by
`cargo test`.

| # | Step | Expected |
|---|------|----------|
| 1 | NovelAI mode, Opus account, enable the face detailer, generate a single portrait with one face | Progress reads "NovelAI face 1/1"; face is sharper; Anlas balance unchanged |
| 2 | Generate a group shot with three visible faces, `max_faces` 3 | Three sequential passes, roughly 400 ms apart; all three faces repainted; balance unchanged |
| 3 | Same, `max_faces` 1 | Only the highest-confidence face is repainted |
| 4 | Sign in on a non-Opus account | Panel shows the "every face pass costs Anlas" notice; the generate cost badge includes the worst case |
| 5 | V5 model with the Opus allowance empty | Panel shows the V5 allowance notice; face passes are billed |
| 6 | 832x1216 portrait with local upscale on, policy `fit_free` | Panel shows the >1 MP warning; the crop request is downscaled; balance unchanged |
| 7 | Same image, policy `allow_paid` | Stronger warning in the panel; crop sent at full size; balance drops by roughly one image per face |
| 8 | Set steps to 40, policy `fit_free` | Panel shows the "clamped to 28" note; the request carries 28 |
| 9 | Enable Transparent BG on V5, generate | Face pass is skipped, image delivered untouched, warning in the log; alpha intact |
| 10 | Batch of 4 with the detailer on | Face pass skipped with a logged warning, same as the local pass |
| 11 | Trigger a 429 during face 2 of 3 (generate elsewhere at the same time) | One retry after 6 s; if it fails, the composite with face 1 is delivered rather than nothing |
| 12 | Cancel mid-pass, between faces | Generation stops; the partial composite is delivered, not the raw image |
| 13 | Remove the tagger model (or run with no ORT library), `prompt_mode = auto` | Panel shows the tagger note; prompt degrades to identity tags; no 1.26 GB download starts mid-generation |
| 14 | Stop ComfyUI, generate with the detailer on | Detection fails cleanly, base image is delivered, error surfaced rather than swallowed |
| 15 | Set `prompt_mode = custom` with text `1girl, smile` | The crop request carries exactly that plus the framing anchor, nothing from the main prompt |
| 16 | Switch `detailer_engine` to `local` | Anlas controls disappear; the local checkpoint line appears read-only; `local_post_process` turns itself on |
| 17 | With `local` selected and no local checkpoint picked | The "pick one in the NovelAI panel" warning shows; nothing arms |
| 18 | With `local`, move this panel's threshold/padding/feather sliders | The ComfyUI graph reflects them, not whatever FaceFix was last set to in local mode |
| 19 | Enable FaceFix in ComfyUI mode, switch to NovelAI mode, leave the new panel off | Nothing arms; no face pass runs |
| 20 | Switch back to ComfyUI mode | The FaceFix panel returns, the face detailer panel disappears, both keep their own settings |
| 21 | Reorder or collapse the new panel, restart the app | Layout and collapse state persist; older saved layouts pick the panel up automatically |
| 22 | Check the metadata of a detailed image | Stamped `mooshie_novelai_post_processed` |

### 2026-09-07 - The artist: prefix is stripped from outgoing NovelAI prompts

**Requested by:** the user, after asking whether `artist:jtveemo` does anything
`jtveemo` does not: "for token saving sakes let's make MooshieUI omit artist:
in actual tag submission and only submit the raw artist tag".

**What changed.** `payload::strip_artist_prefixes` runs on the base prompt (via
`without_artist_prefixes`, which skips the `Text:` block), the negative prompt
and each character prompt and UC. It is case-insensitive, eats spaces after the
colon, and fires only at a tag boundary. Nothing in the frontend changed: the
textarea, styles, artist index and metadata all keep the typed text. Four unit
tests cover boundaries, lookalikes, the `Text:` block and the full payload.

**Testing needed:** yes, one request, to confirm the strip is visible in the
request and nowhere else.

| # | Step | Expected |
|---|------|----------|
| 1 | NovelAI mode, prompt `artist:jtveemo, 1girl, artist name`, generate | Rust log shows the payload prompt as `jtveemo, 1girl, artist name`; the image is in jtveemo's style |
| 2 | Same prompt, add a character with prompt `1girl, artist:as109` and UC `artist:wlop` | Payload character prompt is `1girl, as109`, its UC is `wlop` |
| 3 | Prompt `artist:foo, 1girl` then a `Text:` line reading `artist:foo` | Payload is `foo, 1girl` with the `Text:` line still reading `artist:foo` |
| 4 | Open the generated image's metadata in the lightbox | The prompt shows `artist:jtveemo` as typed; the textarea is unchanged |

### 2026-09-05 - NovelAI img2img and inpainting returned a 500, and imports never change the resolution

**Requested by:** the user: "Generation failed: API error (500): Error
generating image, an internal error occurred ... when attempting i2i in NAI",
then "don't touch resolution ever, if it's set to 1024, always keep it at
1024, let the user change that, if an image is imported from metadata or i2i
never touch resolution".

**What was wrong.** The img2img and inpainting tabs upload their source to
ComfyUI's `/upload/image` and keep the returned filename (`img2img_input.png`,
`canvas_mask.png`) in the generation store. In NovelAI mode that filename
travelled unchanged through `toParams()` into the payload's `parameters.image`
(and `mask`), where NovelAI expects base64 PNG bytes. It could not decode a
filename and answered 500. Only Enhance, Variations and the import modal
converted to base64 in the browser, which is why those worked and the plain
img2img tab did not. The log matched: the request got as far as the character
summary and failed straight after, with no client-side validation error.

Separately, loading an image into img2img wrote its pixel size into width and
height, and a whole-image metadata import did the same from the `size` field.

**What changed.**

- Rust: `resolve_upload_images` in `novelai/mod.rs` runs right before the
  payload is built. Any `input_image` / `mask_image` that looks like an upload
  name (no `data:` prefix and contains a `.`, which base64 never does) is
  fetched back from ComfyUI's `/view`, decoded, fitted to the request's
  snapped width and height and sent as base64 PNG. The image is resized with
  Lanczos; the mask with nearest neighbour so it stays hard white-on-black.
  A missing or unreadable upload surfaces as an app error before any Anlas
  are spent. Three unit tests cover the name detection, the fit and the mask.
- The resolution belongs to the user. Loading an image into img2img (browse,
  drop, paste), dropping a whole image for a metadata import, and the NovelAI
  import modal's Settings pass no longer write width or height. Dropping an
  image onto the Dimensions section itself still does, because that is the
  user asking for exactly that. Inpainting still sizes the canvas to the
  image, because the mask has to match it pixel for pixel.
- Switching backends no longer recalculates the dimensions. The store snaps
  them to the 64 grid when a NovelAI model is chosen (1024 stays 1024), and
  the aspect readout and side length re-read whatever the dimensions are.
- Both backends fit the source to the requested size (NovelAI in the client,
  ComfyUI through the ImageScale node), so a 4:3 image generated at 3:2 is
  stretched a little rather than the resolution moving. Pick the matching
  preset first when that matters.

**Testing required: yes.** 1 and 3 are the ones that returned 500.

| # | Step | Expected |
|---|------|----------|
| 1 | NAI mode, 1024x1024, img2img tab. Browse a PNG of any size, strength 0.7, generate | An image comes back, no 500. The log carries `NovelAI image: resolved upload 'img2img_input.png' into a 1024x1024 PNG` |
| 2 | Same, but a 1920x1080 JPEG | Width and height never moved off 1024 when the image loaded, and the generation still returns at 1024x1024 |
| 3 | NAI mode, inpainting tab. Load an image, paint a mask, generate | The canvas takes the image's size (expected: the mask must match). The masked area is repainted. The log shows both the `image` and the `mask` resolved |
| 4 | NAI mode, 1024x1024. Drop a NovelAI PNG onto the page for a whole metadata import | Prompt, sampler and model apply. Width and height stay 1024x1024 |
| 5 | Same file through the NovelAI import modal with Settings ticked | Model and sampler apply. Dimensions unchanged |
| 6 | Drag an image onto the Dimensions section specifically | Width and height take the image's size. This is the one deliberate exception |
| 7 | ComfyUI backend, 1024x1024. Browse a 1024x1536 image into img2img | Ratio reads 2 : 3, dimensions stay 1024x1024, generation returns 1024x1024 |
| 8 | ComfyUI backend at 21:9, then switch to a NovelAI model | Dimensions only snap to the 64 grid, ratio reads 16 : 9, nothing recalculates |
| 9 | Enhance and Variations on a NovelAI result | Still work (they already converted in the browser) |
| 10 | NAI mode, img2img. Stop ComfyUI, then generate | A clear app error naming the upload that could not be loaded, no Anlas spent |

**Do not skip:** 1, 3, 4.

### 2026-09-05 - Imported images set the aspect ratio to their pixel size, and NovelAI mode only offers NovelAI's shapes

**Requested by:** the user: "when importing an image from i2i it sets the
aspect ratio as the resolution instead of the aspect ratio", then "strengthen
this in NAI mode to only adhere to aspect ratios NAI can do".

**What was wrong.** Loading an image into img2img handed its raw pixel size to
the aspect ratio controls as the suggested ratio, and the controls copied it
straight into the two inputs, so a 1024x1536 source read "1024 : 1536" instead
of "2 : 3". The width/height sync does reduce ratios, but the suggestion runs
after it in the same flush and overwrote the result.

**What changed.**

- The suggested ratio now goes through the same inference the width/height
  sync uses, so it is reduced before it reaches the inputs.
- On local backends the inference gained a nearest-preset pass with a small
  tolerance (0.04 in log space, well under half the gap between 4:3 and 3:2),
  because imported images sit on the pixel grid rather than an exact ratio.
  1216x832 reads as 3:2 rather than 19:13; a ratio genuinely between two
  presets still falls back to the reduced fraction.
- In NovelAI mode the aspect ratio controls only ever show a shape novelai.net
  itself offers: 1:1, 3:2, 16:9, 2:3, 9:16 (its Square, Landscape, Wallpaper
  Landscape, Portrait and Wallpaper Portrait presets). The preset row shrinks
  to those five, an imported image or restored dimensions snap to the nearest
  of them, a typed ratio snaps when the field is committed (not per keystroke,
  so "16" can pass through "1"), and switching a local model over to NovelAI
  moves a 4:3 or 21:9 onto the nearest NovelAI shape. The list and the
  nearest-shape helper live in `novelaiModels.ts`.
- An import snaps only the displayed ratio. The dimensions are not touched
  at all (see the entry above this one): the source is fitted to the
  requested size when the request is built. Applying a preset or side length
  afterwards recalculates as normal, because that is the user's own action.

**Testing required: yes.** 1 and 3 are the ones that were broken.

| # | Step | Expected |
|---|------|----------|
| 1 | Any backend. Drop, paste or browse a 1024x1536 image into the img2img input | Aspect ratio inputs read 2 : 3, not 1024 : 1536. A 1920x1080 image reads 16 : 9 |
| 2 | ComfyUI backend. Load a 1216x832 image | Reads 3 : 2. A 1400x1000 image reads 7 : 5 (no preset within tolerance) |
| 3 | NAI mode. Load a 1152x896 image (a 4:3 shape) | Reads 3 : 2. The dimensions stay exactly where they were before the import. Applying the 3:2 preset afterwards gives 1216x832 at side 1024 |
| 4 | NAI mode. Look at the preset row | Five buttons: 1:1, 3:2, 16:9, 2:3, 9:16. No 4:3, 21:9 or 3:4 |
| 5 | NAI mode. Type 4 into the width field and 3 into the height field, then tab out | On leaving the field the ratio snaps to 3 : 2 and the dimensions follow. While typing, "1" then "16" in the width field does not snap underneath the cursor |
| 6 | ComfyUI backend, pick 21:9, then switch to a NovelAI model | Ratio reads 16 : 9. The dimensions only snap to the 64 grid (the store's NovelAI snap), they are not recalculated to the new ratio |
| 7 | NAI mode, Opus account, side 1024, 28 steps | All five presets carry the green border and the generate button quotes ~0 Anlas |
| 8 | Switch back to a local model | All eight presets return |

**Do not skip:** 1, 3, 5.

### 2026-08-26 - V5 battery costs, 22 seats, free placement, Text: blocks

**Requested by:** the user: "V5 do the costs calculated after opus allowance
is used up, update the character cap, check for V5 curated inpaint, and do the
Text: block support", then mid-way: "also for positioning characters, use a
more free place anywhere system, where you can click and drag each character
as a numbered circle to be placed anywhere on the image, use the selected
aspect ratio as the black image to place the circles on".

**Costs after the battery runs dry.** V5 is not under the unconditional Opus
discount; it draws from the timed generation allowance, so an empty battery
means real Anlas. `OpusAllowance` gained `isEmpty` in Rust, the store exposes
`opusAllowanceEmpty`, and the three cost surfaces (generate button, Enhance
modal, aspect-preset free tags) pass `opusExhausted` into `novelAiOpusCovers()`
when a V5 model is selected. V4/V4.5 badges are untouched. See section 2.8.

**Character cap is per model.** The global `NOVELAI_MAX_CHARACTERS` (6) is
gone; `novelAiMaxCharacters(checkpoint)` returns 22 on V5 and 6 before it, and
it gates the Add button, the enhance character merge and metadata import.
`payload.rs` truncates to the same cap so a stale UI state cannot send more
than the model seats. See section 2.6.

**V5 Curated inpaint borrows V4.5 Curated's.** Confirmed upstream: V5
Curated's inpainting model is still training and NovelAI substitutes V4.5
Curated's meanwhile. Both model tables now do the same, with a revert comment
for when `nai-diffusion-5-curated-inpainting` ships. See section 2.6.

**Text: blocks.** Quoted prompt text on V5 is appended as a trailing `Text:`
block by `payload::with_text_blocks`; a manual `Text:` line disables it,
multiple pieces are separated by an empty line, and the block lands after the
transparency tag so it stays last. Covered by 8 new Rust tests. See section 4.
The Enhance-for-V5 skill prompt was deliberately not taught the syntax:
`naiSkill.ts` caches per `SKILL_VERSION`, and a bump would invalidate every
user's cached skill for a teaching the model does not need.

**Free placement.** The 5x5 grid picker is replaced by a black canvas at the
selected aspect ratio where each enabled character is a numbered draggable
circle. The store is only written on pointer release (settings persist on
every store write), arrow keys nudge in 5% steps for keyboard access, and old
grid positions load unchanged because the grid's cell centres live in the same
0..1 space. New `drag_hint` locale key in all 12 locales; `position_cell`
removed.

**Follow-up fix, same day: V5 needs `params_version: 4`.** First hand-test
report: "character is staying in the same spot even after I moved it
drastically", on plain text-to-image with the character prompt filled and the
circle persisting, so the payload was reaching the API intact and being
ignored. The whole local path (drag commit, store, `toParams`, serde,
`payload::build`) checked out; the difference against a working reference
implementation (ComfyUI_RS_NAI_API_Request) was a single field: V5 endpoints
expect `parameters.params_version: 4`, and a version-3 request is accepted but
its free-placement centres are silently discarded. `params_version` is now a
per-model capability in `models.rs` (4 on V5, 3 before it) instead of a
hardcoded 3 in `payload.rs`. Covered by two new tests
(`v5_speaks_params_version_4`, `params_version_follows_the_model`).

**Second follow-up, same day: prompt-block flag alignment + wire logging.**
The `params_version` fix alone did not resolve the hand-tested symptom (the
character stayed centred; whether that test ran a rebuilt binary is unknown).
A deeper diff against the V5-updated reference implementations
(ComfyUI_RS_NAI_API_Request commit 2e6aa16, caru-ini/novelai-sdk commit
ce2d549, both 2026-08-21) surfaced two structural gaps in our prompt blocks:
`legacy_uc` must live inside `v4_prompt` itself (the references added it there
in their V5 commits), and `v4_negative_prompt` pins `use_coords: false` /
`use_order: false` explicitly rather than omitting them. Both are now sent
(test `prompt_blocks_carry_the_reference_flag_set`). Because placement is
decided entirely server-side, `mod.rs` also gained `log_character_summary`,
which logs one line per character-carrying request off the body actually sent
(model, `params_version`, both `use_coords` flags, `use_order`, every centre;
never prompt text or tokens) so the wire content is provable via the log
export instead of inferred.

**Resolution: upstream model behaviour, not a client bug.** With the request
provably correct on the wire (`params_version=4`, both `use_coords` flags
true, centres intact, confirmed via the new log line), positioning was still
ignored with a **single** character - but works with **two or more** through
the identical payload path. Hand-testing showed the single-character case is
centred on NovelAI's own site as well: V5's composition prior overrides the
placement signal when there is only one subject, and only multi-character
requests get their coordinates honoured. Nothing left to change locally; the
`params_version` and flag-alignment fixes stay because they match the V5
references and the official OpenAPI schema regardless. If NovelAI later fixes
single-character adherence upstream, no client change should be needed. The
flat `characterPrompts` array stays too - positioning demonstrably works with
it present, so the earlier suspicion against it is dead.

#### Manual test checklist

The Rust half is covered by unit tests (`models.rs`, `payload.rs`; 397 pass).
Steps 1 to 5 and 8 to 12 spend nothing; 6 and 7 are paid generations.

| # | Step | Expected |
|---|------|----------|
| 1 | Opus account with battery charge, V5 model, 1MP at 28 steps or fewer | Generate button shows the free Opus badge |
| 2 | Same once the battery is empty | Real Anlas estimate on the button; the aspect-ratio presets drop their free tags |
| 3 | Battery still empty, switch to V4.5 | Free badge returns (V4.5 keeps the unconditional discount) |
| 4 | V5 selected, add characters | Add button works up to 22, then disables; the limit note says 22 |
| 5 | Switch to V4.5 with more than 6 characters in the list | Add disables at 6; a generation sends only the first 6 |
| 6 | V5 Curated, inpaint an image | The request succeeds and respects the mask (V4.5 Curated inpainting under the hood) |
| 7 | V5 prompt containing `a sign saying "hello"` | The image renders the word; the quoted text became a trailing Text: block server-side |
| 8 | Prompt already carrying a manual `Text:` line plus quotes | No second block is appended |
| 9 | Set Position to Custom with characters present, press Edit positions | Modal opens with a black canvas at the selected aspect ratio, one numbered circle per enabled character |
| 10 | Drag a circle, release, change the aspect ratio | Circle stays where dropped (position persists); the canvas reshapes to the new ratio |
| 11 | Tab to a circle, press the arrow keys | It nudges in 5% steps |
| 12 | Load a generation saved under the old grid picker | Its character positions appear at the same spots on the canvas |
| 13 | Drag two circles on top of each other | Both turn red and the overlap warning appears |

**Do not skip:** 2, 4, 9, 10. Those cover the battery flip, the new cap, and
the canvas working at all.

### 2026-08-26 - Reference images for the V5 prompt enhance

**Requested by:** the user: "with the NAI prompt enhance feature, allow users
to upload images to act as references to aid in the prompt creation", then, on
what that is for: "imagine if it's like I sent Grok that skill for enhancing my
prompt + an image so it can VLM what I am referencing like say I want a
character's particular outfit but am not so well versed in wording it, I can
send an image of it and tell NAI enhance 'please put this outfit on the
character in the prompt that you are going to make (or editing)'". And on where
it lives: "make sure this is all done inside the novelai prompt enhance modal".

**What changed.** The Enhance for V5 modal's input stage now takes up to four
reference images alongside the text. They are sent to the configured LLM with
the rewrite request, so a user who can see the garment but cannot name it can
show it instead. The wording is the model's job; the picture is the user's
input.

Three ways in, because the images come from three places in practice: a file
picker, paste from the clipboard, and the existing gallery picker. Each
attached image gets an index badge and an optional free-text label.

**Why free-text labels and not a role dropdown.** The first design had a fixed
role vocabulary (character / style / background / pose). It was dropped before
it shipped: the user's own example is an outfit, which that vocabulary has no
word for, so the control would have fought the first thing anyone tried. A
blank label the user fills in costs nothing and covers every case; leaving it
blank is fine, since position alone identifies an image.

**How the model is told which image is which.** The images go on the wire as a
plain ordered list with no captions, because neither provider format has a
per-image caption field worth relying on. Instead the user turn opens with a
manifest line: "2 reference images attached, in this order: image 1 (outfit),
image 2." The order is the contract, and the label, when present, rides in the
parentheses.

**The system prompt had to change, not just gain a block.** The V5 rewrite
prompt previously stated flatly that the model cannot see the image being
worked on, and that every element of its output must trace back to something
the user wrote. Both sentences are false the moment a reference is attached,
and a self-contradicting system prompt is worse than a silent one.
`sourceFidelity()` now takes a `hasReferences` flag and rewrites both clauses:
the trace-back rule grows a second permitted source (something visible in a
reference image), and the reference block itself says the images are references
to describe, not pictures to reproduce, that the answer must never mention them,
and that a model which cannot see them should say so in the `NOTE:` line rather
than guess.

**Transport.** The browser downscales each image to roughly 1024px and hands
over base64; Rust downscales again to its own pixel budget in
`prompt_assistant/vision.rs` before encoding JPEG. The double pass is
deliberate: it keeps four full-size images off the IPC channel, and the Rust
side still owns the final budget regardless of what a caller sends.

The base64 route is new. The pre-existing vision path took a ComfyUI *input
filename* and fetched the bytes back through a running ComfyUI server, which is
exactly the thing a NovelAI-only user does not have. `collect_images()` now
accepts both, filename first when both are present, capped at
`MAX_VISION_IMAGES` (4) in total.

**An image on its own is a request.** The Enhance button used to require typed
text, a guard written before references existed. Attaching a picture and typing
nothing now submits, and `naiPrompt.ts` supplies the missing verb: the
instruction becomes "Do this." The surrounding turn already tells the model the
images are its input, so that one word is the whole gap. The fallback lives in
the prompt builder rather than as a pre-filled textarea, because a placeholder
the user has to delete is worse than one they can ignore, and only that layer
knows whether any images were attached. An entirely empty turn, no text and no
images, is still refused.

**One deliberate omission.** The skill-authoring call (`ensureNaiSkill`) runs
without images on purpose. Its result is cached per backend and variant, so
letting one user's reference images influence it would poison the cache for
every later rewrite.

**Where nothing changed.** The review gate is untouched. Results still stage in
`naiEnhance` as a per-field diff with checkboxes, and nothing reaches the
generation store until Apply. References are cleared on open, dismiss and
apply, so they never leak into the next rewrite.

#### Manual test checklist

The LLM half cannot be asserted automatically and the vision encode has no
NovelAI dependency, so the Rust side is covered by unit tests
(`vision.rs`, 8 tests) and the rest is hand-tested.

| # | Step | Expected |
|---|------|----------|
| 1 | Select a V5 checkpoint, press Enhance for V5 | The input stage shows a References strip reading 0/4 |
| 2 | Press Upload, choose two images | Two thumbnails, badged 1 and 2, counter reads 2/4 |
| 3 | Copy an image to the clipboard, press Paste | A third thumbnail appears. With no image on the clipboard, a toast says so and nothing is added |
| 4 | Press Gallery, select images | The picker allows at most the remaining slots; picked images attach in order |
| 5 | Attach a fourth image | All three add buttons disable at 4/4 |
| 6 | Press the x on image 2 | It is removed and the remaining badges renumber 1, 2, 3 |
| 7 | Type "outfit" in image 1's label, run the enhance | The rewrite describes the garment in that image. The output never mentions images, photos or references |
| 8 | Run with no label | Same behaviour; the manifest identifies images by position only |
| 9 | Run with a text-only model configured | Either a normal rewrite that ignores the images, or a `NOTE:` line saying it cannot see them. Never an invented description |
| 10 | Attach one image, type nothing, press Enhance | It submits. The rewrite describes the image, as though "do this" had been typed |
| 11 | Empty text box, no images | The Enhance button stays disabled |
| 12 | Attach references, then press Apply or dismiss | Reopening the modal shows 0/4 |
| 13 | Repeat steps 1 to 7 in browser mode | Identical behaviour; the images travel as base64 over REST, not through ComfyUI |
| 14 | Run once with no ComfyUI process running at all | The rewrite still sees the references |

### 2026-08-25 - Three things wrong with an upscale

**Reported by:** the user, in one line: "anlas cost wasn't just 1, second, it
still shows the old resolution in metadata after upscaling, thirdly, any image
that is enhanced or upscaled should be the new image shown in the lightbox not
the old image."

Three separate bugs that happen to share a button. Taken in order.

#### 1. The price was invented

We quoted a flat 1 Anlas for any upscale, with a free pass for Opus under
640x640. Both numbers were guesses dressed up as facts. NovelAI publishes no
cost or quote endpoint, so the only honest source is the pricing module its own
web client ships, and reading it says:

- The price is a step function of the **input** area, not a constant:
  1,048,576 px or under costs 1, up to 1,747,627 costs 2, up to 2,446,678 costs
  3, up to 3,145,728 costs 4.
- The **scale factor is not an input to the price**. Their function takes it as
  an argument and never reads it.
- There is **no Opus allowance** on the upscaler. The free-generation rule does
  not extend to it, so our 640x640 exemption was quoting 0 for something that
  charges.
- Above 3,145,728 px the function returns an error code, not a price, because
  above that there is no upscale to price either.

That last point exposed a second stale number. Our input ceiling was 1 MP, in
both `novelaiEnhance.ts` and `novelai/mod.rs`, described in the comments as
"documented as images up to 1024x1024". The real ceiling is 3,145,728 px, three
times that, so images NovelAI would happily have upscaled were being refused
before the request. Both copies now carry the real number, and it is the same
number the price table ends on, which is not a coincidence: an image they will
not quote is an image they will not take.

**A caveat worth recording.** Under NovelAI's own table, anything at or under 1
megapixel still costs exactly 1, so this fix does not by itself explain a
higher-than-1 charge on a small source. If that is what happened, the missing
detail is the source resolution and the balance either side of the click.

**On the locale strings.** Twelve subtitles said the upscale "usually costs 1
Anlas". They now say the price depends on the image's current size and leave the
number to the badge, which is computed and therefore cannot go stale the way a
sentence can.

#### 2. The metadata reported the size going in

The metadata panel showed the pre-upscale resolution against the post-upscale
image. Root cause is one line in `buildPngMetadata`: `size` is
`${params.width}x${params.height}`, the *request* size. For every other request
that is also the output size. For a standalone upscale it is not, because the
API is told the source's dimensions -- that is what it scales from -- and returns
something four times larger. Nothing downstream corrected it, because nothing
downstream knew: `run_upscale` never learns the output size, and no event
payload carried dimensions at all.

So the fix is to carry them. `process_output_image` now reads the real size off
the frame it is already parsing: the raw-pixel tags (3, 4, 5) have it in their
header, and the passthrough PNG tags get it from the IHDR via a new
`png_dimensions`, which is a fixed-offset read once the signature checks out and
decodes nothing. `stamp_dimensions` puts it on the event payload, and it is
`Option` all the way through, so a frame that does not say produces no field
rather than a wrong one.

The override is deliberately scoped to `params.novelai?.action === "upscale"`.
`size` is also what "Use these settings" reads back into the generation panel,
and for a ComfyUI run with `upscale_enabled` the request size is exactly what
should be reloaded. Widening the override to every upscale would have fixed the
panel and broken remix.

`websocket.rs` had no test module before this; it has one now, covering the
IHDR read and the four ways it should decline to answer.

#### 3. The lightbox kept showing the source

Enhance, Variations and Upscale all dismissed the modal and left the lightbox on
the image they were started from. The result landed in the gallery behind it.

Fixed the way `markVariationBatch` already works, because it is the same shape of
problem: the click is the only moment that knows both that the lightbox was open
and which run belongs to it, so it marks the prompt id and the delivery side
reads the mark. `takeLightboxFollow` consumes rather than reads, so a redelivery
(a recovery pass, a reconnect) cannot yank the lightbox a second time. Marked
only when the lightbox is already open, so an enhance started from a gallery card
does not force one open.

**Testing needed:** yes, and several steps spend Anlas.

| # | Step | Expected |
|---|------|----------|
| 1 | Open Upscale on a 512x512 image | Badge quotes ~1 Anlas |
| 2 | Open Upscale on a 1216x1216 image (1.48 MP) | Badge quotes ~2, not 1 |
| 3 | Open Upscale on a 1536x1536 image (2.36 MP) | Badge quotes ~3, and the button is enabled (it used to be blocked) |
| 4 | Open Upscale on a 2048x2048 image (4.2 MP) | Blocked, with the "use Enhance instead" message |
| 5 | Run step 1 and watch the Anlas balance | Drops by what the badge said |
| 6 | Open the result's metadata panel | Size reads 2048x2048, not 512x512 |
| 7 | On that result, "Use these settings" | Loads a sane generation size, not the upscaled one |
| 8 | Generate with ComfyUI upscale_enabled, then "Use these settings" | Still loads the request size, unchanged by any of this |
| 9 | Upscale from the lightbox | Lightbox switches to the new image when it lands |
| 10 | Enhance from the lightbox | Same |
| 11 | Variations from the lightbox | Switches to the 2x2 grid of the new set |
| 12 | Enhance from a gallery card, lightbox closed | No lightbox opens |
| 13 | Check metadata on a normal generation | Size unchanged, still the request size |
| 14 | Check an Opus account's upscale quote | Quotes the tier price, not 0 |

**Do not skip:** 2, 4, 6, 8, 9, 12. Those are the four-step price, the new
ceiling, the reported metadata bug, the remix path the fix had to not break, the
reported lightbox bug, and the case where the lightbox should stay shut.

### 2026-08-25 - Upscale was talking to the wrong host

**Reported by:** the user: "when doing upscales it says 'Generation failed: API
error (400): Validation error: model doesn't exist'".

**Root cause.** `/ai/upscale` was being posted to `image.novelai.net`. The
standalone upscaler is one of the few endpoints that never moved off the old
`api.novelai.net` host. The image host answers a *different* route at that same
path, one that validates against the generation schema, so it rejected the
documented upscale body for missing a `model` field. That is why the error names
a field an upscale request has never carried: "model doesn't exist" meant the
field was absent, not that a model name was wrong. Nothing in our request was
malformed and nothing in the routing was broken.

**Why it survived review.** The wrong host looks right from the outside.
`image.novelai.net` returns **401** for `/ai/upscale` and **404** for a made-up
path, so the endpoint appears to exist there and a failure reads as an auth or
payload problem rather than as a host problem. The only way to tell them apart
was to check what working clients do: SillyTavern, `novelai-python` and
NekoAI-JS all send generation to the image host and upscale to the API host,
with the same four fields we send and no `model` among them.

**The fix.** A second constant, `API_BASE`, used by `upscale()` alone.
Everything else stays on `IMAGE_BASE`, the subscription record included: that
one genuinely does have to be on the image host, since `api.novelai.net`
answers it with 400 "Please refresh NovelAI.net. If using a third-party tool,
update to the image URL." The two hosts are now documented together at the top
of `client.rs` so the next endpoint added lands on the right one.

**No test was added.** The change is a URL constant with no seam to assert
against: the crate has no HTTP mock harness, and a test that checks the string
would only restate the line it is testing. `upscale_input()`, which is the part
with logic, is already covered. This one is caught by step 1 below.

**Testing needed:** yes, and step 1 spends about 1 Anlas.

| # | Step | Expected |
|---|------|----------|
| 1 | Upscale a 1024x1024 image from the lightbox | Returns a 4x image, no 400 |
| 2 | Upscale the default 832x1216 portrait | Works: the limit is total pixels, not per side |
| 3 | Upscale something over 1 megapixel | Blocked before the request, with the "use Enhance instead" message |
| 4 | Check the Anlas readout before and after step 1 | Drops by the upscale cost, not by a generation's |
| 5 | Run a normal generation, Enhance, Variations and a Director tool | All still work, i.e. nothing else moved hosts |
| 6 | Watch the progress bar during step 1 | One 0/1 tick, then the image, then the run ends |
| 7 | Cancel an upscale mid-flight | Queue clears, no image delivered |

**Do not skip:** 1, 2, 5. Those cover the bug itself, the size rule the fix does
not change, and the four endpoints that had to stay on the image host.

### 2026-08-25 - Ctrl+Enter belongs to whatever is on top

**Reported by:** the user: "when pressing CTRL + Enter to confirm an enhance
prompt, it also gens an image in the background, when the enhance modal is open,
CTRL + Enter only confirms the enhance prompt".

**The bug.** `GenerateButton` listens for Ctrl+Enter on the *window*, so it
heard the press through any modal. Confirming a prompt rewrite therefore also
queued a full generation behind the modal, which on a NovelAI model is real
Anlas spent on a press that was never meant for the panel.

**Why the obvious fixes do not work.** The modal's `preventDefault()` does not
stop a second listener on the same target, and `stopPropagation()` cannot help
either when both listeners are on the window: which one runs first is decided by
mount order, and the modals mount after the generate button. So the guard has to
live in `GenerateButton`, and it is two guards, because they cover different
cases:

- `e.defaultPrevented` catches a handler nearer the target that already claimed
  the press (an input's own `onkeydown` runs at the target phase, before the
  window bubble handler).
- `document.querySelector("[data-modal-open]")` catches a modal whose handler is
  on the window too.

`data-modal-open` is an opt-in marker on the overlay of a modal that owns the
keyboard while it is up, so a future modal joins by adding one attribute and
nothing has to import a growing list of stores. It only exists in the DOM while
the modal is rendered, so there is nothing to clean up on close.

**Second bug, found on the way.** `NaiImageEnhanceModal` and
`DirectorToolsModal` bound Ctrl+Enter to individual fields (a mood input, a
prompt box, a magnitude slider), so it confirmed from those three places and
generated in the background from everywhere else in the modal. Both now handle
it in the window listener they already had for Escape, gated on `isOpen`, which
makes it work wherever focus sits. `run()` was already responsible for deciding
whether there is anything to run, so no new guard was needed. The prompt-rewrite
modal moved the same way, with one extra condition: only at the `input` stage,
since a Ctrl+Enter at the review stage would buy a second rewrite.

**Testing needed:** yes, and step 2 is the one that used to cost Anlas.

| # | Step | Expected |
|---|------|----------|
| 1 | Ctrl+Enter with no modal open | Generates, exactly as before |
| 2 | Open the prompt Enhance modal, type, Ctrl+Enter | Rewrite runs, and nothing is queued behind it |
| 3 | Watch the queue count and Anlas balance through step 2 | Neither moves until the rewrite is accepted |
| 4 | In that modal, click a variant button, then Ctrl+Enter | Still confirms, i.e. it no longer needs focus in the textarea |
| 5 | At the review stage, press Ctrl+Enter | Nothing happens, no second rewrite, no generation |
| 6 | Open Image Enhance, Ctrl+Enter with focus anywhere in it | Runs the open tab once, no background generation |
| 7 | Same in Director Tools | Runs the selected tool once, no background generation |
| 8 | Escape from each of the three modals | Still closes |
| 9 | Close a modal, then Ctrl+Enter | Generates again |

**Do not skip:** 2, 3, 5, 9. Those cover the reported bug, the charge it caused,
the review-stage case the fix introduced, and the shortcut still working once
the modal is gone.

### 2026-08-25 - Three buttons everywhere, and the icon question

**Requested by:** the user: "adjust it so enhance, variations and upscale have
their own buttons instead of all being under enhance for the lightbox and in
gallery using the exact icons from the NAI site".

**What changed.** The gallery card hover bar gained the three NovelAI actions it
never had: Upscale, Variations, Enhance, each its own button opening the modal
on its own tab, sitting with the other NovelAI-yellow buttons after Director
Tools. The lightbox bar, the variations grid tiles and the gallery context menu
already had all three from the previous two entries, so those only picked up the
new icons. All three surfaces now draw the same set: upscale as a frame growing
outward, variations as one image copied into a stack, enhance as a wand throwing
sparkles. `naiImageEnhanceAvailable()` guards the gallery trio, so the bar is
unchanged on a ComfyUI model.

**One modal, three doors, on purpose.** Each button still opens the same
`NaiImageEnhanceModal` on its own tab rather than three separate modals. The
modal's expensive part is decoding the source to learn its true pixel size, and
all three actions need exactly that one decode; splitting them would run it
three times to show three near-identical forms. What the user was actually
missing is the entry points, and those are now separate everywhere.

**On "the exact icons from the NAI site":** these are not them. NovelAI's image
app is behind a login and ships its icons inside a JS bundle, so there is
nothing to fetch and drawing "exact" paths from memory would be a guess dressed
up as a copy. Their artwork is also theirs. What is here is an equivalent set
drawn to read the same way at 14px. Dropping real `.svg` files into the repo and
pointing these three buttons at them is a small change if that is wanted.

**Still routed to Enhance:** the Refine button on the generate page preview
(`PreviewImage.svelte`), which always opens the Enhance tab. Out of scope here
(the ask named the lightbox and the gallery) and left alone deliberately, since
that button is the one-click path and a three-way split there costs a click on
every refine.

**Testing needed:** no Anlas, this is entry points only.

| # | Step | Expected |
|---|------|----------|
| 1 | Open the Gallery on a ComfyUI model | No Upscale/Variations/Enhance buttons in the card hover bar |
| 2 | Switch to a NovelAI model with a key set, hover a gallery card | Three yellow NovelAI buttons after DT, tooltips naming each |
| 3 | Click each of the three from a gallery card | Modal opens on the matching tab with that card as the source |
| 4 | Hover a video in the gallery | None of the three appear (video guard) |
| 5 | Compare the icons in the gallery bar, the lightbox bar and a grid tile | Same three glyphs, same order, sized to their bar |
| 6 | Right-click a gallery card | Context menu still lists all three |
| 7 | Narrow the window until the card bar wraps | Buttons wrap, nothing clipped or overlapping |
| 8 | Switch UI language | All three tooltips are translated |

**Do not skip:** 1, 3, 4. Those cover the availability guard, the tab routing
and the video case. **Low-risk, skip if short on time:** 7, 8.

### 2026-08-25 - The variations grid

**Requested by:** the user: "for variations, instead of showing the last
generated image, show all 4 images in the lightbox as a 2x2 grid of images and
each image on hover has it's own 'enhance' 'send to img2img' etc buttons each
with it's own generation time, treat it as if it's 4 separate lightboxes".

**What changed.** A variations run now opens the lightbox as a 2x2 grid of the
whole run instead of whichever image happened to land last. Each tile selects on
click (the metadata panel beside the grid follows the highlight), carries its
own hover bar (expand, upscale, variations, enhance, img2img, inpaint, reuse
seed, save, copy, delete) and its own timing badge. A toggle beside the close
button switches between the grid and a single image, and the arrow keys move the
highlight inside the run rather than paging out of it.

**How a batch is recognised.** By the time the images land, a variations run
looks like any other batch: same prompt id, same count. So
`NaiImageEnhanceModal` marks its own run through
`gallery.markVariationBatch(promptId)` at submit time, which is the last point
that still knows what was asked for. The mark is session state, capped at the
last 32 runs, and never persisted: a batch reopened after a restart is a plain
set of gallery images again, which is all it looks like from the gallery
anyway. Deliberately scoped to variations, so an ordinary four-image generate is
untouched.

**On "each with it's own generation time":** there is only one. NovelAI takes
`n_samples` in a single request and returns the whole run in one ZIP, and
`finalizeOutputImages()` stamps that one duration onto every image in the batch.
The four badges therefore show the same number. It is the real measurement,
shown per tile rather than four invented ones.

**Deleting a tile** goes through `deleteBatchTile()`, not `gallery.deleteImage()`
directly: the latter closes the lightbox when the deleted image is the selected
one, which would take the other three tiles down with it. The selection moves to
a survivor first.

**Testing needed:** yes, step 1 spends Anlas.

| # | Step | Expected |
|---|------|----------|
| 1 | Run Variations at the defaults from the lightbox | Lightbox reopens as a 2x2 grid of all 4 results |
| 2 | Hover each tile | Its own action bar fades in over that tile only |
| 3 | Read the four timing badges | All four show the same run duration (expected, see above) |
| 4 | Click a tile | It gains the indigo ring and the metadata panel switches to it |
| 5 | Press the left/right arrow keys | Highlight cycles within the four, never leaves the run |
| 6 | Click the expand button on a tile | Grid gives way to that one image, full size, zoom and pan working |
| 7 | Click the grid/single toggle beside the close button | Switches back to the grid, and back again |
| 8 | Send one tile to img2img, then inpaint | That tile loads, lightbox closes, others unaffected |
| 9 | Run Enhance, Upscale and Variations from a tile | Modal opens on the right tab with that tile as the source |
| 10 | Delete one tile | Only that tile goes; grid stays open with the rest |
| 11 | Delete tiles down to the last one | Lightbox closes when nothing is left |
| 12 | Open a normal (non-variations) 4-image generate | Single image as before, no grid, no toggle |
| 13 | Reopen a past variations image from the gallery after a restart | Single image, no grid (the mark is session-only) |
| 14 | Save as, and copy to clipboard, from a tile | Acts on that tile, not on the selected one |
| 15 | Switch UI language | Toggle and tile tooltips are translated |

**Do not skip:** 1, 3, 5, 10, 12. Those cover the grid appearing at all, the
honest shared duration, the arrows staying inside the run, the delete that used
to close everything, and the scoping that keeps ordinary batches unchanged.
**Low-risk, skip if short on time:** 14, 15.

### 2026-08-25 - Upscale, Variations and a 1.5x enhance step

**Requested by:** the user: "there needs to be a 1.5x option for enhance too,
not just 1x", then "add a 'just upscale' button that typically only costs 1
anlas as well as a variations button that costs ~48 anlas you should be able to
grab costs from API".

**What changed.** The Enhance modal became a three-tab modal. Enhance gained a
fixed 1.5x button between 1x and Max. Upscale runs NovelAI's standalone 4x
upscaler, which is a real endpoint (`/ai/upscale`) and the one piece of new
Rust here: `NovelAiClient::upscale()`, plus `is_upscale_request()` /
`run_upscale()` routing inside `novelai_generate` rather than a command of its
own. Variations sends a batch of low-strength img2img runs at the source size
with a fresh random seed. Lightbox buttons and gallery context menu entries
open the modal directly on the right tab. Section 2.13 has the reasoning and
the pricing provenance.

**On "grab costs from API":** there is no such API. NovelAI exposes no cost or
quote endpoint, so 1 Anlas for an upscale is an observed constant and the ~48
for a set of variations is the local formula at 4 samples and strength 0.4.
Step 4 below is what actually verifies either figure.

**Testing needed:** yes. Steps 4 onward spend Anlas.

| # | Step | Expected |
|---|------|----------|
| 1 | Open a gallery image in the lightbox on a ComfyUI model | No Upscale or Variations button |
| 2 | Switch to a NovelAI model with a key set, reopen | Three buttons: Upscale, Variations, Enhance |
| 3 | Click each, and each gallery context menu entry | Modal opens on the matching tab every time |
| 4 | Note the Anlas balance, run one upscale, check it again | Balance drops by about 1, matching the quote |
| 5 | Switch tabs inside the open modal | Price and footer change instantly, no "Reading image..." flash |
| 6 | Upscale a default 832x1216 image | Runs; result is 3328x4864, not snapped to a multiple of 64 |
| 7 | Open Upscale on an image already over 1MP | Amber note names the real WxH, run button disabled, Enhance suggested |
| 8 | Upscale with a prompt typed in the generation panel | Prompt is ignored; the note in the modal says so |
| 9 | Run Variations at the defaults off a default portrait | 4 images, quote reads about 48, all at the source size |
| 10 | Change the count slider to 1, then 8 | Quote scales linearly with the count |
| 11 | Change Variety low then high | Low stays close to the source, high strays; quote follows strength |
| 12 | Run Variations twice without changing anything | Second set differs, i.e. the seed really is re-rolled |
| 13 | Enhance tab, source well under 3MP | 1x, 1.5x and Max all offered, each with its own size and quote |
| 14 | Enhance an image where Max lands under 1.5x | The 1.5x button is hidden, not shown quoting the same size |
| 15 | Cancel a running upscale from the progress bar | Stops; no image lands |
| 16 | Repeat 4, 9 and 13 in browser mode (LAN URL) | Identical behaviour through the `novelai_generate` route |
| 17 | Switch UI language | Tabs, hints, the oversize warning and both cost lines are translated |

**Do not skip:** 4, 6, 7, 9, 12. Those cover the only real charge check, the
unsnapped output size, the area-based input ceiling, the ~48 figure, and the
seed re-roll that stops a repeat click re-buying the same set.
**Low-risk, skip if short on time:** 10, 11, 17.

### 2026-08-25 - Image Enhance from the lightbox

**Requested by:** the user: "add an enhance button to the lightbox, which opens
a modal that lets users choose between 1x and max whatever NAI's actual max is
with an anlas cost, as well as an optional dropdown that shows strength and
noise but otherwise just shows magnitude, with 3 being the default and middle",
then "make it so the original prompt box acts as the prompt box for the enhance
button, including UC and characters".

**What changed.** An Enhance button in the gallery lightbox toolbar, beside
Director Tools, plus a gallery context menu entry, both gated on NovelAI mode
with a key configured. They open `NaiImageEnhanceModal`, which offers 1x or Max
with an Anlas quote per button, a Magnitude control from 1 to 5 (default 3,
typed to two decimals, slider stepping in whole numbers), and an advanced
disclosure with the raw strength and noise sliders. No Rust change: the modal
sends an ordinary `img2img` NovelAI generation at the larger canvas. Section
2.12 has the reasoning.

**Testing needed:** yes. Every step from 4 down spends Anlas, one image each.

| # | Step | Expected |
|---|------|----------|
| 1 | Select a ComfyUI model, open any gallery image in the lightbox | No Enhance button |
| 2 | Switch to a NovelAI model with a key set, reopen the lightbox | Enhance button appears next to Director Tools |
| 3 | Click it | Modal opens, thumbnail shows, both size buttons quote a real WxH and an Anlas figure |
| 4 | Open it on an image already at or above 3MP | Only the 1x button is offered |
| 5 | Type a prompt in the generation panel, then Enhance at 1x | Result follows that prompt; the panel's prompt box is untouched |
| 6 | Add undesired content and a character in the panel, Enhance again | Both are honoured in the result |
| 7 | Enhance at Max | Result arrives at the size the button quoted, at or under 3MP, dimensions multiples of 64 |
| 8 | Type `1.25` into Magnitude | Value sticks at 1.25, the slider sits on 1, the cost updates |
| 9 | Drag the slider | Whole numbers only, the number box follows |
| 10 | Set Magnitude to 1, enhance; then 5, enhance | 1 is nearly the same picture, 5 is a free redraw |
| 11 | Show Advanced | Strength and noise seed from the current magnitude, not from a default |
| 12 | Change strength with advanced open, enhance | The sliders win, the magnitude behind them is ignored |
| 13 | Press Escape, or click the backdrop | Modal closes with nothing sent |
| 14 | Enhance a JXL gallery entry and a fresh session output | Both decode; neither reports "Could not read this image" |
| 15 | Watch the session grid after submitting | Image lands there and in the gallery on its own, no manual refresh |
| 16 | Repeat step 5 in browser mode (LAN URL) | Identical behaviour, and a non-moderator guest cannot reach it |
| 17 | Switch UI language | Every label, hint and the cost line are translated |

**Do not skip:** 3, 5, 7, 8, 14. Those cover the quote, the prompt source, the
3MP ceiling and snapping, the decimal entry, and reading both storage paths.
**Low-risk, skip if short on time:** 9, 13, 17.

### 2026-08-25 - Transparent BG for V5

**Requested by:** the user: "add the transparent bg feature that NAI V5 should
have", then "add a button that functionally does the same thing and not showing
it in prompts either".

**What changed.** A "Transparent BG" checkbox in the NovelAI advanced section,
shown only when the selected model's VAE carries an alpha channel, which today
means the two V5 rows. NovelAI ships this as a prompt tag rather than a request
field, so the backend appends `2.1::transparent background::` while the request
body is built and the user's prompt box is never touched. Section 2.11 has the
reasoning and the three guards around the injection. The free local
post-process is suppressed while the toggle is on, with an amber warning in the
panel and a `log::warn!` on the Rust side, because ComfyUI's `LoadImage` would
flatten the alpha onto black.

**Testing needed:** waived by the user: "no need to verify, it's a tag, will
work right out of the box." The checklist below is kept as a regression
reference for anyone who touches the injection later. Steps 4 to 9 spend
Anlas, one image each.

| # | Step | Expected |
|---|------|----------|
| 1 | Select NovelAI V4.5 or V4, open the NovelAI advanced section | No Transparent BG checkbox |
| 2 | Switch to NovelAI V5 Full | Transparent BG appears under Variety+ |
| 3 | Hover its info tip | Explains that V5's VAE is the first with a real alpha channel |
| 4 | Tick it, generate a simple subject (`1girl, standing`) | Result is a cut-out, and the prompt box still shows exactly what you typed |
| 5 | Open the result in something that shows transparency | Genuinely transparent, not white or black |
| 6 | Untick it, generate again on the same seed | Normal background returns, nothing left behind in the prompt |
| 7 | Type `transparent background` yourself, tick the toggle, generate | Only one copy of the tag is sent, output matches step 4 |
| 8 | Tick Transparent BG and Local post-process together | Amber warning appears in the panel before you generate |
| 9 | Generate with both on | Image arrives untouched with alpha intact, Rust log says the local pass was skipped |
| 10 | Tick it on V5, switch to V4.5 without unticking, generate | Normal background, no Anlas spent on a checkerboard |
| 11 | Reload the app | The toggle's state persisted |
| 12 | Import the saved image's metadata back into the app | Transparent BG comes back ticked (`mooshie_novelai_transparent_background`) |
| 13 | Repeat step 4 in browser mode (LAN URL) | Identical behaviour |
| 14 | Switch UI language | Label, info tip and the local-pass warning are translated |

**Do not skip:** 1, 4, 5, 8, 12. Those cover the capability gate, the happy
path, the actual alpha channel, the post-process conflict and the metadata
round trip. **Low-risk, skip if short on time:** 3, 14.

### 2026-08-24 - Director Tools (PR #618)

**Requested by:** the user: "add in the directors tools to this", then "build all".

**What changed.** NovelAI's `/ai/augment-image` endpoint, wired end to end. Six
tools (Background Removal, Line Art, Sketch, Colorize, Change Emotion,
Declutter) run over an image the user already has, from an app-wide modal
reached from three places: the session output context menu, the live preview
context menu, and the gallery hover actions. Results come back through the same
synthetic `nai-` prompt id and `comfyui:*` events a generation uses, so they
land in the session grid and the gallery without any new plumbing.

Only Colorize and Change Emotion read the `defry` slider and the guidance
prompt; the other four ignore both, so the modal hides them. Change Emotion
additionally requires a mood, which the backend joins to the prompt as
`mood;;prompt`. The mood is a free text box, not a dropdown: NovelAI does not
document which mood strings it accepts.

The entry points are hidden, not disabled, unless the NovelAI backend is
selected and an API key is configured. There is nothing the user can do about
either from an image context menu.

**Testing needed:** yes. Every step below needs a NovelAI key and the NovelAI
backend selected, and a real Anlas balance. The original claim here, that no
Director Tool costs Anlas, was wrong; see the Director Tool pricing note below.

| # | Step | Expected |
|---|------|----------|
| 1 | Select the ComfyUI backend, right-click a session output | No Director Tools entry anywhere |
| 2 | Select NovelAI with no API key set, right-click a session output | Still no Director Tools entry |
| 3 | Set a NovelAI key, right-click a session output | "Director Tools" appears below Inpaint |
| 4 | Click it | Modal opens, source thumbnail on the left, six tools, Background Removal preselected |
| 5 | Run Background Removal | Toast "Director Tool started.", modal closes, result arrives in the session grid and the gallery |
| 6 | Open the modal again, pick Colorize | Guidance textarea and Defry slider appear; no mood field |
| 7 | Drag Defry to 5, run | Request is accepted; the backend clamps anything above 5 |
| 8 | Pick Change Emotion with the mood box empty | Run Tool is disabled |
| 9 | Type `happy`, run | Accepted; result shows the emotion change |
| 10 | Switch from Change Emotion to Sketch | Mood, guidance and Defry all clear and hide |
| 11 | Right-click the live preview after a generation finishes | "Director Tools" is in the menu |
| 12 | Right-click the live preview mid-generation, before the output persists | No Director Tools entry (there are no bytes to send yet) |
| 13 | Gallery, details view, hover a row | A yellow "Director Tools" button sits before Copy |
| 14 | Gallery, grid view, hover a tile | A yellow `DT` button sits before the copy icon |
| 15 | Run a tool on a JXL gallery entry | Works: the loader decodes to PNG before sending |
| 16 | Run a tool with an invalid key | Error box inside the modal, modal stays open, nothing enqueued |
| 17 | Press Ctrl+Enter in the guidance box | Submits |
| 18 | Press Escape, or click the backdrop | Modal closes without sending |
| 19 | Repeat 3-5 in browser mode (LAN URL) | Identical behaviour; the command is allowlisted in `webserver.rs` |
| 20 | Switch UI language | Every label in the modal is translated |

**Do not skip:** 2, 5, 8, 12, 19. Those cover the availability gate, the happy
path, the only required field, the unpersisted-preview case and browser mode.
**Low-risk, skip if short on time:** 17, 18, 20.

### 2026-08-24 - V5 prompt enhance, and compare stays intact in NAI mode (PR #618)

**Requested by:** the user: "now action
docs/superpowers/specs/2026-08-24-novelai-v5-prompt-enhance-design.md
entirely."

**What changed.** A third enhance path, offered only when the selected
checkpoint is a NovelAI Diffusion V5 model. It rewrites the prompt into the V5
format (scene description, tags, character boxes, undesired content) rather
than the tag soup the ComfyUI enhance produces, in one of six languages, and
stages the result in a review modal instead of overwriting anything. Nothing
reaches the generation store until a row is ticked and Apply is pressed.

The button opens an app wide modal with two stages rather than running the
rewrite against the prompt box. Stage one is a blank input box that takes either
a prompt to rewrite or an instruction ("make it a rainy night scene"), with a
"copy existing prompt" button under it for the tidy-up case and the language
select beside that; stage two is the same review diff as before, with every row
ticked by default. The empty-prompt guard on the button does not apply to the V5
path, because the prompt box is no longer its input.

Also in this pass: the compare grid no longer drives generation while a NovelAI
checkpoint is selected. The compare tab is hidden in NAI mode, and before this
change that trapped a user who had compare on, since the multi-cell generate
path kept firing with no visible way to turn it off. `compare.enabled` is left
alone and a `compare.active` getter (`enabled && !generation.isNovelAi`) feeds
the readers that change behaviour, so switching back to a ComfyUI checkpoint
restores the grid untouched.

**Why it needs hand testing.** `naiParse.ts` and `naiLanguage.ts` are pure
string logic with real edge cases, and there is no frontend test framework to
cover them. Adding one is out of scope and contradicts a deliberate repo
decision, so the mitigation is the fixture set below: it makes a regression
reproducible without adding a dependency.

#### Fixtures

Pick a V5 checkpoint, press Enhance for V5, paste each into the modal's input
box, press Enhance again, and check the stated expectation on the review stage. The model response fixtures
under "malformed responses" cannot be typed in directly; they describe what the
LLM may return, and the check is that the app salvages or flags it rather than
breaking.

**Known good responses.** These should parse cleanly, open the modal with no
amber banner, and populate exactly the rows named.

1. `BASE:` plus `UC:` only, no characters. Two rows, the character list empty.
2. `BASE:`, `UC:`, `CHAR 1:`, `CHAR 2:` against an empty character list. Four
   rows, both character rows carrying the "new" chip.
3. `BASE:`, `UC:`, `CHAR 1:` against one existing character. Three rows, the
   character row showing the existing text on the left and no "new" chip.
4. A `NOTE:` line after the fields. Same rows, plus the note in the amber
   banner at the top. A note is not a problem and must not be listed as one.

**Malformed responses, one per validator rule.** Each should still open the
modal, with the named rule in the amber problem list after the single retry
fails to clear it.

5. Empty `BASE:`. Problem names the empty base field.
6. An em dash or an en dash in BASE or UC (not inside a `Text:` block). The
   normalizer rewrites it to a comma; no problem line. A dash that survives
   into a field (for example inside `Text:`) still names the dash.
7. A markdown fence around the answer. The fence is stripped by the parser; if
   one survives into a field, the problem names it.
8. `CHAR 1:` starting with `1girl`. The normalizer rewrites it to `girl`; no
   problem line. A count tag still sitting later in the box is reported.
9. `CHAR 1:` starting with `Character 1`. The normalizer strips the numbered
   label; no problem line if the rest already starts with girl, boy or other.
10. Quality filler (`masterpiece`, `best quality`, `very aesthetic`) in BASE.
    The normalizer drops those tags; no problem line. Filler that cannot be
    pulled out as a comma/span item is still reported.
11. Content after the `Text:` block in BASE. Problem says the Text block must be
    last.
12. Unbalanced `{` or `[` in BASE. Problem names the brackets.
13. An odd number of `::` in a field. This one is repaired silently by the
    normalizer, not reported: check the closing `::` was appended rather than
    looking for a problem line.
14. A chatty preamble before the first label ("Sure, here you go"). Dropped by
    the parser, no problem line.
15. No labels at all, just a bare prompt. Treated as BASE, no problem line.
16. `1.2::rain, as109::` in BASE. The normalizer reorders to
    `1.2::as109, rain::`. No problem line.
17. Preset UC junk (`worst quality`, `lowres`) in UC. The normalizer drops
    those tags; custom motif UC is kept. No problem line.

**Digit suffix artist names.** Prompt:

`artist:as109, artist:92m, artist:k7, 1.4::artist:hito_(nito3), artist:2b_(pixiv)::`

Every token in the weighted span ends in a digit or a digit-bearing
disambiguator. The check: the span survives the rewrite with the names intact
and the weight still attached to the same span, and language detection still
returns English rather than tripping on the digits.

**One prompt per supported language.** Leave the modal's select on Auto and
confirm the review subtitle names the language listed here, then confirm the base prompt comes
back written in it while the tags and the complexity keywords stay English.

| Language | Prompt |
|----------|--------|
| English  | `a girl standing in the rain at night, neon signs` |
| Japanese | `夜の雨の中に立つ少女、ネオンの看板` |
| Chinese  | `雨夜中站立的少女，霓虹灯招牌` |
| German   | `ein Mädchen steht nachts im Regen, über ihr Neonschilder` |
| Spanish  | `una chica con el pelo negro y los ojos verdes bajo la lluvia` |
| Portuguese | `uma menina com cabelo preto e olhos verdes, não sorrindo` |

Japanese and Chinese are settled by script and must be exact. The three Latin
languages are scored on diacritics and stopwords and are genuinely unreliable
on a short prompt; a wrong guess there is a miss, not a bug, and the override
select is the fix. English on a tie is the intended default.

#### Manual checklist

1. Pick a ComfyUI checkpoint. The enhance button reads the normal label, it is
   disabled on an empty prompt box, and it rewrites in place with no modal.
2. Pick a V5 Curated checkpoint. The button reads "Enhance for V5" and stays
   enabled with the prompt box empty. Pressing it opens a modal that spans most
   of the window rather than the bottom panel, on the input stage.
3. On the input stage, the language select lists the four tester languages with
   an asterisk, the Enhance button is disabled until something is typed, and
   Ctrl+Enter in the box runs it.
4. Press "copy existing prompt" with a prompt in the box. The text lands in the
   input. With the prompt box empty, the button is disabled.
5. Pick a V5 Full checkpoint. Same controls, and the review subtitle says V5
   Full rather than V5 Curated. The per-row token bars use the higher budget.
6. With no LLM backend configured, press Enhance for V5. The setup modal opens,
   and finishing setup opens the input stage rather than dropping the action.
7. Run a rewrite. Every row on the review stage arrives ticked, including the
   undesired content row when the rewrite left it empty.
8. Run a rewrite with characters already filled in. Untick every row, press
   Apply. Apply is disabled with nothing ticked, so this cannot be pressed;
   confirm that is what happens.
9. Tick the base row only, Apply. The prompt changes, the undesired content and
   every character box do not.
10. Tick a character row that maps to an existing slot. That slot's prompt
    changes and its position and other fields do not.
11. Tick a character row with the "new" chip. A new slot appears, and at six
    characters no seventh is created and nothing already written is lost.
12. Press Undo V5 rewrite within ten seconds. The prompt, the undesired content
    and every character slot return to what they were, including slots the
    rewrite never touched.
13. Reach the review stage, then switch to a non-V5 checkpoint. The modal closes
    and nothing is applied. Do the same on the input stage: the modal stays open
    and what was typed survives.
14. Press Escape, click the backdrop, and press Cancel on each stage. Each
    closes the modal with nothing applied.
15. Press Enhance, then Cancel while it is still running. The modal stays shut
    when the answer arrives rather than reopening on the review stage.
16. Set the language select to a tester language, reload the app, reopen the
    modal. The select still reads that language.
17. Run a rewrite twice in a row with the same variant. The second is faster,
    because the authored skill note is cached in localStorage rather than
    re-authored.
18. Switch to a NovelAI checkpoint with compare enabled. The compare tab is
    gone, the panel glow is gone, and Generate produces one image rather than
    walking the grid. Switch back to a ComfyUI checkpoint: the grid is still
    there, with the same cells.

**Result:** not yet run. This entry is the checklist, recorded with the change.

### 2026-08-23 - Style and chunk editors are app level modals (PR #618)

**Requested by:** the user: "make the prompt chunk and artist style editors
modals for the whole app not just the bottom panel."

**What changed.** Both editors were already full screen overlays, but they were
mounted inside the Styles tab of the bottom panel, which had two consequences.
They could only be opened from that tab, and on the mobile layout the panel
wrapper carries a CSS transform, which makes it the containing block for any
`position: fixed` descendant, so the overlay was clipped to the panel instead of
the window. Their open state now lives in a small `styleEditors` store and both
editors are mounted once at the App root, outside every transformed wrapper.

**Reachable from the prompt box.** The chunk picker in the prompt toolbar gained
a per chunk edit button and a "+ New chunk" button, so a chunk can be created or
edited without opening the Styles panel. The footer hint now points at the
Styles panel for import and export only, which is what is still exclusive to it.

| # | Step | Expect |
|---|------|--------|
| 1 | Open the bottom panel, Styles tab, Styles list, click Edit on a style | The editor covers the whole window, not just the bottom panel |
| 2 | Close it with the X or Escape | Editor closes, Styles tab is still where you left it |
| 3 | Same tab, Chunks list, click Edit on a chunk | Chunk editor covers the whole window |
| 4 | In the Styles tab click "+ Create" under Styles | A new style is created and its editor opens full screen |
| 5 | In the Styles tab click "+ Create" under Chunks | A new chunk is created and its editor opens full screen |
| 6 | Open the chunk picker from the prompt toolbar, click the pencil on a chunk | The picker closes and the chunk editor opens full screen |
| 7 | Edit that chunk's content, close the editor, reopen the picker | The new content shows in the chunk's preview line |
| 8 | Open the picker and click "+ New chunk" | A chunk named "Chunk N" is created and its editor opens |
| 9 | Close that editor, open the picker | The new chunk is in the list |
| 10 | In the picker, click a chunk name (not the pencil) | The mode picker still opens and stacks above everything |
| 11 | Activate a chunk from the picker, then edit it from the picker | Activation survives the edit, the chunk stays active |
| 12 | Collapse the bottom panel entirely, then use the picker's edit and new buttons | Both still work, the bottom panel is not needed |
| 13 | Check the picker footer text | Reads "Import and export chunks in the Styles panel." |
| 14 | Open a style editor, then press Escape | Closes, no leftover dimmed overlay |

**Result: all 14 pass.** The editors open full screen from both the Styles panel
and the prompt toolbar, and creating or editing a chunk no longer requires the
bottom panel.

### 2026-08-23 - Chunks in the prompt toolbar, NovelAI token bars, no edit/video tabs (PR #618)

**Requested by:** the user: "let's actually move prompt chunks to the prompt box
next to the toggle for uncombining the positive and negative prompt box button,
also hide regional prompting in NAI mode plus max tokens for NAI is 1471, make
it a bar underneath each prompt box (if using more than one, just display the
total of all tokens under each prompt box) also disable the "image edit and
video" tabs from being seen completely in NAI mode since those don't exist."

**Chunks moved to where prompts are written.** The chunk list only existed in
the Styles panel at the bottom of the page, so using one meant leaving the
prompt box. A compact picker now sits in the prompt toolbar next to the
combine/uncombine toggle: it lists every chunk, activates or deactivates on
click (opening the existing mode modal), copies the inline `@[Name]` token, and
shows the active count on the trigger. The Styles panel keeps the full editor
(create, edit, duplicate, import, export, delete); the picker is a short path,
not a replacement.

**Regional prompting is gone in NovelAI mode, not just hidden.** Both regional
strategies are ComfyUI graph rewrites, and NovelAI takes a finished prompt over
HTTP, so neither can apply. `supportsRegionalConditioning` and
`supportsRegionalInpaintChain` now return false for NovelAI, and the toolbar
button and its amber "unsupported" hint are dropped rather than shown disabled.

**A token bar under every NovelAI prompt box.** NovelAI's cap is 1471 tokens, a
single ceiling rather than CLIP's 75-token chunk boundary, so it is drawn as a
bar rather than the chunk counter ComfyUI mode keeps. Every box on a side (main
plus extras) is concatenated into one prompt before it is sent, so each bar
shows the whole side's total, with the same number repeated under each box and
a "total" suffix once more than one box is in use. The bar turns amber at 90
percent and red past the limit. The estimator is the existing CLIP heuristic,
so the reading is approximate.

**Image edit and video tabs are hidden in NovelAI mode.** NovelAI has no edit
or video endpoint, so those two tabs are filtered out of the mode list that all
three tab bars render, rather than shown disabled. Switching to a NovelAI model
while sitting on one of them snaps back to txt2img, so nobody is stranded on a
tab that no longer has a way back.

**Testing required: yes.** All four are user-visible UI changes.

| # | Step | Expected |
|---|------|----------|
| 1 | Start the app fresh (`npm run tauri dev`) on a ComfyUI model | Prompt toolbar shows a Chunks button next to the regional and combine/uncombine buttons |
| 2 | Click the Chunks button | A popover lists every chunk with its mode icon and a truncated preview |
| 3 | Click a chunk in the popover | The mode modal opens; picking a mode activates it and the trigger shows "(1)" |
| 4 | Click the same chunk again | It deactivates and the count drops back |
| 5 | Click the `@` button on a chunk row | A toast confirms the copied token; pasting into the prompt gives `@[Name]` |
| 6 | Click outside the popover, then reopen it and press Escape | Both close it |
| 7 | Switch to a NovelAI model | The Chunks and combine/uncombine buttons stay; the regional prompting button is gone |
| 8 | Still in NovelAI mode, check the mode tabs | Only txt2img, img2img and inpainting; no image edit, no video |
| 9 | Switch to ComfyUI, select the image edit tab, then switch back to a NovelAI model | The tab bar drops those two tabs and the view snaps to txt2img |
| 10 | Repeat step 9 with the video tab | Same |
| 11 | Back on ComfyUI, confirm all five tabs and the regional button are present | Nothing was removed for ComfyUI |
| 12 | In NovelAI mode, type into the positive prompt | A thin bar sits under the box reading `N/1471` and filling as you type |
| 13 | Paste enough text to pass 1471 tokens | The bar goes red and the count reads over the limit |
| 14 | Add an extra positive prompt box and put text in both | Both bars show the same combined total with a "total" suffix |
| 15 | Check the negative side the same way | Its bar counts only the negative boxes, independently of the positive side |
| 16 | Switch back to a ComfyUI model | The 1471 bars are gone and the usual 75-token chunk badge is back |

**Do not skip:** 1, 3, 7, 8, 9, 12, 14.

**Follow-up: the list is a modal now.** As first shipped the list was a
dropdown anchored under the button. The prompt toolbar sits in a narrow
column, so a panel wide enough to preview chunk content extended past the left
edge and was clipped at ordinary window widths. It is now a centred modal, the
same shape as the mode picker it opens, which is width independent.

**Result: all pass except 10, which does not apply.** Step 10 has no
traditional model selector to test against (the video tab always uses the
video models), and it is deliberately left unpatched. Steps 1 through 6 were
verified against the original dropdown and still describe the modal, except
that it is now opened and closed as a dialog.

### 2026-08-23 - Typed tokens splice the whole chunk, and a failed Anlas fetch retries (PR #618)

**Reported by:** the user, after rebuilding on the entry below: "@[xenogirl] in
either character and main prompt still doesn't work, only clicking on it does,
I rebuilt, also the anlas counter and opus usage bars are still missing and
anlas cost is still wrong."

**The token cause was in the resolver all along.** `resolveInline` treated any
multi-line chunk as a wildcard: one random line per occurrence. Click
activation in prepend or append mode inserts the whole content. So clicking
always looked right and typing looked broken for any chunk longer than one
line. Proven from the saved generation metadata: the clicked run carried every
line of the chunk, and each typed run carried exactly one, a different one
each time. Typed tokens now splice the whole chunk in at that spot, lines
joined with ", " so per-line trailing commas do not double up. This matches
what the inline help text always promised. Random rolls remain an activation
feature via the wildcard modes, and a pinned ordered-run choice still wins
over the token.

**The Anlas chain itself is correct.** Every link was verified at head: the
config read, the one-way configured flag (fixed in the entry below), the
command, the endpoint host, and the response shape, the last against the live
NovelAI subscription endpoint with the real account. The user's Anlas retest
images predate their rebuild, so that half of the report described the
pre-fix build. Two genuine gaps are fixed anyway: a failed fetch used to
stick until an app restart (it now retries automatically after 30 seconds),
and the failure was swallowed silently (it now lands in the exported log).

**Testing required: yes.** Both halves are user-visible.

| # | Step | Expected |
|---|------|----------|
| 1 | Close the app fully and start `npm run tauri dev` fresh | A clean session, nothing carried over |
| 2 | Keep a chunk with several lines of content, e.g. `Xeno Girl` | - |
| 3 | Type `@[xenogirl]` in the main prompt and generate | The saved image's prompt contains every line of the chunk at that spot, comma separated, same as clicking it |
| 4 | Type `@[xenogirl]` in a character prompt and generate | Same: the whole chunk, in the character prompt |
| 5 | Type `@preset:xeno_girl` in the main prompt and generate | Same as step 3, the old spelling behaves identically |
| 6 | In NovelAI mode, look above the Generate button | The Anlas balance shows a real number and the Opus usage bar is drawn |
| 7 | Check the cost badge on the Generate button at an Opus-included size | Shows the discounted (usually zero) cost |
| 8 | Save anything in Settings, then switch to a ComfyUI model and back | Balance, bar and cost badge all come back unchanged |
| 9 | Only if the readouts are blank: press the refresh arrow in the usage panel, then export logs | The exported log contains a "NovelAI subscription fetch failed" line naming the reason |

**Do not skip:** 3, 4, 5, 6, 7.

**Result: 1 through 8 pass; 9 was not applicable** (the readouts were never
blank, so the failure-log path had nothing to show). Typed tokens now splice
the whole chunk in both the main and character prompts, and the Anlas
balance, Opus bar and cost badge all behave.

### 2026-08-23 - Inline chunk tokens resolve again, and the character prompts are real prompt boxes (PR #618)

**Reported by:** the user, on the entry below: "cost of anlas isn't displaying
properly after switching back to NAI mode and the bar is gone again ...
@preset:xenogirl does not work @[xenogirl] does not work", and "prompt chunks
do not work in the character box".

Four separate causes.

**A shared regex with the `g` flag is stateful.** Moving the token pattern into
one leaf util gave four modules one regex object rather than four copies. A bare
`.test()` leaves `lastIndex` pointing past the first match, and `matchAll`
copies `lastIndex` rather than resetting it, so the very next scan started
halfway through the prompt and found nothing. That is why the highlighter and
the resolver both went quiet. Every scan now takes a fresh matcher from
`presetTokenRegex()`.

**A name typed from memory does not carry its spacing.** `@[xenogirl]` slugs to
`xenogirl`, and a chunk named "Xeno Girl" slugs to `xeno_girl`, so the lookup
missed. The chunk map now carries a second, looser key per chunk with the
underscores dropped, added in its own pass so an exact slug always wins. The
highlighter checks the same loose key, so what lights up is what resolves.

**The NovelAI character prompts never went through chunk resolution.**
`novelAiParams()` spread the settings object straight onto the request, tokens
and all, so a chunk token in a character box travelled to NovelAI as literal
text. `toParams()` now resolves both character fields and counts the chunks it
spliced in, so an inline chunk is not appended a second time by the active-chunk
pass. The two fields also became real `PromptTextarea`s, with the same
highlighting, autocomplete and weight editing as the main box.

**A config read cannot prove a key is gone.** `updateConfig()` writes the
frontend's own config copy into the config cache, and that copy carries a
blanked API key (the backend's `preserve_secrets()` is what keeps the stored
one). Any later unforced read then reported "no key", which turned off the Anlas
readout, took the Opus allowance bar with it and made the cost badge quote the
non-Opus price. `applyConfigured()` is now one-way: only `setApiKey("")` clears
the flag.

**Testing required: yes.** All four are user-visible.

| # | Step | Expected |
|---|------|----------|
| 1 | Create a chunk named `Xeno Girl` with content `green skin, antennae` | The copy button beside the name shows `@[Xeno Girl]` |
| 2 | Type `@[Xeno Girl]` into the positive prompt by hand | It highlights as a chunk token while you type, without clicking anything |
| 3 | Type `@[xenogirl]` (no space, all lowercase) | It highlights too, and is treated as the same chunk |
| 4 | Type `@preset:xeno_girl` | Also highlights, the old form is unchanged |
| 5 | Generate with each of the three forms in turn | All three splice `green skin, antennae` in at that exact spot |
| 6 | Put two tokens in one prompt, e.g. `@[Xeno Girl] and @[Cool Lighting]` | Both resolve. This is the case the stale regex broke |
| 7 | Open the NovelAI character panel and add a character | Its prompt and undesired-content boxes look and behave like the main prompt box: tag autocomplete, weight editing, resizable |
| 8 | Type `@[Xeno Girl]` into a character prompt | It highlights there too |
| 9 | Generate with that character | The character prompt sent to NovelAI has the chunk expanded, not the literal token. The chunk is spliced in once, not appended again at the end |
| 10 | Type into a character box, switch tabs, come back | The text is still there, and no keystroke was lost or reverted mid-typing |
| 11 | Open Settings and save anything at all, then return to the generation page | The NovelAI models are still listed, the Anlas readout is still there, and the Opus bar is still drawn |
| 12 | Switch to a ComfyUI checkpoint and back to a NovelAI model | The balance, the Opus allowance bar and the cost badge all come back with the same numbers |
| 13 | With an Opus subscription, compare the cost badge before and after step 12 | The same figure both times, the Opus discount is not lost |
| 14 | Clear the NovelAI key in Settings | Everything NovelAI disappears, the models included. This is the one path that may turn the flag off |

**Do not skip:** 2, 3, 5, 6, 8, 9, 12, 14.

**Result: steps 7, 10 and 11 stand, but the stale-app diagnosis was wrong.** The user rebuilt and typed tokens still failed the same way, so the hot-swap explanation above does not hold. The real cause was in the resolver itself: `resolveInline` treated a multi-line chunk as a wildcard and spliced one random line per occurrence, while clicking (prepend or append) inserted all of it, which is exactly the "only clicking works" symptom. The Anlas half of the retest was run before the rebuild, so it described the pre-fix build; the fetch chain was separately verified good end to end against the live API. Both are addressed in the entry above; retest there.

### 2026-08-23 - Prompt presets are now Prompt Chunks, and @[Name] works inline (PR #618)

Two changes to the same feature.

The user-facing wording moved from "prompt preset" to "prompt chunk" across all
12 locales (16 keys). The code symbols were left alone on purpose, so
`promptPresets.svelte.ts`, `PromptPreset` and the `@preset:` token all keep
their names. Unrelated features that legitimately say "preset" were not touched:
Fooocus style presets, ControlNet presets, video export presets, LoRA presets
and the appearance style presets.

The inline token gained a second, friendlier spelling. `@[Chunk Name]` now
resolves to the same chunk as `@preset:chunk_name`, because the display name is
slugified with the same rule the old form already used. The vocabulary moved
into a leaf util (`src/lib/utils/promptChunkTokens.ts`) so the highlighter, the
inert-range scanner, the scheduler and the store all share one regex instead of
four copies. The copy button in the chunk editor and in the Style Manager now
hands out the `@[Name]` form, falling back to `@preset:slug` when the name is
empty or contains a `]` or a newline.

**Testing required: yes.** New prompt syntax plus a broad string rename.

| # | Step | Expected |
|---|------|----------|
| 1 | Open the Style Manager | The second tab reads "Chunks", its panel title reads "Prompt Chunks", and the empty state says "No chunks yet." |
| 2 | Create a chunk named `Cool Lighting` with content `dramatic rim light` | The copy button beside the name shows `@[Cool Lighting]` and copies exactly that |
| 3 | Paste `@[Cool Lighting]` into the positive prompt | It highlights as a chunk token, the same way `@preset:cool_lighting` does |
| 4 | Generate with that prompt | The final prompt splices `dramatic rim light` in at that exact spot |
| 5 | Replace it with `@preset:cool_lighting` and generate again | Identical result, the old form still works |
| 6 | Click the `@[Cool Lighting]` token in the prompt box | Nothing opens. No tag popup, and the artist detector does not treat it as an artist reference |
| 7 | Name a chunk `Neon, Night` and use `@[Neon, Night]` | Resolves. `@preset:neon_night` resolves to the same chunk |
| 8 | Name a chunk `Weird]Name` | The copy button falls back to `@preset:weird_name` rather than emitting a broken token |
| 9 | Use a chunk token inside a schedule, e.g. `[@[Cool Lighting]:0.5]` | The chunk content expands inside the scheduled segment as before |
| 10 | Save a prompt from the extra prompt box | The button reads "Save as chunk" and the toast reads "Saved '<name>' to chunks" |
| 11 | Hover or tab to an active chunk chip's deactivate control | The accessible label reads "Deactivate chunk <name>" |
| 12 | Switch the UI language to Japanese, then German | The chunk wording is translated in both, no raw keys and no English left in that block |
| 13 | Check the Styles tab, ControlNet, video export and LoRA panels | They all still say "preset", unchanged |

**Do not skip:** 2, 3, 4, 5, 6, 12.

**Result: 1 and 2 pass. 3 fails**, a hand-typed `@[Name]` was not highlighted.
4 passes only by clicking the copy button, which inserts the token for you.
Neither `@preset:<name>` nor `@[<name>]` resolved at generation time, so 5
onwards were blocked. Causes and fixes in the entry above.

### 2026-08-23 - The Anlas balance showed on the ComfyUI backend (PR #618)

**Reported by:** the user, on the entry below: "the anlas counter still exists
even in non NAI mode".

The readout above the generate button was gated on `novelai.apiKeyConfigured`
alone. A key stays configured once it is saved, so anyone who has ever used the
NovelAI backend saw a NovelAI balance sitting over every ComfyUI generation.
The gate is now `generation.isNovelAi && novelai.apiKeyConfigured`, which is
the same rule the cost badge beside it already used.

The subscription fetch moved behind the same condition, so switching to the
ComfyUI backend also stops the component reaching NovelAI's account endpoint.

**Testing required: yes.** A UI visibility change.

| # | Step | Expected |
|---|------|----------|
| 1 | Configure a NovelAI key, then pick a ComfyUI checkpoint | No Anlas readout above the generate button, and no cost badge |
| 2 | Switch to a NovelAI model | The Anlas readout and the cost badge are both back |
| 3 | Refresh the balance with the arrow, then switch back to ComfyUI and back again | The balance is still there and correct, not blanked to `--` |
| 4 | With no NovelAI key configured, in either mode | No readout, as before |

**Do not skip:** 1, 2.

**Result: 1, 2, 3 and 4 pass.**

### 2026-08-23 - The tiling controls are back in NovelAI mode (PR #618)

**Reported by:** the user, on the entry below: "turning off tiling broke it,
turn it back on".

Forcing `upscale_fast_refine = true` for the local pass turned off both
MultiDiffusion and the tiled VAE. That is exactly where the tiled path was
earning its keep: a 4x upscale of a 1024px NovelAI image is around 4096x4096,
and a plain `VAEEncode` / `VAEDecode` at that size is what broke the run. The
derived params no longer touch either flag, so the NovelAI local pass tiles on
the same rules as the ComfyUI backend, and unchecking tiled diffusion by hand
stays available for the runs where it looks cleaner.

The upscale panel shows all four tiling controls again in NovelAI mode: the
tiling checkbox, the Anima forced-tiling notice, the fast refine checkbox and
the tile size slider.

Kept from the reverted change: the denoise soft warning above 0.20, and the
`KSampler`-count assertion in
`the_graph_loads_the_uploaded_image_and_never_samples_it_twice`, which is what
"never samples it twice" actually means. Its companion assertion that the three
tiled node types are absent is gone, since they are expected again.

**Testing required: yes.** A UI change and a change to what the local pass
renders.

| # | Step | Expected |
|---|------|----------|
| 1 | NAI mode, local post-process on, open the upscale panel | Tiling checkbox, tile size slider, fast refine checkbox and the Anima forced-tiling notice are all visible again |
| 2 | Generate with upscale on, tiling left at its default | The run completes, as it did before the tiling change |
| 3 | Uncheck tiled diffusion by hand, generate again | Still works, and this is the state that looked cleanest |
| 4 | Drag the upscale denoise above 0.20 | An amber line appears under the denoise and steps row |
| 5 | Drag it back to 0.20 or below | The line disappears |
| 6 | Switch the UI language and repeat 4 | The line is translated, not English |
| 7 | Switch to the ComfyUI backend and open the upscale panel | Unchanged in every respect |
| 8 | ComfyUI backend, drag upscale denoise above 0.20 | No warning line: it is NovelAI-only |

**Do not skip:** 1, 2, 4, 7.

**Result: 1, 2, 3, 4, 5, 6, 7 and 8 pass.**

### 2026-08-23 - NovelAI mode no longer offers the tiling knobs (PR #618)

**Reported by:** the user, on the entry below, after confirming the CFG fix.
The remaining artifacts went away once tiled diffusion was unchecked by hand,
and that box "should just not be visible in NAI mode anyways". Along with it, a
soft warning when the upscale denoise goes above 0.20.

The local pass is a single refine over a single image, so MultiDiffusion and
the tiled VAE have nothing to spread over and only contribute tile seams. The
derived params now set `upscale_fast_refine = true` (and `upscale_tiling =
false`), which is the one flag that turns both off even for a split-file local
model, where the tiling gate ORs `use_split_model` and would otherwise force
them back on.

The upscale panel hides all three tiling controls in NovelAI mode to match:
the tiling checkbox, the Anima forced-tiling notice, the tile size slider and
the fast refine checkbox. Leaving them visible would be showing knobs that no
longer reach the graph. On the ComfyUI backend nothing changes.

The denoise warning is a plain amber line under the denoise and steps grid,
shown only in NovelAI mode and only above 0.20. It does not clamp anything: the
upscale panel is still where denoise lives, and someone who wants a heavier
re-draw can have one.

`the_graph_loads_the_uploaded_image_and_never_samples_it_twice` also stopped
asserting `VAEEncode == 0`. With tiling off the upscale chain encodes the
upscaled pixels through a plain `VAEEncode`, so that count is one either way
and never proved what it claimed. It now counts `KSampler` nodes, which is what
"never samples it twice" actually means, and asserts the three tiled node types
are absent.

**Testing required: yes.** Both a UI change and a change to what the local pass
renders.

| # | Step | Expected |
|---|------|----------|
| 1 | NAI mode, local post-process on, open the upscale panel | No tiling checkbox, no tile size slider, no fast refine checkbox, and no Anima forced-tiling notice |
| 2 | Generate with upscale on | Clean, with no tile seams, and without having to uncheck anything by hand |
| 3 | Drag the upscale denoise above 0.20 | An amber line appears under the denoise and steps row |
| 4 | Drag it back to 0.20 or below | The line disappears |
| 5 | Switch the UI language and repeat 3 | The line is translated, not English |
| 6 | Switch to the ComfyUI backend and open the upscale panel | All four controls are back, unchanged |
| 7 | ComfyUI backend with Anima, upscale on | Still shows the forced-tiling notice, and still tiles |
| 8 | ComfyUI backend, drag upscale denoise above 0.20 | No warning line: it is NovelAI-only |
| 9 | Turn tiling on in ComfyUI mode, switch to NovelAI, generate, read the log | `tiling=false` on the `local pass` line |

**Do not skip:** 1, 2, 3, 6.

**Result: 2 failed.** Forcing the tiling off broke the local pass outright, so
the change was reverted (see the entry above). The rest was not reached.

### 2026-08-23 - The refine pass was running at half CFG (PR #618)

**Reported by:** the user, on the entry below. Upscaled output "looks quite
noisy and artifacty for both refine and face", plus a direct question: "is it
taking the direct png pixels?"

Yes, and that part is already working as asked. The derived graph's first node
is `LoadImage` on NovelAI's exact returned PNG bytes, uploaded byte for byte,
and the node order after it is the one the user described: pixel upscale, then
the latent refine, then the face segment inpaint, then save. Nothing about the
pipeline shape needed to change.

The noise came from what the refine was given to work with.

`append_upscale_chain` halves CFG for its KSampler, on the reasoning that the
base sampling pass already applied full guidance and the refine only has to
clean up after it. Under `refine_only` there is no base pass, so that KSampler
is the only guidance the image ever receives, and Anima was refining at CFG 2.0
instead of its recommended 4.0. Weak guidance over a GAN upscaler's
high-frequency output leaves that noise in rather than resolving it. The
halving now applies only when a base pass actually ran.

The tiled VAE was a second, smaller contributor. `VAEEncodeTiled` and
`VAEDecodeTiled` both hardcoded `overlap: 64` while the tile size is the
upscale panel's own, typically 1024. ComfyUI's own defaults pair a 512 tile
with a 64 overlap, so this ran at half the overlap ratio it was designed for,
which shows up as seams between tiles. Overlap is now `tile_size / 8` floored
at 64, which restores that ratio and leaves a 512 tile behaving exactly as
before.

Both changes reach the ComfyUI backend too, because `refine_only` is not
NovelAI-only: it is the upscale panel's own "Refine only (skip img2img pass)"
toggle, and the one the gallery preview's "Upscale this image" sets. Those runs
had the same defect and get the same fix.

Step count is still open. `upscale_steps` provably reaches the submitted
KSampler, so a `log::info!` now records every setting the local pass derives
(upscale on/off, method, model, scale, downscale ratio, steps, denoise, CFG,
sampler, scheduler, tiling, tile size, face-fix steps and denoise) so the next
run's log says whether the slider moved the graph or only the perception of it.

**Testing required: yes.** The render changes for NovelAI local passes and for
every ComfyUI upscale that has "Refine only" on.

| # | Step | Expected |
|---|------|----------|
| 1 | NAI mode, Anima, upscale on, face fix off, generate | The upscaled result is noticeably cleaner than before: less grain, fewer crunchy edges |
| 2 | Same again with face fix on | The face is cleaner too, and still matches the rest of the image rather than looking pasted on |
| 3 | Export logs and read the Rust lines for that run | Two `local pass` lines. The second lists steps, denoise, CFG, sampler, tiling and tile size |
| 4 | Compare that line's `steps=` with the upscale panel's Steps slider | They match |
| 5 | Set the upscale panel's Steps to 40, generate, read the log again | `steps=40`, and the run is visibly longer than at the default |
| 6 | Watch the progress bar during the local pass | It counts up to the upscale panel's step count, not to some other number |
| 7 | ComfyUI backend, ordinary generation, upscale on and "Refine only" OFF | Unchanged from before: that refine still runs at half CFG |
| 8 | ComfyUI backend, "Upscale this image" from the gallery preview | Cleaner than before, the same way 1 is: that path sets `refine_only` |
| 9 | Set the upscale tile size to 512 and run | Unchanged from before: overlap stays 64 at that tile size |

**Do not skip:** 1, 3, 5, 7.

**Result: 1, 2, 4, 5, 6, 8 and 9 pass; 3 was not needed.** The refine and the
face fix both came out clean, and the step count now moves the run, so the
`log::info!` never had to be read. The user did have to uncheck tiled diffusion
by hand to get there, which is carried into the entry above.

### 2026-08-23 - The local pass is a straight upscale again (PR #618)

**Reported by:** the user, on the entry below. The low-denoise img2img round
trip "doesn't seem to be working very well", and the "Local refine denoise"
slider should not exist at all: the pass should render with whatever the
upscale (refiner) and face-fix panels are already set to, the same way an
ordinary ComfyUI upscale does.

So the local pass is back to `refine_only = true`: the NovelAI image is loaded
and handed straight to the upscale chain, with no base sampling pass of its own.
`local_denoise` and `local_steps` are gone from `NovelAiParams`, from the
TypeScript settings type, from the store and from all twelve locale files, and
the slider is gone from the NovelAI panel. Denoise and step count now come from
the upscale panel's own controls, and the face-fix panel's from its own.

What did survive from the img2img attempt is the sampler override. NovelAI mode
hides the ComfyUI sampler dropdowns, so `sampler_name` is a stale leftover and
`cfg` is NovelAI's guidance scale. `local_sampler`, `local_scheduler` and
`local_cfg` still come from the picked model's recommendation in
`src/lib/utils/samplingRecommendation.ts`, which the sampler panel's Apply
buttons share.

**Testing required: yes.** This changes what the local pass renders, for every
NovelAI generation that uses it.

| # | Step | Expected |
|---|------|----------|
| 1 | NAI mode, local post-process on, pick Anima, upscale on, generate | The final image is NovelAI's image upscaled. Composition and style are NovelAI's, just at higher resolution and detail |
| 2 | Open the NovelAI local panel | There is no "Local refine denoise" slider anywhere in it |
| 3 | Look at the line under the local model picker after picking Anima | Reads `er_sde / sgm_uniform, CFG 4.0`, with no step count |
| 4 | Change the upscale panel's denoise, then generate | The change is visible in the result: the upscale panel is what drives it now |
| 5 | Change the upscale panel's steps, then generate | The run takes correspondingly longer or shorter |
| 6 | Turn face fix on as well and generate | Face fix runs last, on the upscaled image, at the face-fix panel's own steps |
| 7 | Turn upscale off and face fix on, then generate | Face fix alone still runs, and the pass is not skipped |
| 8 | Pick a model with no known recommendation | The line shows the generic fallback (`euler / normal, CFG 6.0`) and the pass still runs |
| 9 | On the ComfyUI backend, press the Anima "Apply" button in the sampler panel | Unchanged: 30 steps, CFG 4.0, er_sde, sgm_uniform, and the same upscale and facefix step counts as before |
| 10 | Open settings saved while the slider existed | The panel loads with no error and the pass runs; the stale denoise value is simply ignored |
| 11 | Switch the UI language and reopen the NAI local panel | The sampler line is translated and shows no leftover step count |

**Do not skip:** 1, 2, 4, 9.

**Result: 1, 2, 3, 4 and 6 pass. 5 failed and 7 partially failed.** Changing
the upscale panel's steps made no difference to run length and none to the step
count shown on the progress bar. Face fix alone did run, so 7 is not skipped,
but the output of both the refine and the face fix looked noisy and artifacty.
8, 9, 10 and 11 were not exercised. Both failures are carried into the entry
above.

### 2026-08-23 - The local post-process never re-drew the image (PR #618)

**Reported by:** the entry below, once it started delivering. The refined image
arrived and was upscaled correctly, but it still looked like NovelAI had drawn
it. The intended result is an img2img of NovelAI's image through the picked
local model at roughly 0.2 denoise, using that model's own recommended sampling,
and only then the upscale chain and face fix.

Two things were wrong. The derived params set `refine_only = true`, and
`img2img::build` returns immediately after `LoadImage` in that mode, so there
was no img2img sampling pass at all: the NovelAI pixels went straight to the
upscale chain's KSampler and the local model only ever touched the image at
upscale resolution. And the sampling settings were still the NovelAI request's.
NovelAI mode hides the ComfyUI sampler dropdowns and edits `novelaiSettings`
instead, so `sampler_name` was whatever stale value the top level happened to
hold, while cfg was NovelAI's guidance halved by the upscale rule.

The pass is now an ordinary low-denoise img2img: `refine_only = false`, denoise
from a new `local_denoise` (0.2 by default, with a runtime fallback because
`NovelAiParams` derives `Default` and would otherwise hand it 0.0). Sampler,
schedule, steps and cfg come from the picked model's recommendation, which now
lives in `src/lib/utils/samplingRecommendation.ts` and is shared with the
sampler panel's Apply buttons so the two cannot drift. An unrecognised model
falls back to a conservative generic middle rather than to nothing, because the
graph has to name some sampler.

**Testing required: yes.** This changes what the local pass renders, for every
NovelAI generation that uses it.

| # | Step | Expected |
|---|------|----------|
| 1 | NAI mode, local post-process on, pick the Anima model, upscale on, generate | The final image keeps NovelAI's composition but is visibly re-drawn in Anima's style, not NovelAI's |
| 2 | Look at the line under the local model picker after picking Anima | Reads `er_sde / sgm_uniform, 30 steps, CFG 4.0` |
| 3 | Set "Local refine denoise" to 0.05 and generate | The result is nearly identical to the raw NovelAI image |
| 4 | Set it to 0.60 and generate | The result diverges a lot, proving the slider reaches the sampler |
| 5 | Turn face fix on as well and generate | Face fix runs last, on the re-drawn and upscaled image |
| 6 | Pick a model with no known recommendation | The line shows the generic fallback (`euler / normal, 25 steps, CFG 6.0`) and the pass still runs |
| 7 | Pick Juice, then Nanosaur | The line shows each model's own recommended settings |
| 8 | On the ComfyUI backend, press the Anima "Apply" button in the sampler panel | Unchanged: 30 steps, CFG 4.0, er_sde, sgm_uniform, and the same upscale/facefix step counts as before |
| 9 | Open settings saved before this change | Local refine denoise reads 0.20, and the sampler line fills in once the model is re-picked |
| 10 | Switch the UI language and reopen the NAI local panel | The denoise label, its tip and the sampler line are translated |

**Do not skip:** 1, 3, 8.

**Result: reverted.** The img2img pass shipped and made the result worse rather
than better, so it was rolled back to a straight upscale. See the entry above.
Steps 8 and the shared recommendation table survived the revert; the rest of
this table no longer describes what the pass does.

### 2026-08-23 - Desktop events kept ComfyUI's prompt id after the NovelAI handoff (PR #618)

**Reported by:** the entry below, twice. With the local post-process on, the
refined image never arrives and the toast reads "A generation was lost due to a
connection issue". The Rust log disagrees: it shows the output image being
produced (`output_image: format=png ... bytes=5788574`) and the run completing
(`[gen] completed prompt=nai-...`). The backend did all of the work and the
frontend threw it away.

The NovelAI handoff is the only flow where the frontend holds one prompt id for
the whole run while ComfyUI runs the second half under a different one. The
`nai-` id is what `novelai_generate` returned, and `run_local_post_process`
alias-binds ComfyUI's real id back to it rather than replacing it.

Browser mode resolves that alias as it fans events out over SSE, so the browser
sees `nai-...` on every event. `app.emit` has no equivalent layer, so on desktop
the ComfyUI half of the run reached the frontend under an id it had never been
told about. Every per-prompt handler rejects that: the progress events did not
count as activity, `comfyui:output_image` was dropped by the
`pendingPrompts.some(...)` filter in `App.svelte`, and the completion never
matched. Thirty seconds later the reconciler found a prompt with no activity and
no images and called it lost.

The Tauri copy of an outgoing payload now goes through `with_resolved_alias`
before `app.emit`. The SSE copy and the temp event cache keep the real id, which
is what their own alias handling expects.

**Testing required: yes.** This is the fix for the blocker in both entries
below, and it touches every desktop event that carries a prompt id.

| # | Step | Expected |
|---|------|----------|
| 1 | Desktop app. NAI mode, local post-process on, pick the Anima split model, generate | The NovelAI image generates, the local pass runs, and the refined image lands in the gallery. No "generation lost" toast |
| 2 | Watch the progress bar during step 1 after NovelAI finishes | It picks up the ComfyUI pass and shows real step progress, rather than sitting still until the run is declared lost |
| 3 | Repeat step 1 with the model cold, so ComfyUI has to load it | Same result. A long silent model load no longer ends in a lost generation |
| 4 | Generate in NAI mode with the local post-process off | Unchanged: the plain NovelAI image arrives |
| 5 | Generate normally on the ComfyUI backend, desktop | Unchanged. Progress, preview and the final image all behave exactly as before |
| 6 | Generate through the browser UI, both NAI with post-process and plain ComfyUI | Unchanged. Browser mode already resolved the alias and must not have regressed |
| 7 | Cancel a NovelAI generation mid-run, during the local pass | It clears immediately, with no lingering queue entry and no toast afterwards |

**Do not skip:** 1, 5, 6.

**Result: passed.** The refined image arrives, the progress bar follows the
ComfyUI half of the run, and no generation is declared lost. What the pass
actually rendered was wrong, which is the entry above.

### 2026-08-23 - NovelAI prompts declared lost by the desktop reconciler (PR #618)

**Reported by:** step 2 of the entry below. With the local post-process on, the
NovelAI image never arrives and an error toast reads "A generation was lost due
to a connection issue - please try again". Nothing is actually disconnected.

The toast has exactly one source: the 5-second reconciler in `App.svelte`. Its
rule is "if a pending prompt is not in ComfyUI's queue, it finished and we
missed the event", softened by a 30-second grace window off the last progress
event.

A NovelAI prompt is never in ComfyUI's queue. It runs off-box, and it is only
tracked in MooshieUI's own fair queue. So the 30-second window is the only thing
keeping it alive, and the handoff to the local post-process blows straight
through it: after the last diffusion step the backend uploads the PNG, waits for
a free GPU worker and waits for ComfyUI to load the model, all without emitting
a single event. A cold split-file model takes well over 30 seconds on its own.

Browser mode already had this right. `webserver.rs` injects every prompt the
internal queue is tracking into `queue_pending`, with a comment saying the
reconciler would otherwise clear them the moment the user clicks generate.
Desktop's `get_queue` never got the same treatment: it filled in
`queue_positions`, which the reconciler does not read, and passed ComfyUI's
queue through untouched.

Desktop now injects the same entries, including the same 120-second submission
shield that lets a genuinely hung `gen-` submit still surface as a lost
generation rather than sit on "Preparing" forever. Nothing masks a real failure:
a NovelAI run is removed from the internal queue on every outcome, and a
handed-off one is removed by the websocket when the ComfyUI prompt ends.

**Testing required: yes.** Backend-only, but it changes when the UI gives up on
a prompt.

| # | Step | Expected |
|---|------|----------|
| 1 | NAI mode, local post-process on, pick the Anima split model, generate | The NovelAI image generates, then the local pass runs and the refined image lands in the gallery. No "generation lost" toast at any point |
| 2 | Repeat with a model ComfyUI has not loaded this session, so the load is cold and slow | Same. The progress bar may sit still for a minute while the model loads, and the generation still completes |
| 3 | Generate in NAI mode with the local post-process off | Unchanged: the plain NovelAI image arrives |
| 4 | Open Settings and the Queue section mid-generation | The NovelAI prompt is listed, as before |
| 5 | Generate normally on the ComfyUI backend | Unchanged. No duplicate queue entries and no stuck "Preparing" |
| 6 | Cancel a NovelAI generation mid-run | It clears immediately, no lingering queue entry and no lost-generation toast afterwards |

**Do not skip:** 1, 2, 5.

**Result:** no change, the same toast still appears. The desktop queue readout
was genuinely wrong and the fix stands, but it was not what broke this. The real
cause is the entry above.

### 2026-08-23 - Text encoders filed under `clip/` (PR #618)

**Reported by:** step 3 of the entry below, on a machine where the local
post-process died with a lost connection as soon as a split-file model was
picked.

ComfyUI's `CLIPLoader` offers `models/text_encoders/` and the legacy
`models/clip/` as a single list, and the frontend model picker already merges
the two (`src/lib/stores/models.svelte.ts`). `read_modelspec` did not: it drew
its `recommended_clip_model` from `text_encoders/` alone. On the reporting
machine `text_encoders/` holds one unrelated 15 GB encoder and Anima's
`qwen_3_06b_base.safetensors` sits in `clip/`, so the recommendation came back
empty.

Empty is a deliberate state, not an error. The recommendation is omitted rather
than substituted when nothing installed is compatible, because a mismatched
encoder fails deep inside sampling instead of failing loudly. But nothing
downstream checked for it, so the NovelAI local pass built a `CLIPLoader` with
`clip_name: ""` and handed it to ComfyUI.

Three changes.

- **The recommendation** now reads both folders and de-duplicates, matching what
  `CLIPLoader` actually offers. This also fixes the main model picker on any
  install using the legacy layout.
- **The local pass** refuses to submit a split-file graph whose text encoder or
  VAE is still unresolved, and names the missing half in the log instead of
  letting an empty loader input reach ComfyUI.
- **The picker** replaces the neutral "Split model: using X and Y" hint with an
  amber warning when either companion is unresolved, so the gap is visible
  before generating rather than after.

**Testing required: yes.**

| # | Step | Expected |
|---|------|----------|
| 1 | NAI mode, local post-process on, pick the Anima split model | The hint reads "Split model: using qwen_3_06b_base.safetensors and qwen_image_vae.safetensors" (or whichever encoder is installed), not the amber warning and not a blank name |
| 2 | Generate | The local pass runs to completion and the refined image lands in the gallery. No lost connection |
| 3 | Check the Rust log for `NovelAI <id>: local pass model=` | `split=true`, and `clip=` names a real file rather than `None` |
| 4 | Switch to the main ComfyUI backend and pick the same Anima model | The text encoder and VAE fields fill in the same way |
| 5 | Temporarily move the encoder out of `clip/`, restart ComfyUI, re-pick the model | The amber warning appears under the dropdown, and generating delivers the plain NovelAI image with a log line naming the missing text encoder rather than an error from ComfyUI |
| 6 | Pick a plain checkpoint | No hint, no warning, and the pass runs as before |

**Do not skip:** 1, 2, 5.

**Result:** the encoder is found now, but step 2 still fails with "a generation
was lost due to a connection issue". That turned out to be a second, unrelated
bug in the desktop queue readout, fixed in the entry above.

### 2026-08-23 - Split-file models in the NovelAI local post-process (PR #618)

**Reported by:** step 4 of the entry below. The local post-process model picker
listed only `models/checkpoints`, which on the reporting machine holds one file
and that file is broken, so the pass could not be run at all.

Two layers were hardcoded to the single-file case.

- **The picker.** The dropdown was fed `models.checkpoints` alone, and the store
  always asked the backend for `readModelSpec("checkpoints", filename)`, so a
  split-file model living in `models/diffusion_models` (Anima, Flux, Chroma and
  the rest) was invisible to it. It now renders two option groups, "Checkpoints"
  and "Diffusion models", and each option carries its folder along with the name
  as `"{category}:{filename}"`.
- **The workflow builder.** `upscale_standalone::build_params` hardcoded
  `use_split_model = false` and `vae = None`, so even a hand-set split file would
  have been handed to `CheckpointLoaderSimple` and failed to load. The derived
  params now follow the file that was picked: a split model gets UNETLoader +
  CLIPLoader + VAELoader, a full checkpoint keeps the single loader.

The companion files are chosen for the user rather than asked for. Selecting a
model reads its ModelSpec, which reports `model_kind`, `recommended_clip_model`,
`recommended_clip_type` and `recommended_vae`; the store matches those against
the installed text encoders and VAEs (exact name first, then basename) and fills
them in, and the hint under the dropdown names the two it settled on. A `.gguf`
file skips the tensor-key check and is judged by the folder it sits in.

A file in the wrong folder still loads. `local_model_category` records where the
file physically is, and Rust sets `model_source_category` only when that folder
disagrees with the loader mode, which is what makes `run_local_post_process`
resolve it to an absolute path before the graph is built.

**Testing required: yes.** All of it is new behaviour in the picker.

| # | Step | Expected |
|---|------|----------|
| 1 | NAI mode, open the local post-process section and open the model dropdown | Two groups, "Checkpoints" and "Diffusion models", each listing the installed models for that folder. An empty group is not rendered |
| 2 | Pick a split-file model (Anima) | A hint appears under the dropdown reading "Split model: using <clip> and <vae>", naming a text encoder and a VAE that are actually installed |
| 3 | Generate with the local post-process on | The pass runs. No `CheckpointLoaderSimple` failure, and the refined image lands in the gallery |
| 4 | Pick a plain checkpoint instead | The hint disappears, and generating still runs the pass exactly as before |
| 5 | Set the model back to none | The post-process is skipped and a plain NovelAI image comes back |
| 6 | Take a post-processed image and upload it to novelai.net | The site does not read it, and MooshieUI's lightbox still names NovelAI as the backend. Unchanged from the entry below |
| 7 | Restart the app and reopen the section | The picked model, its folder and the hint all come back |
| 8 | Optional. Pick a model whose recommended VAE is not installed | Generation fails with a ComfyUI error naming the missing file, rather than quietly loading something else |

**Do not skip:** 2, 3, 7.

**Result:** 1 and 2 pass. 3 fails and blocks 4 through 8: the pass errors out
with a lost connection. Cause found and fixed in the entry above.

### 2026-08-23 - App-mode metadata loss, and Anlas-free aspect ratios (PR #618)

**Reported by:** the hand-test pass on the entry below. Steps 6 and 7 passed in
browser mode and failed in the desktop app, and a 2:3 generation at side 1024
was charging Anlas while 3:4 was free.

Two causes, unrelated to each other.

- **Every export re-encoded the PNG.** The gallery write path was already
  correct in both modes: files on disk carry NovelAI's six chunks byte for byte.
  The loss happened on the way out. `saveImageAs` and `saveImageToDir` embed the
  app's own metadata into whatever they are about to hand the user, which
  reaches Rust `embed_image_metadata` -> `embed_png_metadata`, a full decode and
  re-encode that drops the text chunks and overwrites the stealth alpha. Rather
  than guard four frontend call sites, the guard now sits at the one Rust
  function every export and clipboard route passes through: a PNG that still
  carries NovelAI's chunks comes back untouched. Nothing is lost by that, since
  the metadata the call would have written says the same thing and the app reads
  NovelAI's chunks back just as happily as its own. A locally post-processed
  image has already lost the chunks to its own re-encode, so it falls through
  and is embedded as normal.
- **The aspect ratio mapping rounded up past one megapixel.** Opus covers a
  generation only while it stays at or under 1,048,576 pixels. The area-faithful
  formula picks the closest pair on the grid, in either direction, so 2:3, 3:2
  and 21:9 all landed on 1,064,960, over by 16,384, while 3:4 and 16:9 happened
  to round down and stayed free. In NovelAI mode the dimensions are now taken
  from the largest pair on the 64px grid whose area does not exceed the
  requested one. Local backends keep the old mapping.

| Preset | Before, at side 1024 | After | Free on Opus |
|--------|----------------------|-------|--------------|
| 1:1 | 1024x1024 | unchanged | yes, exactly at the cap |
| 4:3 | 1152x896 | unchanged | yes |
| 3:4 | 896x1152 | unchanged | yes |
| 16:9 | 1344x768 | unchanged | yes |
| 9:16 | 768x1344 | unchanged | yes |
| 3:2 | 1280x832 | **1216x832** | now yes |
| 2:3 | 832x1280 | **832x1216** | now yes |
| 21:9 | 1664x640 | **1536x640** | now yes |

832x1216 and 1216x832 are NovelAI's own portrait and landscape presets, so the
new numbers are not an invention of ours.

The highlight was built as well, since it still says something at side lengths
above 1024 where the presets genuinely do cost Anlas: on an Opus account in
NovelAI mode, every preset the plan covers at the current side length and step
count gets a green border, and a green dot with "Free Opus gens" sits at the top
right of the aspect ratio section. The border is computed from the same function
the buttons apply, so it cannot disagree with what clicking one produces.

**Testing required: yes.** 1, 3 and 6 are the ones that were broken.

| # | Step | Expected |
|---|------|----------|
| 1 | Desktop, NAI mode, local post-process **off**. Generate, Save Image As, upload the saved PNG to novelai.net | The site reads its own metadata. This is the one that was broken |
| 2 | Desktop. Same image, save it to a folder instead (the gallery save-to-directory action), upload that file | Same result |
| 3 | Desktop. Copy the image to the clipboard, then paste into an image editor, and separately drag the gallery file onto novelai.net | The editor gets a real PNG, the site accepts the dragged file |
| 4 | Desktop, NAI mode, with a local post-process applied (upscale). Save the result, upload it to novelai.net | The site does **not** read it. MooshieUI's own lightbox still shows NovelAI as the backend |
| 5 | Desktop, ComfyUI backend. Generate, Save Image As, drag the saved file back into the app | Settings restore as before. The guard must not touch local images |
| 6 | NAI mode, Opus account, side 1024, 28 steps. Click each of the eight aspect presets | 1:1 1024x1024, 4:3 1152x896, 3:2 1216x832, 16:9 1344x768, 21:9 1536x640, 3:4 896x1152, 2:3 832x1216, 9:16 768x1344. All eight carry a green border, the "Free Opus gens" dot shows, and the generate button quotes ~0 Anlas |
| 7 | Same, side 1536 | The green borders and the dot disappear, and the cost badge quotes a real Anlas price |
| 8 | Back to side 1024, raise steps to 50 | Same: borders and dot gone, cost badge quotes Anlas |
| 9 | Non-Opus NAI account, or switch to the ComfyUI backend | No green borders and no dot at all |

**Do not skip:** 1, 3, 6.

**Result:** 1, 3, 6, 7, 8 and 9 pass. 2 goes through the same export path as
1, so it is redundant with it. 5 was not applicable. 4 could not be run: the
local post-process model picker offered only `models/checkpoints`, which on the
reporting machine holds a single broken file. That gap is the entry above.

### 2026-08-23 - Clipboard interop follow-up: drop targets, browser-mode save, Anlas estimate (PR #618)

**Reported by:** the hand-test pass on the entry below. Steps 2, 3, 4 and the
browser-mode repeats of them failed, which blocked 6.

Four separate causes, only two of them the same bug wearing different clothes.

- **Browser-mode save was still re-encoding.** `webserver.rs` carries its own
  copy of the gallery save path, `save_to_gallery_in_dir`, and the NovelAI guard
  had only been added to the desktop `save_to_gallery_inner`. The browser copy
  ran `embed_png_metadata()` unconditionally, which is exactly the decode and
  re-encode that drops NovelAI's text chunks and overwrites its stealth alpha.
  Same guard now sits in both.
- **`_embed_temp_metadata` re-encoded too.** That endpoint exists so a browser
  right-click "Copy Image" carries our metadata. On a NovelAI PNG that trade is
  the wrong way round, so it now hands the bytes back untouched.
- **The desktop drop handler was panel-scoped.** `setupTauriDragDrop` looked up
  a section under the cursor, then an image drop zone, and if neither matched it
  did nothing at all. Dropping an image anywhere else in the window now falls
  back to a plain metadata import.
- **Browser mode had no window-level drop handler,** so Firefox followed its own
  default and navigated the tab to the dropped file. A `dragover` and a `drop`
  listener now sit on the window, both skipped when an inner zone has already
  called `preventDefault`, so the sections and the image inputs keep the
  targeted behaviour they had.

Two findings worth writing down because they are not bugs:

- **The desktop save path was already correct when it was tested.** The binary
  in use predated the fix. Gallery files written after it carry the six NovelAI
  chunks (`Title`, `Description`, `Software`, `Source`, `Generation time`,
  `Comment`); files written before it carry a single `parameters` chunk.
- **Step 4 cannot be made to work through Firefox.** On Windows the app puts a
  file drop list on the clipboard, not a bitmap, precisely so the PNG bytes are
  never touched. A web page cannot read a file reference out of a paste. Drag
  the gallery file onto novelai.net, or use its file picker.

The same pass turned up an Anlas readout problem that had nothing to do with
the clipboard. The account record is fetched on demand, and the only thing that
asked for it was the usage readout, which sits behind a display toggle. With the
toggle off nothing ever fetched it, so `isOpus` stayed false and the cost badge
quoted the full price of a generation Opus covers. The generate button now asks
for the record itself, and the readout defaults to on, since a balance you have
to switch on is a balance nobody sees before spending against it.

**Testing required: yes.** Steps 4, 6 and 8 are the ones that were actually
broken.

| # | Step | Expected |
|---|------|----------|
| 1 | Desktop, NAI mode. Drag a NovelAI PNG from Windows Explorer onto the middle of the app window, not onto any panel | Settings restore, same as Ctrl+V |
| 2 | Same drag, this time onto a specific section (Prompts, Sampler, Dimensions) | Only that section restores. Unchanged from before this fix |
| 3 | Same drag onto the img2img image input | The image uploads as the input. No metadata import |
| 4 | Browser mode. Drag a NovelAI PNG from Explorer anywhere onto the page | Settings restore. The tab does **not** navigate away to the image |
| 5 | Browser mode. Drag an image straight out of a Firefox tab onto the page | Either the same restore or nothing at all, but never a navigation away |
| 6 | Browser mode, NAI mode, local post-process **off**. Generate, take the file out of the gallery folder, upload it to novelai.net | The site accepts it and reads its own metadata. This is the one that was broken |
| 7 | Browser mode. Right-click the finished image, Copy Image, paste into an image editor | A PNG arrives, not a blank |
| 8 | Desktop, NAI key configured, usage readout switched **off** in Settings. Opus account, 1024x1024, 28 steps | The badge on the generate button reads ~0 Anlas, not ~28 |
| 9 | Fresh browser-mode client (clear site data first) with a NAI key configured | The Anlas readout and Opus bar appear above the generate button without toggling anything |
| 10 | Switch the readout off in Settings, reload | It stays off |

**Do not skip:** 4, 6, 8.

**Result: 1 pass, 2 pass, 3 pass, 5 pass. 4 passes from Explorer onto a
Firefox tab. 6 and 7 pass in browser mode and fail in the desktop app: both
the saved file and the copied image reached novelai.net with no metadata. 8
passes. 9 and 10 skipped by the tester. The app-mode failure is fixed in the
entry above.**

### 2026-08-23 - NovelAI clipboard interop, both directions (PR #618)

**Asked for:** copy an image off novelai.net, Ctrl+V into the app, and get the
settings back; and the reverse, an image this app generated through NovelAI
staying acceptable to novelai.net, unless a local post-process touched it.

Four pieces, one of which is nothing:

- **Copy out needed no code.** `copy_image_to_clipboard` and
  `copy_gallery_image_to_clipboard` already read PNGs off disk and put them on
  the clipboard unchanged. Only JXL and WebP get decoded and re-encoded, and
  NovelAI output is neither: `deliver_image()` tags it as PNG.
- **Nothing re-encodes a NovelAI PNG any more.** The one place that did was
  `embed_png_metadata()`, called from `save_to_gallery_inner`. It fully decodes
  and re-encodes, which drops NovelAI's own text chunks and, in stealth mode,
  overwrites the alpha bits its hidden copy lives in. A PNG that still carries
  NovelAI chunks now goes to disk byte for byte instead.
- **A reader for NovelAI's metadata**, `novelai::metadata`, plus a browser-mode
  mirror in `novelaiPngMetadata.ts`. NovelAI writes no `parameters` chunk, so
  its images used to read as having no metadata at all.
- **A writer half**, in `buildPngMetadata`, so a post-processed image still says
  it came from NovelAI and restores its NovelAI settings on reimport.

Two things worth stating plainly, because neither matches the literal ask:

- **The reader is not gated on NAI mode.** Mode is a frontend concept and the
  reader is in Rust; it only fires on an image that actually carries NovelAI
  chunks, so gating it would add a switch that never changes an outcome.
- **Byte preservation is decided from the bytes, not from a flag.** A pure
  NovelAI generation still has the chunks and is preserved; the same image after
  a local post-process lost them in the re-encode that post-processing already
  performed, so it takes the normal embed path. No flag needed anywhere.

Restored settings land in the right halves of the panel: NovelAI's sampler and
noise schedule go into `novelaiSettings`, not the top-level `samplerName` and
`scheduler`, which stay ComfyUI values for the local post-process pass. The
quality toggle and UC preset were forced off on import, because the captured
prompt already has their text folded into it and re-enabling them would append
a second copy. (Superseded on 2026-09-06: the import now restores the toggles
the image recorded, see that entry.)

**Testing required: yes.** Steps 3 and 6 are the ones that cannot be inferred
from the code.

| # | Step | Expected |
|---|------|----------|
| 1 | Desktop, NAI mode. Copy an image on novelai.net, focus the app, Ctrl+V | Prompt, UC, seed, steps, sampler, noise schedule, CFG and model all populate. Nothing is saved to the gallery |
| 2 | Drag that same file onto the app window instead | Same restore as step 1 |
| 3 | Generate in NAI mode with local post-process **off**. Take the file out of the gallery folder and upload it to novelai.net (img2img or vibe transfer) | The site accepts it and reads its own metadata back |
| 4 | Copy that same gallery image from inside the app, paste into any image editor | A PNG arrives, not a blank or a re-encode |
| 5 | Ctrl+V that gallery PNG back into the app | Settings restore. Sampler and noise schedule land in the NovelAI panel, and the ComfyUI sampler dropdown is untouched |
| 6 | Generate in NAI mode with local post-process **on**, then upload that file to novelai.net | The site does **not** recognise it as its own. Reimporting it into the app still restores the settings and still reads as NovelAI |
| 7 | Paste a NovelAI image with two or more characters | The character list comes back with each prompt and position |
| 8 | Browser mode (LAN or `--server`). Repeat step 1 | Same restore, via the client-side reader |
| 9 | Regression: paste a normal ComfyUI or SwarmUI PNG in ComfyUI mode | Unchanged from before this change |

**Do not skip:** 3, 6, 8.

**Result: 1, 5, 7, 9 pass. In browser mode 8-1, 8-5 and 8-7 pass. 2, 3, 4, 8-2,
8-3 and 8-4 fail; 6 and 8-6 are blocked behind 3.** The follow-up entry above
records what each failure turned out to be.

### 2026-08-23 - Style fragment weights in NovelAI mode (PR #618)

**Reported by:** Phase F follow-up step 2. An active Artist Style showed up as
`(artist_tag:1)`, which is A1111/ComfyUI weight syntax, not NovelAI's.

The outgoing request was already correct. `novelai::prompt_syntax::to_novelai()`
runs on `positive_prompt` in `build_request()` and rewrites `(tag:w)` into
`w::tag::`, dropping the weight entirely when it is exactly 1. So NovelAI
received the bare `artist_tag`. What was visible was the pre-conversion prompt
that the app stores and displays, not the payload.

The `(tag:1)` wrapper was still worth removing at the source.
`styles.buildPromptFragment()` now writes a weight of exactly 1 as a bare tag.
`(tag:1)` and `tag` render identically on every backend, so nothing changes in
ComfyUI, but the stored prompt stops carrying syntax the user never typed, and
`mergeTagPrompts()` can now dedupe a style's artist against the same tag typed
by hand (it compares whole tag strings, so `(artist:1)` and `artist` used to
both survive).

Rust regression tests were added to `prompt_syntax.rs` pinning the shapes the
style store can emit, including a tag with escaped Danbooru parentheses.

**Testing required: yes,** small.

| # | Step | Expected |
|---|------|----------|
| 1 | NovelAI mode, activate a style whose artist weight is 1, generate | The saved metadata prompt shows the bare `artist_tag`, no `(artist_tag:1)` |
| 2 | Same style but set the artist weight to 1.2, generate | Metadata shows `(artist_tag:1.2)`; the image is visibly weighted |
| 3 | Type the same artist tag by hand in the prompt box with that style active, generate | The tag appears once, not twice |
| 4 | ComfyUI checkpoint, style active at weight 1, generate | Unchanged output from before this fix |

**Do not skip:** 1 and 3.

**Result: pass, all four.** Step 2's `(artist_tag:1.2)` in the lightbox is
correct and not a leak. Image metadata is written from `GenerationParams`, the
app's canonical backend-neutral prompt, which is always ComfyUI syntax. The
NovelAI rewrite happens later, in `build_request()`, and is not written back to
`params`. That is deliberate: loading settings from a gallery image puts the
metadata prompt straight back into the prompt box, which expects ComfyUI
syntax, so a NovelAI-syntax metadata prompt would round-trip through
`translateNaiWeightSyntax()` and come back as `(artist_tag:1.2)` anyway.

The one thing this costs is that the metadata prompt cannot be pasted into
NovelAI's own site and keep its weights. That applies to every weighted tag,
not just style tags, and predates this change.

### 2026-08-23 - Phase F follow-up: styles leaked `@` into NovelAI prompts (PR #618)

**Found by:** Phase F step 6. The style editor still showed `@artist` while in
NovelAI mode. Chasing it turned up two bugs, one cosmetic and one that changed
the generated image.

- The artist list in the style editor hardcoded the `@` in its template, so it
  rendered `@name` no matter what was stored. Cosmetic only. It now uses
  `animaArtistTagPrefix`, so it shows the form that will actually be sent.
- `styles.buildPromptFragment()` emitted the stored tag verbatim. A style built
  while an Anima checkpoint was selected stores `@artist`, so activating that
  same style in NovelAI mode put `@artist` straight into the NovelAI prompt,
  where `@` is the prompt-chunk reference sigil. It now takes a `stripSigil`
  flag that `toParams()` sets from `isNovelAi`. The flag is passed in rather
  than read from the store, because `generation` already imports `styles` and
  the reverse would be a cycle.

`animaArtistTagPrefix` now excludes NovelAI explicitly instead of relying on
the family test. A NovelAI model id is not a safetensors file, so no family
metadata is ever resolved for it, and leaning on `isAnima` alone would have
depended on that clearing having happened.

**Testing required: yes,** but short.

| # | Step | Expected |
|---|------|----------|
| 1 | Anima checkpoint, create a style, add an artist. Switch to NovelAI mode and reopen that style | The artist row shows the bare name, no `@` |
| 2 | With that style active in NovelAI mode, generate | The artist tag reaches NovelAI bare. No `@artist` in the request or the saved metadata |
| 3 | Switch back to the Anima checkpoint with the same style still active, generate | `@artist` is back in the prompt, unchanged from before this fix |
| 4 | Non-Anima ComfyUI checkpoint with a style whose artists are stored bare, generate | Still bare. No `@` is added |

**Do not skip:** 2 and 3. Step 2 is the leak itself, step 3 proves the fix did
not break Anima.

### 2026-08-23 - Phase F: artist tag sigil centralised (PR #618)

**Changed:** The `@` on an artist tag is now decided in one place. The new
`src/lib/utils/artistTag.ts` holds the pure string work, and
`generation.artistTagPrefix` / `formatArtistTag()` decide the sigil for the
current mode: `@` in ComfyUI mode, bare in NovelAI mode. Insertion, clipboard
copy, duplicate detection, toggle-off and replace now all read the same rule.
The saved-style form keeps its own narrower rule as
`generation.animaArtistTagPrefix`, because only Anima checkpoints were trained
on `@artist`.

**Fixed:** In NovelAI mode artist insert could only ever add. Duplicate
detection, toggle-off and replace all tested `startsWith("@")`, which is never
true when there is no sigil. Without a sigil an artist tag is indistinguishable
from any other danbooru tag, so the artist index is what identifies one now. If
the index has not loaded the code adds rather than guessing, so nothing gets
silently eaten.

**Testing required: yes.** ComfyUI behaviour is meant to be byte-identical, so
half of this pass is a no-regression check.

| # | Step | Expected |
|---|------|----------|
| 1 | NovelAI mode, empty prompt, click an artist in the artist gallery | Tag inserted bare, no `@` |
| 2 | NovelAI mode, click that same artist again | Tag is removed (toggle off). Before this change it was added a second time |
| 3 | NovelAI mode, with one artist in the prompt, click a different artist | The replace/add modal appears. Replace swaps the artist, Add keeps both |
| 4 | NovelAI mode, use the copy-tag button on a gallery card and in the lightbox | The clipboard holds the bare tag |
| 5 | ComfyUI mode on any non-Anima checkpoint, repeat steps 1 to 4 | `@tag` everywhere, exactly as before this change |
| 6 | Anima checkpoint, Style editor, add an artist. Then switch to a non-Anima checkpoint and add one | Anima stores `@tag`, non-Anima stores the bare name |
| 7 | NovelAI mode, prompt containing an artist tag, run Interrogate and choose Replace | The artist tag survives the replace |
| 8 | NovelAI mode, restart the app and click an artist before the index finishes loading | The tag is added, nothing is removed or replaced |

**Do not skip:** 2 and 5. Step 2 is the bug this phase existed to fix, and
step 5 is the regression guard for every existing ComfyUI user.

**Result: steps 1 to 5 and 7 pass.** Step 6 found a real bug, fixed in the
entry above. Step 8 behaves as designed: clicks that land before the artist
index has loaded each add a copy, then the first click after it loads
removes every copy at once. That is the toggle path doing its job once it
can identify the tag, and it self-heals, so it is accepted rather than
fixed.

### 2026-08-23 - Normalize strengths moves client side (PR #618)

**Fixed:** Normalize strengths did nothing. The checkbox drove
`normalize_reference_strength_multiple`, which NovelAI's team confirmed is
frontend logic that the backend ignores. `normalize_strengths()` in
`payload.rs` now scales the strengths here, just before the request is built.
The flag is still sent for parity with NovelAI's own client. See section 2.10.

**Testing required: yes.** Small, but this is the third attempt at this
checkbox and the first two looked fine from the outside.

| # | Step | Expected |
|---|------|----------|
| 1 | Fix the seed, add two vibes at Strength 1.0 each, generate, tick Normalize strengths, generate again | The two images differ. The log reads `strengths [1.0,1.0]` then `strengths [0.5,0.5]` |
| 2 | Untick it and generate a third time | The image matches the first one exactly |
| 3 | With the box ticked, set both vibes to 0.5 and generate, then set them to 1.0 and generate | Both give the same image, because both normalise to 0.5 and 0.5 |
| 4 | With the box ticked, drag a Strength slider | The slider still shows the raw value; only the log line shows the scaled one |
| 5 | One vibe at 0.6, box ticked, generate | The log reads `strengths [1.0]` |
| 6 | Both vibes at 0.0, box ticked, generate | No crash and no `null` in the request; the log reads `strengths [0.0,0.0]` |

**Do not skip:** 1 and 2. That pair is the whole fix, and step 2 is what
proves the change is the normalisation rather than drift.

**Result: pass.** Steps 1 and 2 confirmed. Same seed, two vibes, images
visibly distinct, and the log reads `strengths [1.0,1.0], normalize false`
then `strengths [0.5,0.5], normalize true`. The backend agrees with the UI.
Remaining steps not run and not needed.

### 2026-08-23 - Vibe tokens persist, normalize strengths (PR #618)

**Shipped:** two follow-ups to the vibe transfer fix.

- **The `.naiv4vibe` token now survives a restart.** The backend emits
  `novelai:vibes_encoded` after an encode pass, the frontend stores the token
  next to the image it came from, and the pair it was minted for (model and
  Information extracted) travels with it. A green **Encoded** badge marks a
  vibe that will cost nothing, and it clears the moment the model or the
  extraction level moves, because at that point the token is stale and the
  next generation pays 2 Anlas for a fresh one. See section 2.10.
- **Normalize strengths.** A checkbox under the vibe list, shown once there is
  at least one vibe. It drives `normalize_reference_strength_multiple`, which
  was wired end to end in Rust but had no way to be turned on. NovelAI's own
  client offers the same option.

**Testing required: yes.**

| # | Step | Expected |
|---|------|----------|
| 1 | Add a vibe image, note the Anlas balance, generate | The vibe gets a green Encoded badge; balance drops by the generation cost plus 2 |
| 2 | Generate again without touching anything | Still badged, no extra 2 Anlas |
| 3 | Restart the app | The vibe is still there and still badged |
| 4 | Generate after that restart | Works, and **no** 2 Anlas is charged this time |
| 5 | Move that vibe's Information extracted slider | The badge disappears immediately |
| 6 | Generate | 2 Anlas is charged and the badge comes back |
| 7 | Switch the model from V4.5 Full to V4 Full | The badge disappears without touching the sliders |
| 8 | Switch back to V4.5 Full | The badge returns, because that token was never thrown away |
| 9 | Move only the Strength slider | The badge stays on, and the next generation charges no encode |
| 10 | Fix the seed, add two vibes at 1.0 and 1.0, generate, then tick Normalize strengths and generate again | Superseded: see the entry above. As shipped here the two images matched, because the flag was inert |
| 11 | Restart with the checkbox ticked | It is still ticked |
| 12 | Remove the last vibe | The Normalize strengths checkbox disappears |
| 13 | Switch UI language | The Encoded badge and the Normalize strengths label and tooltip are translated |

Normalising happens on NovelAI's side, so the Strength sliders keep their
raw values and nothing moves in the UI. `log_vibe_summary()` in
`novelai/mod.rs` logs one line per vibe-carrying request giving the reference
count, the strengths and the flag, and that is the only direct confirmation
the request carried it. It reads the built request body rather than the
params on purpose: the pre-flight validation build in `commands::novelai`
would otherwise double every line, and the tokens themselves are never
logged.

Step 10 could not pass as written, which is what the next entry fixes. Note
also that with two vibes the obvious A/B is a trap, because normalising 0.5
and 0.5 is a no-op and normalising 0.1 and 0.1 lands on exactly the 0.5 and
0.5 case, so a working normalisation and a dropped one both predict identical
images. Only strengths that do not sum to 1 and do not halve into another
tested pair, such as 1.0 and 1.0, can tell the two apart.

**Do not skip:** 3, 4, 5, 7. Those are the persistence itself and the two ways
a token goes stale, which is the only way the badge can lie.
**Low-risk, skip if short on time:** 9, 12, 13.

**Result, 2026-08-23:** 1 to 9 and 11 to 13 pass. Step 10 was a null result,
traced to NovelAI ignoring the flag and fixed in the entry above.

### 2026-08-23 - V4 vibe transfer fix (PR #618)

**Fixed:** vibe transfer sent the raw reference image, which is the V3 request
shape. Every V4 and V4.5 generation with a vibe attached failed with an opaque
500. Reference images now go through `/ai/encode-vibe` first.

**Testing required: yes. Done 2026-08-23: all nine steps pass on both V4.5
Full and V4 Full.** This also unblocked the Phase E checklist below, which
could not be run past step 7.

| # | Step | Expected |
|---|------|----------|
| 1 | Note the Anlas balance, then generate on V4.5 Full with one Vibe Transfer image | An image comes back instead of an error |
| 2 | Check the balance again | Down by the generation cost plus 2 Anlas for the encode |
| 3 | Generate again without touching the vibe | Works, and this time no extra 2 Anlas is spent |
| 4 | Move the vibe's Information extracted slider, generate | Another 2 Anlas is spent, and the result visibly changes |
| 5 | Move only the Strength slider, generate | No extra 2 Anlas |
| 6 | Add a second vibe image, generate | Both influence the result; 2 Anlas charged for the new one only |
| 7 | Restart the app, generate with the same vibe | Works; 2 Anlas is charged again (superseded: tokens now persist, see the entry above) |
| 8 | Generate on V4 Full with a vibe | Works the same way |
| 9 | Remove all vibes, generate | Normal generation, no encode charge |

**Do not skip:** 1, 3. Those are the fix itself and the cache that keeps it
from re-billing.
**Low-risk, skip if short on time:** 5, 7, 9.

### 2026-08-23 - Phase E: the NovelAI panel (PR #618)

**Testing required: yes.**

| # | Step | Expected |
|---|------|----------|
| 1 | Select a NovelAI model | A "NovelAI" section appears on the right; ControlNet and Style Transfer sections are gone |
| 2 | Switch back to a local model | The NovelAI section disappears, ControlNet and Style Transfer are back |
| 3 | In NovelAI mode, open the model/LoRA area | No LoRA list, no VAE picker |
| 4 | Add a character, type a prompt, generate | The character prompt visibly affects the result |
| 5 | Turn on "Place characters on a grid", pick a corner cell, generate | The character lands in roughly that part of the frame |
| 6 | Add two characters with clearly different descriptions | They stay distinct rather than blending |
| 7 | Add a Vibe Transfer image, then add a Precise Reference image | The vibe list empties and dims; only the reference survives |
| 8 | Do the reverse (reference first, then vibe) | The reference list empties and dims |
| 9 | Select V5 (or whichever model lacks them) | Both reference panels show the "not supported" note instead of controls |
| 10 | Set undesired-content strength off 1.00 | The amber 30-percent warning appears |
| 11 | Look at the generate button in NovelAI mode | An Anlas estimate badge is shown; it moves when you change size or steps |
| 12 | With Opus, at 1024x1024 and 28 steps or fewer | The badge reflects the first sample being free |
| 13 | Switch to img2img or inpainting in NovelAI mode | Strength and Noise appear in the NovelAI panel; the ComfyUI denoise slider is gone |
| 14 | Switch to inpainting | "Keep the area outside the mask" appears; Differential Diffusion and the grow-mask slider are gone |
| 15 | Turn on Local post-processing without picking a checkpoint | Amber "pick a checkpoint" warning |
| 16 | Pick a checkpoint but leave Upscale and Face Fix off | Amber "nothing to do" warning |
| 17 | Enable Face Fix, generate on NovelAI | The image comes back face-fixed, and no extra Anlas is spent |
| 18 | Collapse the NovelAI section, restart the app | It is still collapsed |
| 19 | Switch UI language | Every label in the NovelAI panel is translated |

**Do not skip:** 1, 7, 11, 17. Those cover the section wiring, the exclusivity
rule, the cost estimate and the free local pass.
**Low-risk, skip if short on time:** 6, 18, 19.

### 2026-09-06 - Text: lettering, import toggles, img2img controls under the upload

Three fixes from one bug report.

- **A `Text:` block reached NovelAI as `Text:, Mumei`.** `toParams` ran every
  backend's prompt through `sanitizePromptForSend`, which folds newlines into
  `, `. NovelAI reads the prompt line by line: the `Text:` line opens the
  lettering block and a blank line separates one rendered string from the next,
  so the fold produced `..., Text:, Mumei` and NovelAI rendered the comma. The
  sanitizer now takes `keepNewlines`, set on the NovelAI path only: `BREAK`
  stripping and comma-run cleanup still run per line, but the line structure
  survives and runs of blank lines collapse to one. (Incomplete: the merge
  step after the sanitizer flattened the prompt again whenever a style or
  chunk was active. See 2026-09-07, "The comma before Text: was still there".)
- **Quality tags kept switching off and the UC preset kept landing on Heavy.**
  Both NovelAI PNG readers (`novelaiPngMetadata.ts` and `novelai/metadata.rs`)
  stamped `mooshie_novelai_quality_toggle=false` and `mooshie_novelai_uc_preset=0`
  on every NovelAI image, and `0` is Heavy, not None. The import dialog opens for
  any NovelAI PNG dropped or pasted, including the app's own gallery output
  (saved byte-for-byte with its chunks), with Settings ticked by default, so each
  import wrote those two values over the panel and persisted them. The readers
  now report the `qualityToggle` and `ucPreset` the image actually ran with, and
  leave both unset when the Comment lacks them. Clean imports strip NovelAI's
  quality filler from the prompt; an un-clean prompt import is the only case
  that still turns the quality toggle off (and an un-clean UC import sets the
  preset to None), because that is the case where the folded-in stack would be
  sent twice.
- **Strength and noise moved out of the NovelAI panel.** They render in
  `NovelAiImageSettings.svelte` directly under the image upload, in the slot the
  ComfyUI denoise slider uses, along with the inpainting paste-back switch.

**Testing required: yes.** Steps 1 and 3 are the ones that cannot be inferred
from the code.

| # | Step | Expected |
|---|------|----------|
| 1 | In NovelAI mode, end the prompt with `Text:` on its own line and `Mumei` on the next, generate | The lettering reads `Mumei` with no leading comma |
| 2 | Put two strings in the Text: block separated by a blank line | Both render as separate strings |
| 3 | Tick Quality tags, set UC preset to Light, then paste one of your own NovelAI gallery PNGs and import with Settings ticked | Quality tags stays ticked and the preset stays Light (the image recorded them that way) |
| 4 | Import a NovelAI PNG made with the preset on None | The preset lands on None, not Heavy |
| 5 | Import with Clean off and Prompt ticked | Quality tags switches off; the prompt keeps its full quality stack |
| 6 | Switch to img2img in NovelAI mode | Strength and Noise sit under the image upload; the NovelAI panel no longer shows them |
| 7 | Switch to inpainting in NovelAI mode | "Keep the area outside the mask" appears under the upload too |
| 8 | Switch to a local model in img2img | The denoise slider is back in the same slot |

**Do not skip:** 1, 3.
**Low-risk, skip if short on time:** 2, 7, 8.

### 2026-09-06 - Imported images set the dimensions through their ratio, and NovelAI mode accepts any aspect ratio again

**Requested by:** the user: "sometimes when i2i-ing an image in NAI mode, it
will visually apply the aspect ratio by making the correct button be
highlighted, but the actual resolution is still what it previously was", then
"we overcompensated with the aspect ratio restrictions, please restore the
ability to set any aspect ratio but keep preventing images from setting the
aspect ratio to the resolution and force them to use the lowest multiple of
whatever NAI uses in NAI mode".

**What was wrong.** The 2026-09-05 change left the two halves of the
Dimensions panel disagreeing. An import moved the ratio readout, and with it
the highlighted preset, to the image's shape, but never recomputed width and
height, so 2:3 lit up while the request stayed 1024x1024. Separately, limiting
NovelAI mode to five shapes went further than wanted: the API takes any size
on its 64 grid.

**What changed.**

- An import now applies its ratio the way clicking the matching preset does:
  width and height are recomputed at the current side length. The raw pixel
  size is still never copied. In NovelAI mode `dimsUnderArea` picks the
  largest 64-grid pair that stays at or under the side length's area, so a
  portrait image at side 1024 gives 832x1216, never 832x1280. Inpainting is
  skipped (the canvas must equal the image) and a locked resolution is left
  alone entirely, readout included, so the highlight can never disagree with
  the request.
- The NovelAI-only preset list, the commit-time snap of typed ratios and the
  nearest-NovelAI-shape inference are gone. All eight presets show on every
  backend, any ratio can be typed, and inference is identical on both: exact
  preset, then nearest preset within the 0.04 tolerance, then the reduced
  fraction. `NOVELAI_ASPECT_RATIOS` and `nearestNovelAiAspect` were deleted
  from `novelaiModels.ts`.
- Still NovelAI-specific: the 64px grid, the round-down area rule, and the
  store's snap to 64 when a NovelAI model is selected.

This supersedes steps 2 and 7 of the first 2026-09-05 table and steps 3 to 6
and 8 of the second.

**Testing required: yes.** 1 and 4 are the reported problems.

| # | Step | Expected |
|---|------|----------|
| 1 | NAI mode, 1024x1024, img2img. Browse a 1024x1536 image | 2:3 highlights and the resolution reads 832x1216. Generation returns 832x1216 |
| 2 | NAI mode, 1024x1024. Load a 1920x1080 image | 16:9 highlights, resolution 1344x768 (under 1 MP, Opus-free on 28 steps) |
| 3 | NAI mode. Load a 1000x1400 image (no preset within tolerance) | Ratio reads 5 : 7, resolution 832x1216 (largest 64-grid pair under the area), nothing off the 64 grid |
| 4 | NAI mode. Look at the preset row, then type 4 and 3 into the ratio fields and tab out | All eight buttons are present. The ratio stays 4 : 3 and the resolution follows it on the 64 grid |
| 5 | NAI mode, lock the resolution, load a landscape image | Nothing changes: not the resolution, not the ratio readout, not the highlight |
| 6 | NAI mode, inpainting. Load an image | Width and height equal the image's exact size, as before |
| 7 | ComfyUI backend, 1024x1024. Load a 1216x832 image | Reads 3 : 2, resolution recomputed to 3:2 at side 1024 on the 8 grid |
| 8 | ComfyUI backend at 21:9, switch to a NovelAI model | Ratio still reads 21 : 9, dimensions only snap to the 64 grid |

### 2026-09-07 - Enhance for V5 follows V5 Full / Curated prompting

**Requested by:** the user: make the existing Enhance for V5 path work like
the V5 Full and V5 Curated prompting specs (hybrid tags + NL, custom UC only,
no quality stacks, digit-suffix artist spans).

**What was wrong.** The rewrite asked for a quota of emphasised tags and a
ten-to-thirty-item UC list, so the model padded both. Quality filler was a
short list checked only in BASE, digit-suffix artist spans were described in
the spec but never reordered, and a leading `1girl` in a character box cost a
retry instead of being repaired. The result did not look like a paste-ready
V5 pack.

**What changed.**

- The system prompt is hybrid: tags lock identity, natural language owns
  camera, layout and mood. Default complexity is `high complexity`. Emphasis
  is for locking or killing a motif, not a quota. UC is custom motif only
  and may be empty when the preset is on. Quality / aesthetic filler is
  forbidden in every field. Explicit ideas keep real Danbooru tags; the
  rewrite does not sanitize them and does not invent them.
- The normalizer now does the work the spec already promised: digit-suffix
  names go first inside `n::...::` spans (trailing comma when every token
  still ends in a digit), quality filler and preset quality-UC junk are
  stripped, em/en dashes in prompt fields become commas, and a box that
  starts `1girl` / `Character 1` is rewritten to `girl` / stripped. `Text:`
  lettering is left alone.
- Cached self-authored notes are invalidated (`SKILL_VERSION` 5) because
  the job they were written for changed.

**Where nothing changed.** The modal, the review gate, reference images, and
the language select are untouched. Settings (steps, guidance, sampler) stay
on the panel; the rewrite still returns labelled fields only.

**Testing required: yes.** The LLM half cannot be asserted automatically.

| # | Step | Expected |
|---|------|----------|
| 1 | V5 Curated, Enhance for V5, `a girl standing in the rain at night, neon signs` | Review BASE is a tag line plus 1-3 NL sentences, includes `high complexity`, no `masterpiece` / `best quality` / `very aesthetic`. UC is short or empty, no `lowres` / `worst quality` |
| 2 | Same idea on V5 Full | Review subtitle says V5 Full. NL body may be longer. Still no quality stack |
| 3 | Instruction that is explicit | Real Danbooru tags in BASE/CHAR, not euphemisms |
| 4 | `1.2::rain, as109::` in a rewrite that keeps that artist span | Applied BASE has `1.2::as109, rain::` |
| 5 | First enhance after this change, same backend as before | Skill authoring runs once (notes cache miss), then later rewrites skip it |

### 2026-09-07 - The comma before Text: was still there

**Requested by:** the user: the 2026-09-06 fix did not take, the lettering
still rendered with a leading comma.

**What was wrong.** The 2026-09-06 change fixed `sanitizePromptForSend`, and
that step does keep the newlines now. The flattening happened one step later.
`toParams` merges system fragments into the prompt with `mergeTagPrompts`:
the style preset's positive and negative tags, the active Artist Styles
fragment, and a Prompt Chunk's prepend and append. That helper splits the
whole prompt on commas, dedupes, and rejoins with ", ". A NovelAI prompt laid
out the normal way, one tag line ending in a comma and then `Text:` on the
next line, came out as `1girl, rain, Text:, Mumei`. It ran whenever any of
those fragments was non-empty, even when the dedupe added nothing, which is
why the bug looked intermittent: it followed the Artist Style or chunk, not
the prompt. The gallery PNGs confirmed it: the sent prompt had every
comma-terminated line joined with ", " and the `Text:` label mid-line, while
the character captions, which never pass through the merge, kept their
newlines.

Two smaller flatteners sat next to it. Toggling an artist tag off from the
artist gallery (or replacing one) rebuilt the prompt box with `join(", ")`,
and the Transparent BG toggle appended its tag after a user-written `Text:`
block, so the tag became lettering.

**What changed.**

- `mergeNovelAiTags` in `promptSanitize.ts` merges a fragment without
  re-tokenizing the prompt: it splits off the `Text:` block, dedupes the new
  tags against the head (case-insensitive, split on commas and newlines),
  splices them in before or after the head, and reattaches the block with
  its original newline. It returns the prompt untouched when nothing new is
  left. Tags appended after a prose line that ends in a period start a new
  line instead of joining the sentence.
- `generation.svelte.ts` routes all five merge sites through
  `mergeIntoPrompt`, which picks `mergeNovelAiTags` in NovelAI mode and the
  old `mergeTagPrompts` elsewhere. ComfyUI prompts are unchanged.
- `artistInsert.remove` and `apply("replace")` use `filterPromptTags`, which
  rewrites only the lines that hold the dropped tag and leaves every other
  line, blank lines included, byte for byte.
- `payload.rs` gained a last-stop normaliser, `text_block_on_own_line`: a
  `Text:` label that arrives after a comma on the same line is moved onto its
  own line, and `with_transparency` now inserts its tag in front of a
  user-written `Text:` block instead of after it. Both have `#[test]`s.

**Testing required: yes.** The Rust tests cover the payload; the store-level
merge can only be seen end to end.

| # | Step | Expected |
|---|------|----------|
| 1 | NovelAI V5, activate an Artist Style (or a Prompt Chunk with an append). Prompt: `1girl, rain,` newline `Text:` newline `Mumei`. Generate | Lettering reads `Mumei`, no comma. The PNG Comment `prompt` has `rain, <style tags>` then a newline before `Text:` |
| 2 | Same prompt, no style or chunk active | Same result (the 2026-09-06 path) |
| 3 | Prose line ending in a period before the `Text:` block, style active | Style tags land on their own line after the sentence, `Text:` still last |
| 4 | Transparent BG on, prompt ends with a `Text:` block | Image is transparent, lettering has no `2.1::transparent background::` in it |
| 5 | Prompt with an artist tag on line 1 and a `Text:` block below, toggle that artist off in the artist gallery | Line 1 loses the tag, every other line (and the blank line in the block) is unchanged |
| 6 | Local model (ComfyUI), style active, multi-line prompt | Sent prompt is the flat comma list it always was |

**Do not skip:** 1, 4.
**Low-risk, skip if short on time:** 3, 6.

### 2026-09-07 - Style Creator

**Requested by:** Mooshie

Finding artist combinations meant typing tags into the prompt box and
generating one at a time. The Style Creator does the search: it draws random
artist combinations from the Artists index, generates two of them on the same
seed, puts the images side by side, and saves the one you pick as an Artist
Style with that image as its thumbnail.

An anchor row holds zero or more artists you always want in the mix, typed by
hand or loaded from a saved style, so a round can compare "my style" against
"my style plus one more". Combinations are remembered order-insensitively, and
every saved style is blocked too, so nothing is offered twice.

**What changed.**

- New bottom-panel tab, Style Creator, in both ComfyUI and NovelAI modes. It
  loads the same artist index the Artists tab uses.
- New store `styleCreator.svelte.ts` owns the controls, the persisted
  combination history, the draw, the round, and the pick/skip flow. Storage key
  `mooshieui.styleCreator.v1`. The draw is pure random. No LLM is involved.
- `toParams()` gained `extraPositive`, `skipActiveStyles` and `seed` options,
  so a round can pin one seed across both cards and keep the user's active
  styles out of the comparison.
- `styles.svelte.ts` exports `fragmentForStyles()` and `bakedArtistWeight()`;
  `buildPromptFragment()` now delegates to the first of them.
- The Style Editor gained "Add from style", which merges another saved style's
  artists at their baked weights, skipping ones already present.
- The Generate button's Anlas estimate moved into
  `utils/novelaiCurrentCost.ts`, where the panel's per-round badge reuses it.
- NovelAI has a "Two per round" toggle, on by default. Switched off, a round
  is a single card, which halves the Anlas.

**Testing required: yes.** The draw, the history keys and the seed pinning can
only be seen end to end.

| # | Step | Expected |
|---|------|----------|
| 1 | ComfyUI mode, no anchor, count 3: Start. | Two cards fill, each shows three `@` chips, and the sets differ. Pick the left card: the style appears in Artist Styles with those three artists and the card image as thumbnail, the history count rises by two, the next round starts. |
| 2 | Activate that saved style and generate with the round's seed. | The image matches the card. |
| 3 | Skip a round. | Nothing is saved, the history count rises by two. |
| 4 | Vary weights off, Favourites only with exactly two favourites, count 2. | The short-pool note shows, the round runs with one card, and after it is judged the next round ends with the "every combination tried" message. Clear history and Start again: a round runs. |
| 5 | Create a style by hand with the same two favourites, clear history, Start. | The "every combination tried" message, because the saved style blocks it. |
| 6 | One anchor chip, count 1. | The left card shows the anchor alone with the "Anchor only" caption and no name field, the right card shows the anchor plus one. Pick right: a style with both artists is saved. Pick left on the next round: nothing is saved, the history rises by one. |
| 7 | Two anchor chips typed by hand, count 1. | The left card shows two chips, the right card three. Pick right: a three-artist style is saved with every weight at 1. |
| 8 | Load a saved style with non-default weights into the anchor, Start. | The left card chips match the style. Generating with that style active on the round's seed matches the left card. Pick right: the new style keeps the anchor weights, the extra is at 1, and the name was pre-filled with the style name plus the extra. |
| 9 | Favourites only with a single favourite `c`, count 1, anchor loaded from saved style `{a, b}`, and another saved style `{a, b, c}` present: Start. | Ends at once with the "every combination tried" message. Delete the `{a, b, c}` style and Start again: a round runs. |
| 10 | Clear the anchor row and Start. | The round is two random combinations again. |
| 11 | Vary weights on, same two favourites as step 4, count 2. | Rounds keep coming after the first is judged, each chip shows its weight, and no two rounds show the same pair of weights. Pick one: the saved style carries those weights, and generating with it active on the round's seed matches the card. |
| 12 | Pick and edit. | The Style Editor opens on the new style with its artists, weights and thumbnail while the next round generates behind it. Change a weight and close: the Artist Styles tab shows the change. |
| 13 | In the Style Editor, Add from style with another saved style. | Its artists appear at their baked weights, ones already present are skipped, and the select returns to its placeholder. Works from the Styles tab too. |
| 14 | Anchor set with a pinned seed, second round. | It submits one job, not two, and the left card fills immediately. |
| 15 | NovelAI mode, Two per round off. | One card, chips carry no `@`, Pick saves, Skip discards, and the badge shows the one-generation estimate. |
| 16 | NovelAI mode, Two per round on. | The badge doubles and both cards fill. |
| 17 | Stop during generation. | The images still land in the gallery, the panel returns to idle, nothing is saved, and the history count is unchanged. |
| 18 | Disconnect the backend and press Start. | A toast with the classified error, panel idle. |

**Do not skip:** 1, 6, 8, 9, 14, 15.
**Low-risk, skip if short on time:** 3, 10, 16.
### 2026-09-07 - Enhance left the old character box behind

**Reported by:** the user, in one line: enhance "sometimes duplicates
characters if I prompt 2 characters but then use enhance to make a new image
to only prompt 1 instead of deleting the old unused character slot".

**What was wrong.** Three things, one on top of the other.

- `apply()` in `naiEnhance.svelte.ts` only wrote the rows it was given, and
  the modal built one row per returned `CHAR` block. With two boxes open and
  one block back, box two had no row at all: it was not in the diff, it was
  never cleared, and it went into the payload next to a base prompt written
  for a single character. That is the extra character the user saw.
- `naiPrompt.ts` told the model "The user has N character boxes open. Return
  at least that many CHAR blocks." Asked for a one character scene with two
  boxes open, the model padded, and padding usually came back as a near copy
  of the character it had just written. That is why the extra one looked like
  a duplicate rather than a leftover. The edit path had no wording at all for
  taking a character out.
- `naiParse.ts` dropped empty `CHAR` blocks with a plain `!== ""` filter,
  which closes the gap and shifts every later block onto the wrong box, since
  `targetIndex` is just the array position.

**What changed.**

- `NaiEnhanceCharacterRow` gained `targetIndex` (which box the row writes to,
  null for a character the rewrite invented) and `removes` (the box the
  rewrite dropped). The modal now emits a removal row for every filled box
  past the end of the returned cast: `before -> (empty)`, labelled removed,
  ticked by default. Unticking it keeps the box.
- `apply()` collects deletions into a set and filters after the writes, so
  every `targetIndex` still points at the box it was built against while the
  writes run. `undo()` needed no change: it restores the whole snapshotted
  `characters` array, deletions included.
- The prompt rules now say the count follows the scene. The no-existing path
  asks for one block per character the idea calls for and forbids padding;
  the edit path says a character the instruction takes out is removed by
  leaving its block out, renumbered from `CHAR 1`, never blanked and never
  replaced by a repeat of another character.
- `naiParse.ts` treats `(empty)`, `none`, `n/a`, `blank`, `removed` and
  `deleted` as blanks as well as the empty string, since a model told to
  return every field will echo the `(empty)` marker the edit turn wrote.
  `unchanged` is deliberately not on that list: a model writing it is asking
  to keep the box, and reading it as a blank would delete what it meant to
  protect.

**Testing required: yes.** The bug is entirely in TypeScript and Svelte and
this repo has no frontend test framework, so it is hand-tested. `npm run
build`, `npm run check:i18n` and `npm run check` are clean (`check` still
reports its four pre-existing errors, none in these files).

| # | Step | Expected |
|---|------|----------|
| 1 | V5 checkpoint, fill two character boxes, Enhance for V5, ask for a scene with one character | The review lists CHAR 1 as a normal diff and CHAR 2 as a ticked row reading `before -> (empty)` with a removed chip |
| 2 | Press Apply | One character box is left, holding the rewritten text. The base prompt describes one character |
| 3 | Press Undo inside the 10s window | Both boxes come back with their original text |
| 4 | Same as 1, but untick the CHAR 2 removal row before Apply | Box two survives untouched |
| 5 | Two boxes, ask for a two character scene | No removal rows. Both boxes are written in place, box two still means the same character |
| 6 | Two boxes, the second one empty, ask for one character | No removal row for the blank box. It is left alone |
| 7 | One box, ask for a three character scene | Box one is written, two rows are labelled new, Apply appends two boxes (capped at the checkpoint's limit) |
| 8 | Enhance with an instruction that removes a character ("drop the second girl") | Same as 1: a removal row, not a blanked box and not a repeat of character one |

**Do not skip:** 1, 2, 3, 4.
**Low-risk, skip if short on time:** 6, 7.

### 2026-09-08 - Character Reference always 400'd (issue #665)

**Reported by:** neopawlitans, on v2.2.7: any generation with a Character
Reference image on `nai-diffusion-4-5-full` failed with
`API error (400): Error encoding v4 director references: non-200 response:
400`. The feature had never worked; it shipped broken in PR #618 and survived
to v2.2.7, because the Phase E checklist only tested the vibe-vs-reference
exclusivity UI and never ran a generation with a reference attached.

**What was wrong.** Three things, all in the request.

- `fileToNovelAiBase64()` downscales the longest side to 1024 and keeps the
  source ratio, so a reference reached NovelAI at whatever shape the user
  picked. Their encoder accepts `1024x1536`, `1536x1024` and `1472x1472` and
  refuses everything else. This alone is the 400 in the report.
- `director_reference_secondary_strength_values` was never sent. The API wants
  five length-matched director arrays and rejects the request when one is
  missing, so even a correctly sized image would have failed.
- The second slider was bound to `information_extracted` and sent as
  `director_reference_information_extracted`, which is the vibe-transfer
  control. Character reference has no such knob: NovelAI's client pins that
  field to 1 and exposes Fidelity instead.

**What changed.**

- New `src-tauri/src/novelai/reference_canvas.rs` letterboxes each reference
  onto the closest accepted canvas: aspect preserved, centred, black padding,
  alpha flattened. It runs while the payload is built, so references already
  saved in settings and ones imported from metadata are fixed too, not only
  newly picked files. An image already on an accepted canvas is left alone, and
  one that will not decode is passed through rather than dropped.
- `apply_director_references()` now writes all five arrays, with
  `information_extracted` pinned to 1.0 and
  `secondary_strength_values` as `1 - fidelity`.
- `NovelAiDirectorReference` swaps `information_extracted` for `fidelity` in
  Rust and TypeScript, the slider is relabelled Fidelity with a tooltip, and
  the settings load path fills `strength` and `fidelity` in for references
  saved by older builds so they do not render as `undefined`.

The output canvas is unaffected: this only reshapes the reference image, not
the image being generated.

**Testing required: yes.** `cargo test` covers the canvas maths and the payload
arrays (7 new tests). The generation itself needs a real NovelAI account, so
steps 1 to 5 are hand-tested. `npm run build`, `npm run check` and `cargo
clippy` are clean (`check` still reports its four pre-existing errors, none in
these files).

| # | Step | Expected |
|---|------|----------|
| 1 | Pick `nai-diffusion-4-5-full`, add a Precise Reference image with an odd aspect ratio (a wide crop, a tall crop), generate | The image generates. No 400 |
| 2 | Repeat with a square image and with an already 1024x1536 image | Both generate |
| 3 | Move the Fidelity slider to 0.00 and generate, then to 1.00 and generate | Low fidelity strays from the reference, high fidelity tracks it closely |
| 4 | Move Strength across its range | The reference's influence changes independently of Fidelity |
| 5 | Add two references and generate | Both apply. No 400 |
| 6 | Open a build with a reference saved by v2.2.7, before Fidelity existed | The Fidelity slider reads 1.00, not blank |
| 7 | Import a NovelAI image whose metadata carries a reference, then generate | The reference is picked up and the generation succeeds |
| 8 | Add a Vibe Transfer image while a reference is attached | The reference list empties and dims, as before |
| 9 | Switch UI language | The Fidelity label and its tooltip are translated |

**Do not skip:** 1, 3, 6.
**Low-risk, skip if short on time:** 4, 8, 9.

### 2026-11-13 - NovelAI weight syntax is kept as written

**Reported as.** A prompt imported from a NovelAI image showed `(tag:1.2)`
where the image said `1.2::tag::`, and the request for a way to keep the
NovelAI format, or at least send it to NovelAI correctly.

**What was happening.** Two conversions, both on by default.

- Import: `novelai::metadata` (desktop) and `novelaiPngMetadata.ts` (browser
  mode) rewrote every imported prompt into ComfyUI syntax.
- Send: `toParams()` translated NovelAI syntax into ComfyUI syntax for every
  backend, and `prompt_syntax::to_novelai` translated it back for NovelAI. The
  request did reach NovelAI in NovelAI syntax, but not the same text:
  `1.2::rain, night::` went out as `1.2::rain::, 1.2::night::`, `1.05::tag::`
  as `{tag}`, `1.234::tag::` as `1.23::tag::`, and `-1::hat::` as `-hat`,
  because the frontend pattern did not read the minus sign. That last one
  silently dropped every negative weight in the base prompt and undesired
  content, including the `-1::trait::` spans Enhance for V5 writes. Character
  boxes were never translated, so they were unaffected.

**What changed.**

- Imports keep the syntax NovelAI wrote, in every prompt field.
- In NovelAI mode `toParams()` sends the base prompt and undesired content as
  written. `to_novelai` still converts A1111 and InvokeAI weights, and leaves
  NovelAI syntax alone. The translators moved out of the generation store into
  `src/lib/utils/promptWeightSyntax.ts`.
- The two places a NovelAI request's prompt is read as ComfyUI syntax now
  translate it themselves with `prompt_syntax::from_novelai`: the local refine
  pass (`upscale_standalone::build_params`) and the face-detail tag extraction
  (`face_detail.rs`).
- Negative weights survive the NovelAI to ComfyUI translation in both copies
  (`-1::hat::` becomes `(hat:-1.00)`), and are highlighted and stepped as one
  weighted tag in the prompt box.
- The weight buttons wrap a plain selection as `1.05::tag::` while a NovelAI
  model is selected, with the comma guard when the text ends in a digit.
- Gallery artist detection strips NovelAI weight markers, since saved prompts
  of NovelAI images now carry them.

No toggle: nothing converts the text in the box any more, so there is nothing
to switch off. Image metadata saved for a NovelAI generation now holds the
prompt in the syntax it was typed in, which reverses the note under
"Style fragment weights in NovelAI mode" above.

**MCP:** no change. `setups::apply` writes the agent's prompt into
`positive_prompt`, which takes the same two Rust translations.

**Testing required: yes.** `cargo test` (6 new tests) and
`scripts/tests/promptWeightSyntax.test.ts` (13 tests, run by Guardrails) cover
the translation, the import and the buttons. The requests themselves need a
NovelAI account.

| # | Step | Expected |
|---|------|----------|
| 1 | Import an image from novelai.net whose prompt has `1.2::tag::`, `{tag}` and `-1::tag::` | The prompt, undesired content and character boxes show that syntax unchanged |
| 2 | Generate it on the same NovelAI model, then open the result's metadata on novelai.net or re-import it | The prompt matches what was in the box, span for span |
| 3 | NovelAI model, type `(blue hair:1.3)`, generate | The image is weighted; NovelAI's metadata shows `1.3::blue hair::` |
| 4 | NovelAI model with local post-process on, prompt containing `1.2::tag::`, generate | The local pass runs and the result is not visibly affected by literal `::` text |
| 5 | NovelAI model, select a plain tag, press the weight up button | It becomes `1.05::tag::`; pressing down returns the bare tag |
| 6 | Local model, paste the NovelAI prompt from step 1, generate | Generates as before, weights applied |

**Do not skip:** 1, 2.

### 2026-11-17 - Enhance is a chat

**Requested by:** the user: "let's overhaul Enhance V5 and all the other
enhances to just be a straight up chat with the LLM of choosing. What I mean by
this is, instead of opening up a modal where you enter your prompt, a chat with
the LLM opens up and handles all the applying of prompts for you. Workflow is
still the same where it spits out a prompt in the format of the model you
enhanced for (i.e. Anima, NAI, etc) but you can give it feedback or ask it
questions and actually see responses".

**What changed.** The Enhance modal (Enhance for V5, the general Enhance and
Enhance for H3) is replaced by a chat panel docked on the right of the app.
It is not a modal: the prompt box and Generate stay usable while it is open,
and closing it keeps the conversation and any answer still on its way.

- Each flow has its own conversation, which is the persistent Enhance session
  that already existed, so what the panel shows is exactly what goes back to
  the model as history. New chat clears it.
- The model may now talk back. Every Enhance system prompt ends with chat
  rules (`CHAT_CLAUSE` in `utils/enhanceChat.ts`, mirrored as
  `grounding::CHAT_RULES` in Rust for the general Enhance): an answer can start
  with one `<reply>...</reply>` block for the user, and a message that only asks
  a question gets a reply alone with no prompt. The reply is split off before
  the prompt is parsed, validated, retried or tag-repaired, so none of that
  machinery sees prose. A tag upsampler model never gets the rules.
- Every answer joins the conversation as it arrives, not only when applied, so
  feedback on an answer ("make her hair longer") revises the answer the user is
  looking at. Undo no longer takes the exchange out of the session.
- General and H3 answers apply with Replace (and Append for the general one
  when the prompt box has text). V5 answers apply every field with Apply, or
  open the same per-field review as before with Review: checkboxes per field,
  removal rows, overlap chips, Isolate outfits, the opposite-outfit UC and the
  token budget. The panel widens for the review.
- Everything the modal had is in the composer or under Options: reference
  images (upload, paste, gallery, or paste an image into the box) with labels,
  Edit current prompt, Copy existing prompt, Isolate outfits on the current
  prompt, the V5 language, Curate it, Keep artists and minors rule, the general
  Enhance's length and artist tags, and Use memory notes. V5 notes, validator
  problems, canon differences (Keep saved / Use canon redo the answer), the H3
  format warning and idle note show on the answer. The newest answer has Retry.
- Enter sends, Shift+Enter starts a new line, Ctrl+Enter sends without
  generating. Escape closes the panel (or leaves the review). The left edge
  drags to resize, remembered per browser.

The comic page's per-panel Enhance and its V5 drafts stay one-click actions on
the comic page; they write panels in place and were never the modal.

**MCP:** no change. The MCP server has no Enhance tool and never reads the
Enhance sessions.

**Testing required: yes.** `cargo test` (8 new tests in `grounding`) and
`scripts/tests/enhanceChat.test.ts` (6 tests, run by Guardrails) cover the
reply split. The conversation needs a real LLM.

| # | Step | Expected |
|---|------|----------|
| 1 | Any image model, press Enhance, type a scene, Enter | The panel opens on the right; a prompt card arrives, usually with a short reply above it |
| 2 | Type "make it night", Enter | The new prompt revises the last one rather than starting over |
| 3 | Ask "why did you add rim lighting?" | A reply arrives with no prompt card |
| 4 | Press Replace on a prompt card | The prompt box changes, Undo appears under it, the card shows Applied |
| 5 | V5 model with two character boxes, ask for a scene, press Review | The per-field review opens in a wider panel; Apply selected writes the ticked rows |
| 6 | V5, press Apply on an answer | Base, UC and character boxes all change; Undo restores all of them |
| 7 | Switch the model from V5 to a local checkpoint with the panel open | The panel switches to the general conversation; switching back shows the V5 one |
| 8 | Video mode, Enhance, ask for a shot | An H3 format prompt arrives; Replace writes it |
| 9 | Restart the app, open Enhance | The conversation is still there and its answers still apply |

**Do not skip:** 1, 3, 5.

### 2026-11-17 - Enhance chat back in a modal

**Requested by:** the user: "this new enhance is hugely laggy, even when
nothing is on the enhance menu, fix that and restore it back to the modal as a
chat window pls".

**What changed.** The Enhance chat is a modal chat window again
(`EnhanceChatModal.svelte`, was `EnhanceChatPanel.svelte`) instead of a panel
docked over the right of the app. Everything inside it is the same chat.

- The window is centred over a dimmed app, full screen on a phone. The V5
  review widens it to the old modal's width. Escape or a click beside it closes
  it (a click beside the review does not), and the conversation stays.
- Applying an answer (Replace, Append, Apply, or Apply selected in the review)
  closes the window, the way the old modal did, and Undo appears under the
  prompt box. Enhance opens the window again on the same conversation.
- The panel's drag-to-resize, its remembered width, and the switch of
  conversation when the model changed while it was open are gone: the window
  covers the model picker, and each opening picks the conversation from the
  model.
- A session keeps up to 50 exchanges, each a full prompt. The window now
  renders the newest 12 and a "Show earlier messages" button for the rest, so
  opening a long chat stays light.
- The gallery picker for reference images mounts only while picking.
- The chat rules tell the model it is in a chat window opened from the prompt
  box (`CHAT_CLAUSE` and `grounding::CHAT_RULES` changed together).

The lag itself did not reproduce in a browser with a faked backend: opening,
typing and idling cost the same with the panel open as closed. The panel was
the one Enhance surface that stayed on screen over the live app; the modal
shell is the one the old Enhance used without complaints.

**MCP:** no change.

| # | Step | Expected |
|---|------|----------|
| 1 | Press Enhance, type a scene, Enter | A centred chat window opens; the answer arrives in it |
| 2 | Press Replace (or Apply on V5) | The window closes, the prompt box changes, Undo shows |
| 3 | Press Enhance again | The same conversation, newest answer at the bottom, marked Applied |
| 4 | V5 answer, Review | The window widens to the two column review; Apply selected closes it |
| 5 | A chat with more than 12 exchanges | "Show earlier messages" at the top loads 12 more per press |
| 6 | Use the app with the chat open and closed | No stutter typing, scrolling or switching |

**Do not skip:** 1, 2, 6.
