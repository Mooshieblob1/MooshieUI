"""Upgrade legacy ComfyUI-INT8-Fast .comfy_quant headers to native ComfyUI format.

ComfyUI added native INT8 and INT8-ConvRot support (``int8_tensorwise`` with
optional ``convrot`` / ``convrot_groupsize``) in PR #14636 (2026-06-25). Older
checkpoints saved by the retired ``ComfyUI-INT8-Fast`` pack carry per-layer
``.comfy_quant`` JSON blobs shaped like::

    {"convrot": true, "convrot_groupsize": 256, "per_row": true}

without ``"format": "int8_tensorwise"``, which makes ComfyUI's stock loader fail
with ``ValueError: Unknown quantization format for layer ...``.

Hooking ``comfy.utils.convert_old_quants`` upgrades those in-memory
``.comfy_quant`` uint8 tensors to native ComfyUI metadata (dropping ``per_row``
and adding ``"format": "int8_tensorwise"``) without touching weight or scale
tensors or their ``comfy_aimdo`` file slices.
"""

import json
import logging

import torch

_COMFY_QUANT_SUFFIX = ".comfy_quant"


def upgrade_legacy_int8_quants(state_dict):
    """Upgrade legacy INT8-Fast ``.comfy_quant`` entries in ``state_dict`` in place.

    Returns the number of upgraded layer entries.
    """
    if not isinstance(state_dict, dict):
        return 0

    upgraded = 0
    for key in list(state_dict.keys()):
        if not isinstance(key, str) or not key.endswith(_COMFY_QUANT_SUFFIX):
            continue

        val = state_dict[key]
        if not isinstance(val, torch.Tensor) or val.dtype != torch.uint8 or val.numel() <= 0:
            continue

        raw = bytes(val.detach().cpu().tolist())
        if b'"format"' in raw:
            continue

        try:
            conf = json.loads(raw.decode("utf-8"))
        except Exception:
            continue

        if not isinstance(conf, dict) or "format" in conf:
            continue

        layer = key[: -len(_COMFY_QUANT_SUFFIX)]
        prefix = f"{layer}." if layer else ""
        weight = state_dict.get(f"{prefix}weight")
        if getattr(weight, "dtype", None) != torch.int8:
            continue
        if state_dict.get(f"{prefix}weight_scale") is None:
            continue

        new_conf = {"format": "int8_tensorwise"}
        for k, v in conf.items():
            if k != "per_row":
                new_conf[k] = v

        encoded = json.dumps(new_conf, separators=(",", ":")).encode("utf-8")
        state_dict[key] = torch.tensor(list(encoded), dtype=torch.uint8)
        upgraded += 1

    if upgraded > 0:
        logging.info(
            "[MooshieUI] Upgraded %d legacy INT8-Fast .comfy_quant layer entries to native int8_tensorwise",
            upgraded,
        )
    return upgraded


def patch_int8_compat():
    """Wrap ``comfy.utils.convert_old_quants`` so legacy INT8 checkpoints load natively."""
    try:
        import comfy.utils as comfy_utils
    except ImportError:
        return False

    original = getattr(comfy_utils, "convert_old_quants", None)
    if original is None:
        return False
    if getattr(original, "__wrapped__", None) is not None:
        return True

    def convert_old_quants(*args, **kwargs):
        result = original(*args, **kwargs)
        if isinstance(result, tuple) and len(result) == 2:
            out_sd, metadata = result
            upgrade_legacy_int8_quants(out_sd)
            return out_sd, metadata
        return result

    convert_old_quants.__wrapped__ = original
    comfy_utils.convert_old_quants = convert_old_quants
    logging.info("[MooshieUI] Installed legacy INT8-Fast compatibility shim")
    return True


def install():
    return patch_int8_compat()
