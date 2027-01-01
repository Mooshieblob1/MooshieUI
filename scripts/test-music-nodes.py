"""Test real music node methods with synthetic CLIP/PyAV boundaries, no model downloads."""
import ast
import json
from pathlib import Path
import re
import sys
import tempfile
import types
import unittest
from unittest.mock import patch

source = Path(__file__).resolve().parents[1] / "src-tauri/src/comfyui/mooshie_nodes.py"
tree = ast.parse(source.read_text(encoding="utf-8"))
selected = ast.Module(body=[node for node in tree.body if isinstance(node, ast.ClassDef) and node.name in {
    "MooshieYuE2Plan", "MooshieYuE2Music", "MooshieMusicLoadAudio", "MooshieAudioLatentMask", "MooshieAudioLatentExtend"
}], type_ignores=[])
scope = {"json": json, "re": re}
exec(compile(selected, str(source), "exec"), scope)

class Clip:
    def __init__(self, ids=None, flag=False):
        self.ids = ids if ids is not None else [1, 2]
        self.flag = flag
    def tokenize(self, style, **kwargs):
        self.options = kwargs
        return {"tokens": []}
    def generate(self, tokens, **kwargs):
        self.generation = kwargs
        return self.ids
    def decode(self, ids):
        return "X:1\nK:C\nCDEF"
    def encode_from_tokens_scheduled(self, tokens):
        return [[None, {"yue2_frames": 300, "yue2_truncated": self.flag}]]

class Buffer:
    def __init__(self, samples): self.samples = samples
    def unsqueeze(self, axis): return (1, 2, self.samples)

class MusicNodes(unittest.TestCase):
    def test_planner_end_token_contract(self):
        plan = scope["MooshieYuE2Plan"]()
        for count, budget, truncated in [(2, 4, False), (3, 4, False), (4, 4, True)]:
            clip = Clip(list(range(count)))
            abc, receipt = plan.plan(clip, "jazz", "lyrics", 42, "melody", budget)
            self.assertTrue(abc.startswith("X:1"))
            self.assertEqual(json.loads(receipt)["abc_truncated"], truncated)
            self.assertEqual(clip.options["cot"], "melody")
            self.assertEqual(clip.generation["max_length"], budget)
        with self.assertRaises(RuntimeError):
            plan.plan(Clip("unexpected"), "", "", 42, "full", 4)

    def test_semantic_guidance_and_unknown_receipts(self):
        node = scope["MooshieYuE2Music"]()
        with patch.dict(sys.modules, {"comfy.text_encoders.yue2": types.SimpleNamespace(FRAMES_PER_SECOND=25)}):
            for abc, cfg, expected, flag in [("score", -1, 1, True), ("", -1, 1.01, False), ("score", 1.4, 1.4, "not a flag")]:
                clip = Clip(flag=flag)
                _, seconds, receipt = node.generate(clip,"style","lyrics",abc,42,"full",30,1,.95,100,1.2,cfg)
                receipt = json.loads(receipt)
                self.assertEqual(seconds, 12)
                self.assertEqual(clip.options["max_tokens"], 750)
                self.assertEqual(clip.options["cfg_scale"], expected)
                self.assertEqual(receipt["semantic_truncated"], flag if isinstance(flag, bool) else None)
                self.assertEqual(clip.options["cot"], "full" if abc else "off")
            with self.assertRaises(ValueError):
                node.generate(Clip(),"","","",1,"full",30,1,.95,100,1.2,-.5)

    def test_source_scope_incremental_limit_and_cleanup(self):
        node = scope["MooshieMusicLoadAudio"]()
        sizes = [44100, 44100]
        class Container:
            streams = types.SimpleNamespace(audio=[types.SimpleNamespace(index=0)])
            def __enter__(self): return self
            def __exit__(self, *args): pass
            def decode(self, **kwargs):
                for size in sizes:
                    yield types.SimpleNamespace(samples=size, to_ndarray=lambda n=size: Buffer(n))
        av = types.SimpleNamespace(open=lambda _: Container(), AudioResampler=lambda **_: types.SimpleNamespace(resample=lambda frame: [] if frame is None else [frame]))
        modules = {"av":av,"comfy.model_management":types.SimpleNamespace(throw_exception_if_processing_interrupted=lambda:None)}
        with tempfile.TemporaryDirectory(prefix="mooshie-node-test-") as directory, patch.dict(sys.modules, modules):
            scope["folder_paths"] = types.SimpleNamespace(get_input_directory=lambda: directory)
            scope["torch"] = types.SimpleNamespace(from_numpy=lambda a:a, cat=lambda buffers,dim:Buffer(sum(b.samples for b in buffers)))
            root = Path(directory)
            name = "mooshie_cover_12345678-1234-1234-1234-123456789abc.wav"
            source = root/name
            other = root/"personal.wav"; other.write_bytes(b"keep")
            for invalid in ["../personal.wav", "personal.wav", "mooshie_cover_wrong.wav", "C:\\private.wav"]:
                with self.assertRaises(ValueError): node.load(invalid)
            source.write_bytes(b"audio")
            result = node.load(name)[0]
            self.assertEqual(result["waveform"], (1,2,88200))
            self.assertFalse(source.exists())
            sizes[:] = [360*44100, 1]
            source.write_bytes(b"audio")
            with self.assertRaisesRegex(ValueError,"360 seconds"): node.load(name)
            self.assertFalse(source.exists())

            music_name = "mooshie_music_12345678-1234-1234-1234-123456789abc.flac"
            music_source = root / music_name
            music_source.write_bytes(b"audio")
            sizes[:] = [48000, 48000]
            music_result = node.load(music_name)[0]
            self.assertEqual(music_result["sample_rate"], 48000)
            self.assertEqual(music_result["waveform"], (1, 2, 96000))
            self.assertTrue(music_source.exists())
            sizes[:] = [1000 * 48000, 1]
            with self.assertRaisesRegex(ValueError, "1000 seconds"): node.load(music_name)
            self.assertTrue(music_source.exists())
            self.assertEqual(other.read_bytes(),b"keep")

    def test_audio_latent_mask_and_extend(self):
        class FakeTensor:
            def __init__(self, data):
                self.data = data
                self.device = "cpu"
                self.dtype = "float32"
            @property
            def ndim(self):
                d = self.data
                n = 0
                while isinstance(d, list):
                    n += 1
                    d = d[0] if d else []
                return n
            @property
            def shape(self):
                s = []
                d = self.data
                while isinstance(d, list):
                    s.append(len(d))
                    d = d[0] if d else []
                return tuple(s)
            def to(self, device=None, dtype=None):
                return self
            def __getitem__(self, item):
                if isinstance(item, tuple) and len(item) == 3:
                    b_s, c_s, t_s = item
                    bs = self.data[b_s] if isinstance(b_s, slice) else [self.data[b_s]]
                    out = []
                    for b in bs:
                        cs = b[c_s] if isinstance(c_s, slice) else [b[c_s]]
                        out.append([c[t_s] for c in cs])
                    return FakeTensor(out)
                raise TypeError(item)
            def __setitem__(self, item, val):
                b_s, c_s, t_s = item
                for b in self.data[b_s]:
                    for c in b[c_s]:
                        rng = range(*t_s.indices(len(c)))
                        for idx in rng:
                            c[idx] = val

        def make_fill(shape, fill):
            b, c, t = shape
            return FakeTensor([[[fill for _ in range(t)] for _ in range(c)] for _ in range(b)])

        def cat_tensors(tensors, dim=0):
            axis = dim if dim >= 0 else tensors[0].ndim + dim
            if axis == 1:
                b_count = len(tensors[0].data)
                out = []
                for bi in range(b_count):
                    channels = []
                    for tensor in tensors:
                        channels.extend(tensor.data[bi])
                    out.append(channels)
                return FakeTensor(out)
            if axis == 2:
                b_count = len(tensors[0].data)
                c_count = len(tensors[0].data[0])
                out = []
                for bi in range(b_count):
                    ch_list = []
                    for ci in range(c_count):
                        row = []
                        for tensor in tensors:
                            row.extend(tensor.data[bi][ci])
                        ch_list.append(row)
                    out.append(ch_list)
                return FakeTensor(out)
            raise ValueError(dim)

        fake_torch = types.SimpleNamespace(
            float32="float32",
            is_tensor=lambda x: isinstance(x, FakeTensor),
            zeros=lambda shape, dtype=None, device=None: make_fill(shape, 0.0),
            ones=lambda shape, dtype=None, device=None: make_fill(shape, 1.0),
            cat=cat_tensors,
        )
        scope["torch"] = fake_torch
        scope["comfy"] = types.SimpleNamespace(utils=types.SimpleNamespace(repeat_to_batch_size=lambda x, b: x))

        mask_node = scope["MooshieAudioLatentMask"]()
        latent = {"samples": make_fill((1, 64, 100), 0.5), "type": "audio"}
        masked = mask_node.mask(latent, 1.0, 2.0)[0]
        nm = masked["noise_mask"]
        self.assertEqual(nm.shape, (1, 1, 100))
        self.assertEqual(nm.data[0][0][:25], [0.0] * 25)
        self.assertEqual(nm.data[0][0][25:50], [1.0] * 25)
        self.assertEqual(nm.data[0][0][50:], [0.0] * 50)
        with self.assertRaises(ValueError):
            mask_node.mask(latent, 2.0, 1.0)
        with self.assertRaises(ValueError):
            mask_node.mask(latent, 5.0, 6.0)

        extend_node = scope["MooshieAudioLatentExtend"]()
        src = {"samples": make_fill((1, 64, 50), 0.25), "type": "audio"}
        ext = {"samples": make_fill((1, 32, 30), 0.0), "type": "audio"}
        extended = extend_node.extend(src, ext)[0]
        self.assertEqual(extended["samples"].shape, (1, 64, 80))
        self.assertEqual(extended["noise_mask"].shape, (1, 1, 80))
        self.assertEqual(extended["noise_mask"].data[0][0][:50], [0.0] * 50)
        self.assertEqual(extended["noise_mask"].data[0][0][50:], [1.0] * 30)

if __name__ == "__main__": unittest.main()
