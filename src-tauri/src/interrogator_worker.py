import base64
import contextlib
import csv
import gc
import io
import json
import os
import sys
import threading
import numpy as np
from PIL import Image

IDLE_TIMEOUT_SECS = 180.0

_state_lock = threading.Lock()
_cached_key = None
_cached_model = None
_cached_tags = None
_cached_preprocess = None
_cached_input_size = 448
_cached_device = "cpu"
_idle_timer = None


def _resolve_device(torch_mod):
    if torch_mod.cuda.is_available():
        return "cuda"
    mps = getattr(getattr(torch_mod, "backends", None), "mps", None)
    if mps is not None and mps.is_available():
        return "mps"
    return "cpu"


def _unload_cached():
    global _cached_key, _cached_model, _cached_tags, _cached_preprocess
    with _state_lock:
        _cached_key = None
        _cached_model = None
        _cached_tags = None
        _cached_preprocess = None
    gc.collect()
    try:
        import torch

        if torch.cuda.is_available():
            torch.cuda.empty_cache()
    except Exception:
        pass


def _idle_exit():
    _unload_cached()
    os._exit(0)


def _reset_idle_timer():
    global _idle_timer
    if _idle_timer is not None:
        _idle_timer.cancel()
    _idle_timer = threading.Timer(IDLE_TIMEOUT_SECS, _idle_exit)
    _idle_timer.daemon = True
    _idle_timer.start()


def _parse_tags_csv(tags_path):
    tags = []
    with open(tags_path, "r", encoding="utf-8", newline="") as f:
        reader = csv.DictReader(f)
        for row in reader:
            name = row.get("name", "")
            if not name:
                continue
            cat = int(row.get("category", 0))
            tags.append((name, cat))
    return tags


def _pad_to_size(img, size, bg=(255, 255, 255)):
    target_w, target_h = int(size[0]), int(size[1])
    ow, oh = img.size
    ratio = min(target_w / max(ow, 1), target_h / max(oh, 1))
    nw = max(1, min(target_w, round(ow * ratio)))
    nh = max(1, min(target_h, round(oh * ratio)))
    fit = img.resize((nw, nh), Image.Resampling.BILINEAR)
    canvas = Image.new("RGB", (target_w, target_h), bg)
    canvas.paste(fit, ((target_w - nw) // 2, (target_h - nh) // 2))
    return canvas


def _build_animetimm_transform(preprocess_path):
    from torchvision import transforms

    with open(preprocess_path, "r", encoding="utf-8") as f:
        spec = json.load(f).get("test", [])

    pad_size = (512, 512)
    resize_arg = 448
    crop_size = (448, 448)
    mean = [0.485, 0.456, 0.406]
    std = [0.229, 0.224, 0.225]

    for stage in spec:
        stype = stage.get("type", "")
        if stype == "pad_to_size":
            sz = stage.get("size", [512, 512])
            if isinstance(sz, int):
                pad_size = (sz, sz)
            else:
                pad_size = (int(sz[0]), int(sz[1]))
        elif stype == "resize":
            sz = stage.get("size", 448)
            if isinstance(sz, int):
                resize_arg = sz
            else:
                resize_arg = [int(sz[1]), int(sz[0])]
        elif stype == "center_crop":
            sz = stage.get("size", [448, 448])
            if isinstance(sz, int):
                crop_size = [sz, sz]
            else:
                crop_size = [int(sz[1]), int(sz[0])]
        elif stype == "normalize":
            m = stage.get("mean", mean)
            s = stage.get("std", std)
            mean = [float(m), float(m), float(m)] if isinstance(m, (int, float)) else [float(x) for x in m]
            std = [float(s), float(s), float(s)] if isinstance(s, (int, float)) else [float(x) for x in s]

    tv = transforms.Compose([
        transforms.Resize(resize_arg, interpolation=transforms.InterpolationMode.BICUBIC, antialias=True),
        transforms.CenterCrop(crop_size),
        transforms.ToTensor(),
        transforms.Normalize(mean=mean, std=std),
    ])

    def _run(pil_img):
        padded = _pad_to_size(pil_img, pad_size)
        return tv(padded).unsqueeze(0)

    return _run


def _prepare_wd14_st(pil_img, target_size):
    import torch

    max_dim = max(pil_img.size)
    padded = Image.new("RGB", (max_dim, max_dim), (255, 255, 255))
    padded.paste(pil_img, ((max_dim - pil_img.size[0]) // 2, (max_dim - pil_img.size[1]) // 2))
    if max_dim != target_size:
        padded = padded.resize((target_size, target_size), Image.Resampling.BICUBIC)
    arr = np.asarray(padded, dtype=np.float32)
    arr = arr[:, :, ::-1] / 127.5 - 1.0
    return torch.from_numpy(arr.copy()).permute(2, 0, 1).unsqueeze(0)


def _flatten_alpha_white(pil_img):
    if pil_img.mode in ("RGBA", "LA") or "transparency" in pil_img.info:
        rgba = pil_img.convert("RGBA")
        canvas = Image.new("RGBA", rgba.size, (255, 255, 255, 255))
        canvas.alpha_composite(rgba)
        return canvas.convert("RGB")
    if pil_img.mode != "RGB":
        return pil_img.convert("RGB")
    return pil_img


def _ensure_loaded(family, model_dir):
    global _cached_key, _cached_model, _cached_tags, _cached_preprocess, _cached_input_size, _cached_device

    key = (family, model_dir)
    if _cached_key == key and _cached_model is not None:
        return

    _unload_cached()

    import timm
    import torch
    from safetensors.torch import load_file

    config_path = os.path.join(model_dir, "config.json")
    weights_path = os.path.join(model_dir, "model.safetensors")
    tags_path = os.path.join(model_dir, "selected_tags.csv")

    with open(config_path, "r", encoding="utf-8") as f:
        cfg = json.load(f)

    arch = cfg["architecture"]
    num_classes = int(cfg["num_classes"])
    model_args = dict(cfg.get("model_args") or {})
    if cfg.get("global_pool") is not None:
        model_args["global_pool"] = cfg["global_pool"]

    try:
        model = timm.create_model(arch, pretrained=False, num_classes=num_classes, **model_args)
    except TypeError:
        model = timm.create_model(arch, pretrained=False, num_classes=num_classes)

    state_dict = load_file(weights_path)
    model.load_state_dict(state_dict, strict=True)
    model.eval()
    device = _resolve_device(torch)
    model.to(device)

    input_size = 448
    in_sz = (cfg.get("pretrained_cfg") or {}).get("input_size")
    if isinstance(in_sz, list) and len(in_sz) >= 3:
        input_size = int(in_sz[-1])

    preprocess_fn = None
    if family == "animetimm":
        preprocess_fn = _build_animetimm_transform(os.path.join(model_dir, "preprocess.json"))

    tags = _parse_tags_csv(tags_path)

    with _state_lock:
        _cached_key = key
        _cached_model = model
        _cached_tags = tags
        _cached_preprocess = preprocess_fn
        _cached_input_size = input_size
        _cached_device = device


def _handle_infer(req):
    import torch

    family = req["family"]
    model_dir = req["model_dir"]
    image_bytes = base64.b64decode(req["image_b64"])
    thresholds = req["thresholds"]

    _ensure_loaded(family, model_dir)

    img = _flatten_alpha_white(Image.open(io.BytesIO(image_bytes)))
    if family == "animetimm":
        tensor = _cached_preprocess(img).to(_cached_device)
    else:
        tensor = _prepare_wd14_st(img, _cached_input_size).to(_cached_device)

    with torch.inference_mode():
        output = _cached_model(tensor)
        probs = torch.sigmoid(output)[0].detach().cpu().numpy()

    if len(probs) != len(_cached_tags):
        raise ValueError(
            f"Model output has {len(probs)} classes but selected_tags.csv has {len(_cached_tags)} tags."
        )

    character_tags = []
    artist_tags = []
    general_tags = []
    copyright_tags = []
    meta_tags = []
    rating_tags = []

    gen_t = float(thresholds.get("general", 0.35))
    char_t = float(thresholds.get("character", 0.85))
    copy_t = float(thresholds.get("copyright", 0.35))
    art_t = float(thresholds.get("artist", 0.35))
    meta_t = float(thresholds.get("meta", 0.35))

    for (name, cat), raw_p in zip(_cached_tags, probs):
        p = float(raw_p)
        if cat == 9:
            rating_tags.append({"name": name, "confidence": p})
        elif cat == 4:
            if p >= char_t:
                character_tags.append({"name": name, "confidence": p})
        elif cat == 1:
            if p >= art_t:
                artist_tags.append({"name": name, "confidence": p})
        elif cat == 3:
            if p >= copy_t:
                copyright_tags.append({"name": name, "confidence": p})
        elif cat == 5:
            if p >= meta_t:
                meta_tags.append({"name": name, "confidence": p})
        else:
            if p >= gen_t:
                general_tags.append({"name": name, "confidence": p})

    for lst in (character_tags, artist_tags, general_tags, copyright_tags, meta_tags, rating_tags):
        lst.sort(key=lambda item: item["confidence"], reverse=True)

    return {
        "ok": True,
        "result": {
            "character_tags": character_tags,
            "artist_tags": artist_tags,
            "general_tags": general_tags,
            "copyright_tags": copyright_tags,
            "meta_tags": meta_tags,
            "rating_tags": rating_tags,
        },
    }


def main():
    real_stdout = sys.stdout
    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue
        if _idle_timer is not None:
            _idle_timer.cancel()
        try:
            req = json.loads(line)
            cmd = req.get("cmd")
            with contextlib.redirect_stdout(sys.stderr):
                if cmd == "infer":
                    resp = _handle_infer(req)
                elif cmd == "unload":
                    _unload_cached()
                    resp = {"ok": True}
                else:
                    resp = {"ok": False, "error": f"Unknown command: {cmd}"}
        except Exception as exc:
            resp = {"ok": False, "error": str(exc)}
        real_stdout.write(json.dumps(resp) + "\n")
        real_stdout.flush()
        _reset_idle_timer()


if __name__ == "__main__":
    main()
