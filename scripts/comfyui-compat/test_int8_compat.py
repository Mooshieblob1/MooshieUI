"""Unit tests for comfyui-nodes/int8_compat.py.

Uses real PyTorch when available, or a tiny NumPy-backed shim when run with
plain Python + NumPy.
Run with `python scripts/comfyui-compat/test_int8_compat.py`.
"""
import importlib.util
import json
from pathlib import Path
import sys
import types
import unittest

import numpy as np

INT8_COMPAT_PATH = (
    Path(__file__).resolve().parents[2] / "comfyui-nodes" / "int8_compat.py"
)


def _ensure_torch():
    try:
        import torch  # noqa: F401
        return
    except ImportError:
        pass

    torch_mod = types.ModuleType("torch")
    torch_mod.uint8 = np.uint8
    torch_mod.int8 = np.int8
    torch_mod.float16 = np.float16
    torch_mod.float32 = np.float32
    torch_mod.bfloat16 = "bfloat16"

    class FakeTensor:
        def __init__(self, data, dtype=None):
            if isinstance(data, FakeTensor):
                arr = data._arr
                dtype = dtype or data.dtype
            else:
                arr = np.asarray(data, dtype=dtype if dtype is not None else None)
            if dtype is not None and arr.dtype != dtype:
                arr = arr.astype(dtype)
            self._arr = arr

        @property
        def dtype(self):
            return self._arr.dtype

        @property
        def shape(self):
            return self._arr.shape

        def numel(self):
            return int(self._arr.size)

        def detach(self):
            return self

        def cpu(self):
            return self

        def tolist(self):
            return self._arr.tolist()

        def numpy(self):
            return self._arr

    def tensor(data, dtype=None):
        return FakeTensor(data, dtype=dtype)

    def zeros(shape, dtype=None):
        return FakeTensor(np.zeros(shape, dtype=dtype or np.float32), dtype=dtype or np.float32)

    torch_mod.Tensor = FakeTensor
    torch_mod.tensor = tensor
    torch_mod.zeros = zeros
    sys.modules["torch"] = torch_mod


_ensure_torch()
import torch  # noqa: E402


def _load_int8_compat():
    spec = importlib.util.spec_from_file_location("test_int8_compat_mod", INT8_COMPAT_PATH)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _json_tensor(data):
    raw = json.dumps(data, separators=(",", ":")).encode("utf-8")
    return torch.tensor(list(raw), dtype=torch.uint8)


def _decode_json_tensor(tensor):
    return json.loads(bytes(tensor.detach().cpu().tolist()).decode("utf-8"))


class Int8CompatTests(unittest.TestCase):
    def setUp(self):
        self.compat = _load_int8_compat()

    def test_upgrades_legacy_convrot_comfy_quant(self):
        weight = torch.zeros((4, 256), dtype=torch.int8)
        scale = torch.zeros((4, 1), dtype=torch.float32)
        sd = {
            "double_blocks.0.img_attn.qkv.weight": weight,
            "double_blocks.0.img_attn.qkv.weight_scale": scale,
            "double_blocks.0.img_attn.qkv.comfy_quant": _json_tensor(
                {"convrot": True, "convrot_groupsize": 256, "per_row": True}
            ),
        }

        upgraded = self.compat.upgrade_legacy_int8_quants(sd)
        self.assertEqual(upgraded, 1)
        conf = _decode_json_tensor(sd["double_blocks.0.img_attn.qkv.comfy_quant"])
        self.assertEqual(
            conf,
            {
                "format": "int8_tensorwise",
                "convrot": True,
                "convrot_groupsize": 256,
            },
        )
        self.assertNotIn("per_row", conf)
        # Weight and scale tensor instances are preserved untouched.
        self.assertIs(sd["double_blocks.0.img_attn.qkv.weight"], weight)
        self.assertIs(sd["double_blocks.0.img_attn.qkv.weight_scale"], scale)

    def test_upgrades_legacy_plain_int8_comfy_quant(self):
        sd = {
            "layer1.weight": torch.zeros((4, 8), dtype=torch.int8),
            "layer1.weight_scale": torch.zeros((4, 1), dtype=torch.float32),
            "layer1.comfy_quant": _json_tensor({"per_row": True}),
        }

        upgraded = self.compat.upgrade_legacy_int8_quants(sd)
        self.assertEqual(upgraded, 1)
        conf = _decode_json_tensor(sd["layer1.comfy_quant"])
        self.assertEqual(conf, {"format": "int8_tensorwise"})

    def test_leaves_native_comfy_quant_untouched(self):
        original_tensor = _json_tensor(
            {"format": "int8_tensorwise", "convrot": True, "convrot_groupsize": 256}
        )
        sd = {
            "layer1.weight": torch.zeros((4, 256), dtype=torch.int8),
            "layer1.weight_scale": torch.zeros((4, 1), dtype=torch.float32),
            "layer1.comfy_quant": original_tensor,
        }

        upgraded = self.compat.upgrade_legacy_int8_quants(sd)
        self.assertEqual(upgraded, 0)
        self.assertIs(sd["layer1.comfy_quant"], original_tensor)

    def test_leaves_non_int8_or_missing_scale_or_invalid_json_untouched(self):
        bad_json = torch.tensor(list(b"{not-json"), dtype=torch.uint8)
        non_int8_quant = _json_tensor({"convrot": True, "per_row": True})
        no_scale_quant = _json_tensor({"convrot": True, "per_row": True})
        sd = {
            "non_int8.weight": torch.zeros((4, 8), dtype=torch.float16),
            "non_int8.weight_scale": torch.zeros((4, 1), dtype=torch.float32),
            "non_int8.comfy_quant": non_int8_quant,
            "no_scale.weight": torch.zeros((4, 8), dtype=torch.int8),
            "no_scale.comfy_quant": no_scale_quant,
            "bad.weight": torch.zeros((4, 8), dtype=torch.int8),
            "bad.weight_scale": torch.zeros((4, 1), dtype=torch.float32),
            "bad.comfy_quant": bad_json,
        }

        upgraded = self.compat.upgrade_legacy_int8_quants(sd)
        self.assertEqual(upgraded, 0)
        self.assertIs(sd["non_int8.comfy_quant"], non_int8_quant)
        self.assertIs(sd["no_scale.comfy_quant"], no_scale_quant)
        self.assertIs(sd["bad.comfy_quant"], bad_json)

    def test_install_wraps_convert_old_quants_idempotently(self):
        saved_comfy = sys.modules.get("comfy")
        saved_utils = sys.modules.get("comfy.utils")
        try:
            comfy_mod = types.ModuleType("comfy")
            utils_mod = types.ModuleType("comfy.utils")
            calls = []

            def fake_convert_old_quants(sd, model_prefix="", metadata={}):
                calls.append((model_prefix, metadata))
                return sd, metadata

            utils_mod.convert_old_quants = fake_convert_old_quants
            comfy_mod.utils = utils_mod
            sys.modules["comfy"] = comfy_mod
            sys.modules["comfy.utils"] = utils_mod

            self.assertTrue(self.compat.install())
            wrapped = utils_mod.convert_old_quants
            self.assertIs(wrapped.__wrapped__, fake_convert_old_quants)

            # Second install() / patch_int8_compat() must be a no-op.
            self.assertTrue(self.compat.patch_int8_compat())
            self.assertIs(utils_mod.convert_old_quants, wrapped)

            sd = {
                "blk.weight": torch.zeros((4, 256), dtype=torch.int8),
                "blk.weight_scale": torch.zeros((4, 1), dtype=torch.float32),
                "blk.comfy_quant": _json_tensor(
                    {"convrot": True, "convrot_groupsize": 256, "per_row": True}
                ),
            }
            out_sd, out_meta = utils_mod.convert_old_quants(sd, "", metadata={"a": "b"})
            self.assertEqual(calls, [("", {"a": "b"})])
            self.assertEqual(out_meta, {"a": "b"})
            self.assertEqual(
                _decode_json_tensor(out_sd["blk.comfy_quant"]),
                {
                    "format": "int8_tensorwise",
                    "convrot": True,
                    "convrot_groupsize": 256,
                },
            )
        finally:
            if saved_comfy is not None:
                sys.modules["comfy"] = saved_comfy
            else:
                sys.modules.pop("comfy", None)
            if saved_utils is not None:
                sys.modules["comfy.utils"] = saved_utils
            else:
                sys.modules.pop("comfy.utils", None)


if __name__ == "__main__":
    unittest.main()
