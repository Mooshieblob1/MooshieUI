# Style Reference

Style Reference lets you upload a reference image for ComfyUI txt2img, img2img
or inpainting with a supported model family. Colors, textures, and composition are influenced without replacing
the text prompt. The implementation selects the correct technique for the active
model family automatically.

This is separate from Anima's RFInversion Style Transfer panel, Anima ReStyler
in Image Edit mode, and NovelAI's model-specific Vibe Transfer/Precise Reference.
See the [wiki comparison](https://github.com/Mooshieblob1/MooshieUI/wiki/ControlNet-and-Style-Transfer).

## Supported model families

| Family | Technique | Required custom nodes |
|--------|-----------|-----------------------|
| Flux.1 (flux1d, flux1s, flux1krea) | Flux Redux | None (core ComfyUI) |
| SD1.5 (sd15) | IP-Adapter Plus | ComfyUI_IPAdapter_plus |
| SDXL, Illustrious, Pony (sdxl, illustrious, pony) | IP-Adapter Plus | ComfyUI_IPAdapter_plus |
| Anima (anima) | Anima Reference Adapter v2, SnapRef, or Role Ref KV (character/pose reference), or Art style (style only) | ComfyUI-Anima-Ref-Adapter, SnapRef, or Anima-Role-Ref-KV; Art style is bundled with MooshieUI |
| All other families | Not supported | -- |

Unsupported families show an explanatory hint in the panel. Generation with
style reference enabled on an unsupported family is blocked at the template
validation stage with a clear error message.

## Required model files

### Flux.1 (Flux Redux)

Place files in the paths shown, relative to your ComfyUI root.

**models/style_models/**

- `flux1-redux-dev.safetensors`
  Gated on Hugging Face. Accept the license at
  https://huggingface.co/black-forest-labs/FLUX.1-Redux-dev
  and download the file from that page. Cannot be downloaded directly without
  accepting the license.

**models/clip_vision/**

- `sigclip_vision_patch14_384.safetensors`
  Download from Comfy-Org:
  https://huggingface.co/Comfy-Org/sigclip_vision_384/resolve/main/sigclip_vision_patch14_384.safetensors

### SD1.5 (IP-Adapter Plus)

**models/ipadapter/**

- `ip-adapter-plus_sd15.safetensors`
  Download from h94/IP-Adapter:
  https://huggingface.co/h94/IP-Adapter/resolve/main/models/ip-adapter-plus_sd15.safetensors

**models/clip_vision/**

- `CLIP-ViT-H-14-laion2B-s32B-b79K.safetensors`
  Download from Comfy-Org (already named the way the ComfyUI IP-Adapter
  loader expects):
  https://huggingface.co/Comfy-Org/CLIP-ViT-H-14-laion2B-s32B-b79K_repackaged/resolve/main/split_files/clip_vision/CLIP-ViT-H-14-laion2B-s32B-b79K.safetensors

### SDXL / Illustrious / Pony (IP-Adapter Plus)

**models/ipadapter/**

- `ip-adapter-plus_sdxl_vit-h.safetensors`
  Download from h94/IP-Adapter (sdxl_models folder):
  https://huggingface.co/h94/IP-Adapter/resolve/main/sdxl_models/ip-adapter-plus_sdxl_vit-h.safetensors

**models/clip_vision/**

- `CLIP-ViT-H-14-laion2B-s32B-b79K.safetensors` (same file as SD1.5 above)

### Anima (Anima Reference Adapter v2)

**models/loras/**

- `anima_ref_adapter_v2_r64.safetensors` (183 MB)
  The panel has a download button (pinned Hugging Face revision, SHA-256
  checked). If it is missing, the node downloads it from
  https://huggingface.co/ElectronGirl/anima-ref-adapter on the first run.
  The weights use the CircleStone Non-Commercial License, like Anima itself.

The node pack (https://github.com/ElectronGirl/ComfyUI-Anima-Ref-Adapter,
Apache-2.0) is pinned to one commit and installed at ComfyUI launch with the
other Anima packs.

Unlike the other families, this is a character reference: the reference keeps
who is drawn (hair, eyes, outfit and much of the art style) and the prompt
gives pose, place and framing. Write a scene-only prompt with no character
name or outfit tags. For two characters, add a second image (stitched to the
right of the first), say in the prompt who is on the left and who is on the
right, use `2girls` or `1boy, 1girl` instead of `solo`, and pick a landscape
size.

Settings: Reference guidance (`ref_guidance`, default 4.5; 1 skips the extra
model call per step), Colour correction (`apg`, `rescale`, `none`) and End
(`ref_end`, about 0.6 is faster with nearly the same image). Anima TeaCache is
switched off while it is on, and it cannot be combined with Anima Style
Transfer.

### Anima (SnapRef)

Select **SnapRef** in the Anima Style Reference panel. The panel can download
the pinned SnapRef v3 weights (`snapref_v3.safetensors`, 764 MB, and
`snapref_v3_fp8.safetensors`, 392 MB, from `0ppxnhximxr/snapref-v3`, SHA-256
checked) into ComfyUI's `models/loras/` directory. Older local v1 and v2
weights remain selectable in the dropdown. When no adapter has been selected,
v3 is preferred if installed.

Managed ComfyUI installs the pinned SnapRef node
([ArcAnima/SnapRef](https://github.com/ArcAnima/SnapRef), Apache-2.0,
`comfyui_nodes/snapref`) at launch and automatically updates it when the
pinned commit changes in a new MooshieUI release (tracked via `.mooshie-rev`).
For a remote ComfyUI, install or update `comfyui_nodes/snapref` into
`custom_nodes/snapref`, then restart ComfyUI. Its `SnapRefSimple` node must
support eight reference inputs (and `two_characters` / `mix_roles` for v3
modes).

Add one to eight reference images. Each image has a strength from 0 to 2
(default 1). Modes:

- **Character & Style**: keeps character and art style from the references.
- **Character**: keeps the character; the model and prompt control the art style.
- **Style**: takes only the art style; describe the character and scene in the prompt (requires v3 or a style-branch adapter).
- **Mix**: assign each slot its own **Slot role** (`Character`, `Style`, or `Character & Style`).

Enable **Two characters** (available in Character & Style, Character, and Mix)
to treat up to two character references as distinct characters in one scene
(in Mix mode, style slots do not count toward the two-character limit).
Adjust fidelity from 0 to 1 (default 1). SnapRef works with txt2img, img2img,
and inpainting. Like the Anima Reference Adapter, it cannot be combined with
Anima Style Transfer, and Anima TeaCache is disabled while it is active.

### Anima (Role Ref KV)

Select **Role Ref KV** in the Anima Style Reference panel to apply a character
reference, an optional pose reference, or both using KV caching
([AnticPan/Anima-Role-Ref-KV](https://huggingface.co/AnticPan/Anima-Role-Ref-KV)).
The ComfyUI node (`comfyui/`, GPL-3.0) is installed into
`custom_nodes/anima_role_ref_kv` at launch from a pinned commit (with Git LFS
smudge skipped so the multi-GB repo weights are not downloaded during clone)
and upgraded automatically on startup when the pin changes.

**models/loras/**

- `anima-role-ref-kv-v3.1.safetensors` (265 MB)
  The panel offers a pinned, SHA-256-checked download button into
  `models/loras/` (CircleStone Non-Commercial License, like Anima itself).
  Provide a character image, a **Pose reference (optional)** image, or both
  (pose-only is supported on v3.0/v3.1).

Settings: **Strength** (0 to 2, default 1.0; stored independently from the
Flux Redux / IP-Adapter strength). The workflow uses `AnimaRoleRefKVApply` with
`inject: "cond only"`, `ref_megapixels: 0.5625`, `sigma: "auto"`, and
`backend: "native"`. Remote ComfyUI servers need the `anima_role_ref_kv`
custom node installed and restarted, plus a ComfyUI build that supports the
native attention hooks (`compute_qkv` and `compute_attention`). Like the other
Anima methods, it turns Anima TeaCache off and cannot be combined with Anima
Style Transfer.

### Anima (Art style)

Select **Art style** in the Anima Style Reference panel to take a picture's
palette, shading and texture without its subject or characters. It needs no
weights and no extra download: the `MooshieAnimaArtStyle` node ships in the
`mooshie-nodes` package. It is the training-free method from
[BetaDoggo/SwarmUI-BrokeAnimaStyleReference](https://github.com/BetaDoggo/SwarmUI-BrokeAnimaStyleReference)
(Apache-2.0, vendored as `comfyui-nodes/anima_art_style.py` with its licence
next to it). At every step the style picture is noised to the current noise
level and run through the model with a neutral caption, and after every
transformer block each channel of the generated image moves part of the way
towards the picture's mean and standard deviation (AdaIN inside the DiT).

- **Style match** (0 to 1, default 0.6): how far the statistics move. Near 1
  the image falls apart.
- **Keep my composition** (default on): the first quarter of the steps run
  without the picture, so the layout comes from the prompt. Off gives a
  stronger style with a layout that drifts towards the picture's.
- **Picture size** (0.5 to 4 megapixels, default 1): the picture is shrunk to
  this area first, never enlarged. About the generated image's own size works
  best.

Describe the whole image in the prompt as usual. It costs one extra model pass
per step on the positive prompt, works with txt2img, img2img and inpainting,
and like the other Anima methods it turns Anima TeaCache off and cannot be
combined with Anima Style Transfer. The method's author has mostly tested it
on Anima turbo. For a remote ComfyUI, install the MooshieUI nodes with
`comfyui-nodes/install.sh`.

## Using the panel

1. Open the Style Reference section in the Generation page sidebar.
2. Enable the toggle.
3. Drop or browse to a style reference image.
4. Adjust Strength (0.0 to 1.0; 0.6 is a good starting point).
5. Choose a weight type:
   - Flux Redux: multiply (default), attn_bias, average
   - IP-Adapter: linear (balanced), style transfer (emphasizes style over composition),
     composition (emphasizes composition), strong style transfer
6. For IP-Adapter only: adjust Start and End to control which fraction of
   sampling steps the style reference influences.
7. Generate as normal.

If IP-Adapter Plus custom nodes are not installed, the panel shows an Install
button that clones the pack from GitHub and installs its pip dependencies.
The custom nodes are only needed for SD1.5 and SDXL; Flux.1 uses built-in
ComfyUI nodes.

## Implementation notes

- Workflow templates: `src-tauri/src/templates/style_ref.rs`
- Generation params: `style_ref_enabled`, `style_ref_image`, `style_ref_strength`,
  `style_ref_weight_type`, `style_ref_start`, `style_ref_end`; Anima adds
  `style_ref_image_2`, `anima_ref_guidance` and `anima_ref_correction`;
  SnapRef uses `anima_ref_method`, `snapref_adapter`, `snapref_mode`,
  `snapref_fidelity`, `snapref_two_characters`, and `snapref_references`
  (including optional per-slot `role`); Role Ref KV uses
  `anima_ref_method` = `role_ref_kv`, `role_ref_kv_adapter`,
  `role_ref_kv_strength`, `style_ref_image` (character), and
  `style_ref_image_2` (optional pose); Art style uses
  `anima_ref_method` = `art_style`, `anima_art_style_match`,
  `anima_art_style_restyle` and `anima_art_style_megapixels`.
- IP-Adapter lazy install follows the optional-node installation pattern:
  verified by checking for the `IPAdapterUnifiedLoader` class in the ComfyUI
  object info endpoint.
- Model categories `style_models`, `ipadapter`, and `clip_vision` are registered
  in `category_subdirs()` in `src-tauri/src/commands/api.rs`.
