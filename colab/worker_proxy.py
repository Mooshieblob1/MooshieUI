#!/usr/bin/env python3
"""Authenticated reverse proxy and management bridge for MooshieUI Colab GPU workers.

Binds strictly to 127.0.0.1 so only an encrypted tunnel (e.g. cloudflared) can
reach it from outside the Colab VM. Every HTTP and WebSocket request must carry
a constant-time verified ``Authorization: Bearer <token>`` header matching
``MOOSHIE_COLAB_TOKEN``.
"""

from __future__ import annotations

import asyncio
import hashlib
import hmac
import ipaddress
import os
import signal
import socket
import subprocess
import sys
import time
import urllib.parse
import uuid
from collections import defaultdict, deque
from dataclasses import dataclass, field
from pathlib import Path, PurePosixPath
from typing import Any

import aiohttp
from aiohttp import web

ALLOWED_MODEL_CATEGORIES = frozenset(
    {
        "checkpoints",
        "diffusion_models",
        "unet",
        "text_encoders",
        "clip",
        "vae",
        "loras",
        "controlnet",
        "upscale_models",
        "ultralytics",
        "clip_vision",
        "style_models",
        "embeddings",
        "model_patches",
        "optical_flow",
        "vae_approx",
    }
)

MAX_CONCURRENT_DOWNLOADS = 4
MAX_REDIRECTS = 8
MAX_PROXY_REQUEST_BYTES = 512 * 1024 * 1024  # 512 MiB for video/image uploads
AUTH_FAIL_WINDOW_SECS = 60.0
AUTH_FAIL_MAX_PER_WINDOW = 20
WATCHDOG_INTERVAL_SECS = 30.0
GPU_STATS_CACHE_SECS = 5.0
MIN_IDLE_MINUTES = 5
MAX_IDLE_MINUTES = 240
DOWNLOAD_CHUNK_SIZE = 256 * 1024

HOP_BY_HOP_HEADERS = frozenset(
    {
        "connection",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "te",
        "trailers",
        "transfer-encoding",
        "upgrade",
        "host",
        "authorization",
    }
)

ACTIVE_POST_PREFIXES = ("/prompt", "/upload/image", "/upload/mask")
STATE_KEY: Any = (
    web.AppKey("state", "ColabProxyState") if hasattr(web, "AppKey") else "state"
)


def clamp_idle_minutes(raw: int) -> int:
    if raw == 0:
        return 0
    if MIN_IDLE_MINUTES <= raw <= MAX_IDLE_MINUTES:
        return raw
    raise ValueError(
        f"idle_shutdown_minutes must be 0 or between {MIN_IDLE_MINUTES} and {MAX_IDLE_MINUTES}"
    )


def validate_safe_relative_path(filename: str) -> PurePosixPath:
    """Validate a model filename or relative subpath under a category folder."""
    if not isinstance(filename, str):
        raise ValueError("filename must be a string")
    cleaned = filename.strip()
    if not cleaned or len(cleaned) > 512:
        raise ValueError("invalid filename length")
    if "\x00" in cleaned or "\\" in cleaned:
        raise ValueError("invalid character in filename")
    if any(ord(ch) < 32 for ch in cleaned):
        raise ValueError("control character in filename")
    if cleaned.startswith("/"):
        raise ValueError("filename must be relative")
    posix = PurePosixPath(cleaned)
    if posix.is_absolute() or not posix.parts:
        raise ValueError("filename must be relative")
    for part in posix.parts:
        if part in ("", ".", ".."):
            raise ValueError("path traversal is not allowed in filename")
    return posix


def resolve_model_destination(
    models_dir: Path, category: str, filename: str
) -> tuple[Path, Path]:
    if category not in ALLOWED_MODEL_CATEGORIES:
        raise ValueError(f"unsupported model category: {category}")
    rel = validate_safe_relative_path(filename)
    category_dir = (models_dir / category).resolve()
    dest = (category_dir / Path(*rel.parts)).resolve()
    if dest == category_dir or not dest.is_relative_to(category_dir):
        raise ValueError("destination escapes model category directory")
    return category_dir, dest


def is_public_ip(ip: ipaddress.IPv4Address | ipaddress.IPv6Address) -> bool:
    if isinstance(ip, ipaddress.IPv6Address) and ip.ipv4_mapped is not None:
        return is_public_ip(ip.ipv4_mapped)
    return not (
        ip.is_private
        or ip.is_loopback
        or ip.is_link_local
        or ip.is_multicast
        or ip.is_reserved
        or ip.is_unspecified
    )


async def validate_external_https_url(raw_url: str) -> urllib.parse.SplitResult:
    """Validate that a download URL is HTTPS and resolves strictly to public IPs."""
    if not isinstance(raw_url, str) or not raw_url.strip():
        raise ValueError("download url is required")
    parsed = urllib.parse.urlsplit(raw_url.strip())
    if parsed.scheme.lower() != "https":
        raise ValueError("only https:// download URLs are supported")
    if parsed.username or parsed.password:
        raise ValueError("URL credentials are not allowed")
    host = parsed.hostname
    if not host:
        raise ValueError("download url is missing a hostname")
    host_lower = host.lower().rstrip(".")
    if host_lower in {"localhost", "metadata.google.internal"} or host_lower.endswith(
        (".local", ".internal", ".localhost")
    ):
        raise ValueError(f"refusing non-public host: {host}")

    port = parsed.port or 443
    try:
        ip_literal = ipaddress.ip_address(host_lower)
    except ValueError:
        ip_literal = None

    if ip_literal is not None:
        if not is_public_ip(ip_literal):
            raise ValueError(f"refusing non-public IP address: {host}")
        return parsed

    loop = asyncio.get_running_loop()
    try:
        infos = await loop.getaddrinfo(
            host, port, family=socket.AF_UNSPEC, type=socket.SOCK_STREAM
        )
    except OSError as exc:
        raise ValueError(f"failed to resolve host '{host}': {exc}") from exc

    if not infos:
        raise ValueError(f"host '{host}' did not resolve to any addresses")

    for _family, _type, _proto, _canonname, sockaddr in infos:
        addr_str = sockaddr[0].split("%", 1)[0]
        ip = ipaddress.ip_address(addr_str)
        if not is_public_ip(ip):
            raise ValueError(f"refusing non-public address for '{host}': {addr_str}")

    return parsed


def extract_bearer_token(header_value: str | None) -> str | None:
    if not header_value:
        return None
    parts = header_value.strip().split(None, 1)
    if len(parts) != 2 or parts[0].lower() != "bearer":
        return None
    token = parts[1].strip()
    return token or None


@dataclass
class DownloadJob:
    download_id: str
    filename: str
    category: str
    dest: Path
    part: Path
    status: str = "downloading"
    downloaded: int = 0
    total: int = 0
    error: str | None = None
    cancelled: bool = False
    task: asyncio.Task[None] | None = field(default=None, repr=False)

    def to_json(self) -> dict[str, Any]:
        payload: dict[str, Any] = {
            "download_id": self.download_id,
            "filename": self.filename,
            "downloaded": self.downloaded,
            "total": self.total,
            "status": self.status,
        }
        if self.error:
            payload["error"] = self.error
        return payload


class ColabProxyState:
    def __init__(
        self,
        *,
        token: str,
        comfy_url: str,
        models_dir: Path,
        drive_mounted: bool,
        idle_shutdown_minutes: int,
        comfy_pid: int | None = None,
        disable_unassign: bool = False,
        unassign_fn: Any = None,
        shutdown_sentinel: Path | None = None,
        on_shutdown_complete: asyncio.Event | None = None,
    ) -> None:
        if not token or len(token) < 16:
            raise ValueError("MOOSHIE_COLAB_TOKEN must be at least 16 characters")
        self.token = token
        self.comfy_url = comfy_url.rstrip("/")
        self.models_dir = models_dir
        self.drive_mounted = drive_mounted
        self.idle_shutdown_minutes = clamp_idle_minutes(idle_shutdown_minutes)
        self.comfy_pid = comfy_pid
        self.disable_unassign = disable_unassign
        self.unassign_fn = unassign_fn
        self.shutdown_sentinel = shutdown_sentinel
        self.on_shutdown_complete = on_shutdown_complete
        self.last_active_monotonic = time.monotonic()
        self.shutting_down = False
        self.downloads: dict[str, DownloadJob] = {}
        self._auth_failures: dict[str, deque[float]] = defaultdict(deque)
        self._gpu_cache: tuple[float, dict[str, Any]] | None = None
        self.client_session: aiohttp.ClientSession | None = None
        self.runner: web.AppRunner | None = None
        self._watchdog_task: asyncio.Task[None] | None = None

    def mark_active(self) -> None:
        self.last_active_monotonic = time.monotonic()

    def active_download_count(self) -> int:
        return sum(1 for j in self.downloads.values() if j.status == "downloading")

    def idle_seconds_remaining(self) -> int | None:
        if self.idle_shutdown_minutes <= 0:
            return None
        elapsed = max(0.0, time.monotonic() - self.last_active_monotonic)
        return max(0, int(self.idle_shutdown_minutes * 60 - elapsed))

    def is_rate_limited(self, peer: str) -> bool:
        now = time.monotonic()
        q = self._auth_failures[peer]
        while q and now - q[0] > AUTH_FAIL_WINDOW_SECS:
            q.popleft()
        return len(q) >= AUTH_FAIL_MAX_PER_WINDOW

    def record_auth_failure(self, peer: str) -> bool:
        now = time.monotonic()
        q = self._auth_failures[peer]
        while q and now - q[0] > AUTH_FAIL_WINDOW_SECS:
            q.popleft()
        q.append(now)
        return len(q) >= AUTH_FAIL_MAX_PER_WINDOW

    def verify_token(self, presented: str | None) -> bool:
        if not presented:
            return False
        return hmac.compare_digest(
            presented.encode("utf-8"), self.token.encode("utf-8")
        )

    async def probe_queue_busy(self) -> bool:
        if self.client_session is None:
            return False
        try:
            async with self.client_session.get(
                f"{self.comfy_url}/queue",
                timeout=aiohttp.ClientTimeout(total=3),
            ) as resp:
                if resp.status != 200:
                    return False
                data = await resp.json(content_type=None)
                running = data.get("queue_running") or []
                pending = data.get("queue_pending") or []
                return bool(running or pending)
        except Exception:
            return False

    async def probe_gpu_info(self) -> dict[str, Any]:
        now = time.monotonic()
        if self._gpu_cache and now - self._gpu_cache[0] < GPU_STATS_CACHE_SECS:
            return dict(self._gpu_cache[1])

        info: dict[str, Any] = {
            "gpu_name": None,
            "vram_total_mb": None,
            "vram_free_mb": None,
        }

        loop = asyncio.get_running_loop()
        nvsmi = await loop.run_in_executor(None, _read_nvidia_smi_sync)
        if nvsmi:
            info.update(nvsmi)
        elif self.client_session is not None:
            try:
                async with self.client_session.get(
                    f"{self.comfy_url}/system_stats",
                    timeout=aiohttp.ClientTimeout(total=3),
                ) as resp:
                    if resp.status == 200:
                        data = await resp.json(content_type=None)
                        devices = data.get("devices") or []
                        if devices:
                            dev = devices[0]
                            info["gpu_name"] = dev.get("name")
                            vtotal = dev.get("vram_total")
                            vfree = dev.get("vram_free")
                            if isinstance(vtotal, (int, float)) and vtotal > 0:
                                info["vram_total_mb"] = int(vtotal // (1024 * 1024))
                            if isinstance(vfree, (int, float)) and vfree >= 0:
                                info["vram_free_mb"] = int(vfree // (1024 * 1024))
            except Exception:
                pass

        self._gpu_cache = (now, info)
        return dict(info)

    async def build_status(self) -> dict[str, Any]:
        gpu = await self.probe_gpu_info()
        queue_busy = await self.probe_queue_busy()
        active_dl = self.active_download_count()
        busy = queue_busy or active_dl > 0
        if busy:
            self.mark_active()
        return {
            "provider": "colab",
            "gpu_name": gpu.get("gpu_name"),
            "vram_total_mb": gpu.get("vram_total_mb"),
            "vram_free_mb": gpu.get("vram_free_mb"),
            "drive_mounted": self.drive_mounted,
            "model_storage": str(self.models_dir),
            "idle_shutdown_minutes": self.idle_shutdown_minutes,
            "idle_seconds_remaining": self.idle_seconds_remaining(),
            "active_downloads": active_dl,
            "busy": busy,
            "remote_downloads_supported": True,
        }

    async def perform_shutdown(self, reason: str) -> None:
        if self.shutting_down:
            return
        self.shutting_down = True
        print(f"[mooshie-colab] shutting down runtime ({reason})", flush=True)

        if self._watchdog_task and not self._watchdog_task.done():
            self._watchdog_task.cancel()

        for job in self.downloads.values():
            if job.status == "downloading":
                job.cancelled = True
                if job.task and not job.task.done():
                    job.task.cancel()

        if self.comfy_pid:
            _terminate_pid(self.comfy_pid)

        if self.shutdown_sentinel is not None:
            try:
                self.shutdown_sentinel.parent.mkdir(parents=True, exist_ok=True)
                self.shutdown_sentinel.write_text(reason, encoding="utf-8")
            except OSError:
                pass

        if not self.disable_unassign:
            loop = asyncio.get_running_loop()
            fn = self.unassign_fn or _default_colab_unassign
            try:
                await loop.run_in_executor(None, fn)
            except Exception as exc:
                print(f"[mooshie-colab] unassign failed: {exc}", file=sys.stderr)

        if self.on_shutdown_complete is not None:
            self.on_shutdown_complete.set()

        if self.runner is not None:
            await self.runner.cleanup()


def _read_nvidia_smi_sync() -> dict[str, Any] | None:
    try:
        out = subprocess.check_output(
            [
                "nvidia-smi",
                "--query-gpu=name,memory.total,memory.free",
                "--format=csv,noheader,nounits",
            ],
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=3,
        )
    except Exception:
        return None
    line = next((ln.strip() for ln in out.splitlines() if ln.strip()), "")
    if not line:
        return None
    parts = [p.strip() for p in line.split(",")]
    if len(parts) < 3:
        return None
    try:
        return {
            "gpu_name": parts[0] or None,
            "vram_total_mb": int(float(parts[1])),
            "vram_free_mb": int(float(parts[2])),
        }
    except ValueError:
        return {"gpu_name": parts[0] or None}


def _terminate_pid(pid: int) -> None:
    if pid <= 0 or pid == os.getpid():
        return
    try:
        os.kill(pid, signal.SIGTERM)
    except OSError:
        return
    deadline = time.monotonic() + 5.0
    while time.monotonic() < deadline:
        try:
            os.kill(pid, 0)
        except OSError:
            return
        time.sleep(0.2)
    sigkill = getattr(signal, "SIGKILL", signal.SIGTERM)
    try:
        os.kill(pid, sigkill)
    except OSError:
        pass


def _default_colab_unassign() -> None:
    try:
        from google.colab import runtime  # type: ignore

        runtime.unassign()
    except ImportError:
        pass


def _sha256_file_sync(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        while True:
            buf = fh.read(1024 * 1024)
            if not buf:
                break
            h.update(buf)
    return h.hexdigest()


async def _run_download_job(
    state: ColabProxyState,
    job: DownloadJob,
    url: str,
    expected_sha256: str | None,
    auth_header: str | None,
) -> None:
    assert state.client_session is not None
    session = state.client_session
    initial_host = (urllib.parse.urlsplit(url).hostname or "").lower()
    current_url = url

    try:
        job.dest.parent.mkdir(parents=True, exist_ok=True)
        if job.dest.exists() and expected_sha256:
            loop = asyncio.get_running_loop()
            existing_hash = await loop.run_in_executor(None, _sha256_file_sync, job.dest)
            if existing_hash.lower() == expected_sha256.lower():
                size = job.dest.stat().st_size
                job.downloaded = size
                job.total = size
                job.status = "completed"
                return

        resp: aiohttp.ClientResponse | None = None
        for _ in range(MAX_REDIRECTS + 1):
            parsed = await validate_external_https_url(current_url)
            req_headers: dict[str, str] = {"User-Agent": "MooshieUI-ColabWorker/1.0"}
            if auth_header and (parsed.hostname or "").lower() == initial_host:
                req_headers["Authorization"] = auth_header

            candidate = await session.get(
                current_url,
                headers=req_headers,
                allow_redirects=False,
                timeout=aiohttp.ClientTimeout(total=None, sock_connect=30, sock_read=60),
            )
            if candidate.status in (301, 302, 303, 307, 308):
                location = candidate.headers.get("Location")
                await candidate.release()
                if not location:
                    raise ValueError(f"HTTP {candidate.status} redirect missing Location")
                current_url = urllib.parse.urljoin(current_url, location)
                continue
            resp = candidate
            break

        if resp is None:
            raise ValueError("too many redirects")

        async with resp:
            if resp.status < 200 or resp.status >= 300:
                raise ValueError(f"upstream returned HTTP {resp.status}")
            ctype = (resp.headers.get("Content-Type") or "").lower()
            if "text/html" in ctype:
                raise ValueError("download URL returned HTML instead of a model file")
            clen = resp.headers.get("Content-Length")
            if clen and clen.isdigit():
                job.total = int(clen)

            hasher = hashlib.sha256()
            with job.part.open("wb") as fh:
                async for chunk in resp.content.iter_chunked(DOWNLOAD_CHUNK_SIZE):
                    if job.cancelled:
                        raise asyncio.CancelledError()
                    if not chunk:
                        continue
                    fh.write(chunk)
                    hasher.update(chunk)
                    job.downloaded += len(chunk)
                    state.mark_active()

        if job.downloaded <= 0:
            raise ValueError("downloaded file is empty")
        if expected_sha256:
            digest = hasher.hexdigest()
            if digest.lower() != expected_sha256.lower():
                raise ValueError(
                    f"SHA-256 mismatch: expected {expected_sha256.lower()}, got {digest.lower()}"
                )

        os.replace(job.part, job.dest)
        job.status = "completed"
    except asyncio.CancelledError:
        job.status = "cancelled"
        job.error = "Download cancelled"
        _unlink_quiet(job.part)
    except Exception as exc:
        job.status = "failed"
        job.error = str(exc)
        _unlink_quiet(job.part)


def _unlink_quiet(path: Path) -> None:
    try:
        if path.exists():
            path.unlink()
    except OSError:
        pass


@web.middleware
async def auth_middleware(
    request: web.Request, handler: Any
) -> web.StreamResponse:
    state: ColabProxyState = request.app[STATE_KEY]
    peer = request.remote or "unknown"

    if state.is_rate_limited(peer):
        return web.json_response(
            {"error": "Too many failed authentication attempts"},
            status=429,
            headers={"X-Content-Type-Options": "nosniff", "Cache-Control": "no-store"},
        )

    presented = extract_bearer_token(request.headers.get("Authorization"))
    if not state.verify_token(presented):
        limited = state.record_auth_failure(peer)
        return web.json_response(
            {"error": "Unauthorized"},
            status=429 if limited else 401,
            headers={
                "WWW-Authenticate": "Bearer",
                "X-Content-Type-Options": "nosniff",
                "Cache-Control": "no-store",
            },
        )

    resp = await handler(request)
    if not resp.prepared:
        resp.headers.setdefault("X-Content-Type-Options", "nosniff")
        if request.path.startswith("/mooshie/"):
            resp.headers.setdefault("Cache-Control", "no-store")
    return resp


async def handle_colab_status(request: web.Request) -> web.Response:
    state: ColabProxyState = request.app[STATE_KEY]
    return web.json_response(await state.build_status())


async def handle_colab_config(request: web.Request) -> web.Response:
    state: ColabProxyState = request.app[STATE_KEY]
    try:
        body = await request.json()
    except Exception:
        return web.json_response({"error": "Invalid JSON body"}, status=400)
    if not isinstance(body, dict) or "idle_shutdown_minutes" not in body:
        return web.json_response(
            {"error": "Missing idle_shutdown_minutes"}, status=400
        )
    raw = body["idle_shutdown_minutes"]
    if isinstance(raw, bool) or not isinstance(raw, int):
        return web.json_response(
            {"error": "idle_shutdown_minutes must be an integer"}, status=400
        )
    try:
        state.idle_shutdown_minutes = clamp_idle_minutes(raw)
    except ValueError as exc:
        return web.json_response({"error": str(exc)}, status=400)
    state.mark_active()
    return web.json_response(await state.build_status())


async def handle_colab_shutdown(request: web.Request) -> web.Response:
    state: ColabProxyState = request.app[STATE_KEY]

    async def _delayed() -> None:
        await asyncio.sleep(0.15)
        await state.perform_shutdown("requested by client")

    asyncio.create_task(_delayed())
    return web.json_response({"ok": True, "stopping": True})


async def handle_remote_download(request: web.Request) -> web.Response:
    state: ColabProxyState = request.app[STATE_KEY]
    try:
        body = await request.json()
    except Exception:
        return web.json_response({"error": "Invalid JSON body"}, status=400)
    if not isinstance(body, dict):
        return web.json_response({"error": "JSON object required"}, status=400)

    url = body.get("url")
    category = body.get("category")
    filename = body.get("filename")
    expected_sha256 = body.get("expected_sha256")
    auth_header = body.get("auth_header")

    if not isinstance(url, str) or not isinstance(category, str) or not isinstance(filename, str):
        return web.json_response(
            {"error": "url, category, and filename are required strings"}, status=400
        )
    if expected_sha256 is not None:
        if not isinstance(expected_sha256, str):
            return web.json_response(
                {"error": "expected_sha256 must be a string"}, status=400
            )
        expected_sha256 = expected_sha256.strip() or None
        if expected_sha256 and (
            len(expected_sha256) != 64
            or any(c not in "0123456789abcdefABCDEF" for c in expected_sha256)
        ):
            return web.json_response(
                {"error": "expected_sha256 must be 64 hex characters"}, status=400
            )
    if auth_header is not None and not isinstance(auth_header, str):
        return web.json_response({"error": "auth_header must be a string"}, status=400)

    try:
        await validate_external_https_url(url)
        _cat_dir, dest = resolve_model_destination(state.models_dir, category, filename)
    except ValueError as exc:
        return web.json_response({"error": str(exc)}, status=400)

    if state.active_download_count() >= MAX_CONCURRENT_DOWNLOADS:
        return web.json_response(
            {"error": f"Too many concurrent downloads (max {MAX_CONCURRENT_DOWNLOADS})"},
            status=429,
        )

    state.mark_active()
    job_id = uuid.uuid4().hex
    part = dest.with_name(f"{dest.name}.{job_id[:8]}.part")
    job = DownloadJob(
        download_id=job_id,
        filename=filename,
        category=category,
        dest=dest,
        part=part,
    )
    state.downloads[job_id] = job
    job.task = asyncio.create_task(
        _run_download_job(state, job, url.strip(), expected_sha256, auth_header)
    )

    return web.json_response(
        {"download_id": job_id, "filename": filename, "status": job.status}
    )


async def handle_remote_download_status(request: web.Request) -> web.Response:
    state: ColabProxyState = request.app[STATE_KEY]
    job_id = request.match_info.get("download_id", "")
    job = state.downloads.get(job_id)
    if job is None:
        return web.json_response({"error": "Download not found"}, status=404)
    return web.json_response(job.to_json())


async def handle_remote_cancel_download(request: web.Request) -> web.Response:
    state: ColabProxyState = request.app[STATE_KEY]
    try:
        body = await request.json()
    except Exception:
        return web.json_response({"error": "Invalid JSON body"}, status=400)
    filename = body.get("filename") if isinstance(body, dict) else None
    if not isinstance(filename, str) or not filename.strip():
        return web.json_response({"error": "filename is required"}, status=400)

    cancelled = 0
    for job in state.downloads.values():
        if job.filename == filename and job.status == "downloading":
            job.cancelled = True
            if job.task and not job.task.done():
                job.task.cancel()
            cancelled += 1
    return web.json_response({"cancelled": cancelled})


async def handle_ws_proxy(request: web.Request) -> web.WebSocketResponse:
    state: ColabProxyState = request.app[STATE_KEY]
    assert state.client_session is not None

    client_ws = web.WebSocketResponse(
        max_msg_size=1 << 30,
        heartbeat=30.0,
    )
    await client_ws.prepare(request)

    upstream_base = state.comfy_url.replace("http://", "ws://", 1).replace(
        "https://", "wss://", 1
    )
    query = f"?{request.query_string}" if request.query_string else ""
    upstream_url = f"{upstream_base}/ws{query}"

    try:
        async with state.client_session.ws_connect(
            upstream_url,
            max_msg_size=1 << 30,
            heartbeat=30.0,
        ) as upstream_ws:

            async def client_to_upstream() -> None:
                async for msg in client_ws:
                    if msg.type == aiohttp.WSMsgType.TEXT:
                        state.mark_active()
                        await upstream_ws.send_str(msg.data)
                    elif msg.type == aiohttp.WSMsgType.BINARY:
                        state.mark_active()
                        await upstream_ws.send_bytes(msg.data)
                    elif msg.type == aiohttp.WSMsgType.CLOSE:
                        await upstream_ws.close()
                        break
                    elif msg.type == aiohttp.WSMsgType.ERROR:
                        break

            async def upstream_to_client() -> None:
                async for msg in upstream_ws:
                    if msg.type == aiohttp.WSMsgType.TEXT:
                        await client_ws.send_str(msg.data)
                    elif msg.type == aiohttp.WSMsgType.BINARY:
                        await client_ws.send_bytes(msg.data)
                    elif msg.type == aiohttp.WSMsgType.CLOSE:
                        await client_ws.close()
                        break
                    elif msg.type == aiohttp.WSMsgType.ERROR:
                        break

            t1 = asyncio.create_task(client_to_upstream())
            t2 = asyncio.create_task(upstream_to_client())
            done, pending = await asyncio.wait(
                [t1, t2], return_when=asyncio.FIRST_COMPLETED
            )
            for t in pending:
                t.cancel()
            for t in done:
                exc = t.exception()
                if exc and not isinstance(exc, asyncio.CancelledError):
                    raise exc
    except Exception:
        if not client_ws.closed:
            await client_ws.close(code=1011, message=b"Upstream connection failed")

    return client_ws


async def handle_http_proxy(request: web.Request) -> web.StreamResponse:
    state: ColabProxyState = request.app[STATE_KEY]
    assert state.client_session is not None

    if request.method == "POST" and any(
        request.path.startswith(prefix) for prefix in ACTIVE_POST_PREFIXES
    ):
        state.mark_active()

    target = f"{state.comfy_url}{request.path_qs}"
    headers = {
        k: v
        for k, v in request.headers.items()
        if k.lower() not in HOP_BY_HOP_HEADERS
    }

    body = await request.read()
    try:
        async with state.client_session.request(
            request.method,
            target,
            headers=headers,
            data=body if body else None,
            allow_redirects=False,
            auto_decompress=False,
            timeout=aiohttp.ClientTimeout(total=300),
        ) as upstream:
            resp = web.StreamResponse(status=upstream.status)
            for k, v in upstream.headers.items():
                if k.lower() not in HOP_BY_HOP_HEADERS:
                    resp.headers.add(k, v)
            resp.headers.setdefault("X-Content-Type-Options", "nosniff")
            await resp.prepare(request)
            async for chunk in upstream.content.iter_chunked(64 * 1024):
                await resp.write(chunk)
            await resp.write_eof()
            return resp
    except aiohttp.ClientError as exc:
        return web.json_response(
            {"error": f"ComfyUI upstream unreachable: {exc}"}, status=502
        )


async def idle_watchdog_loop(state: ColabProxyState) -> None:
    while not state.shutting_down:
        await asyncio.sleep(WATCHDOG_INTERVAL_SECS)
        if state.shutting_down or state.idle_shutdown_minutes <= 0:
            continue
        if state.active_download_count() > 0 or await state.probe_queue_busy():
            state.mark_active()
            continue
        remaining = state.idle_seconds_remaining()
        if remaining is not None and remaining <= 0:
            await state.perform_shutdown(
                f"idle for {state.idle_shutdown_minutes} minutes"
            )
            return


def create_app(state: ColabProxyState) -> web.Application:
    app = web.Application(
        middlewares=[auth_middleware],
        client_max_size=MAX_PROXY_REQUEST_BYTES,
    )
    app[STATE_KEY] = state

    async def on_startup(_app: web.Application) -> None:
        if state.client_session is None:
            state.client_session = aiohttp.ClientSession()
        state._watchdog_task = asyncio.create_task(idle_watchdog_loop(state))

    async def on_cleanup(_app: web.Application) -> None:
        if state._watchdog_task and not state._watchdog_task.done():
            state._watchdog_task.cancel()
        if state.client_session is not None:
            await state.client_session.close()
            state.client_session = None

    app.on_startup.append(on_startup)
    app.on_cleanup.append(on_cleanup)

    app.router.add_get("/mooshie/colab/status", handle_colab_status)
    app.router.add_post("/mooshie/colab/config", handle_colab_config)
    app.router.add_post("/mooshie/colab/shutdown", handle_colab_shutdown)
    app.router.add_post("/mooshie/remote/download", handle_remote_download)
    app.router.add_get(
        "/mooshie/remote/downloads/{download_id}", handle_remote_download_status
    )
    app.router.add_post(
        "/mooshie/remote/cancel_download", handle_remote_cancel_download
    )
    app.router.add_get("/ws", handle_ws_proxy)
    app.router.add_route("*", "/{tail:.*}", handle_http_proxy)
    return app


async def serve_forever(state: ColabProxyState, port: int) -> None:
    app = create_app(state)
    runner = web.AppRunner(app, access_log=None)
    state.runner = runner
    await runner.setup()
    # Bind strictly to 127.0.0.1 so only the tunnel reaches this listener.
    site = web.TCPSite(runner, "127.0.0.1", port)
    await site.start()
    print(f"[mooshie-colab] proxy listening on 127.0.0.1:{port}", flush=True)
    while not state.shutting_down:
        await asyncio.sleep(1.0)


def main() -> int:
    token = (os.environ.get("MOOSHIE_COLAB_TOKEN") or "").strip()
    if len(token) < 16:
        print(
            "Error: MOOSHIE_COLAB_TOKEN must be set to a secret token (>=16 chars).",
            file=sys.stderr,
        )
        return 1

    comfy_url = os.environ.get("MOOSHIE_COMFY_URL", "http://127.0.0.1:8188").strip()
    port = int(os.environ.get("MOOSHIE_PROXY_PORT", "8189"))
    models_dir = Path(
        os.environ.get("MOOSHIE_MODELS_DIR", "/content/ComfyUI/models")
    ).resolve()
    models_dir.mkdir(parents=True, exist_ok=True)
    drive_mounted = os.environ.get("MOOSHIE_DRIVE_MOUNTED", "0").lower() in {
        "1",
        "true",
        "yes",
    }
    idle_minutes = int(os.environ.get("MOOSHIE_IDLE_MINUTES", "15"))
    raw_pid = (os.environ.get("MOOSHIE_COMFY_PID") or "").strip()
    comfy_pid = int(raw_pid) if raw_pid.isdigit() else None
    disable_unassign = os.environ.get("MOOSHIE_DISABLE_UNASSIGN", "0") == "1"
    sentinel_raw = (os.environ.get("MOOSHIE_SHUTDOWN_SENTINEL") or "").strip()
    shutdown_sentinel = Path(sentinel_raw) if sentinel_raw else None

    state = ColabProxyState(
        token=token,
        comfy_url=comfy_url,
        models_dir=models_dir,
        drive_mounted=drive_mounted,
        idle_shutdown_minutes=idle_minutes,
        comfy_pid=comfy_pid,
        disable_unassign=disable_unassign,
        shutdown_sentinel=shutdown_sentinel,
    )

    try:
        asyncio.run(serve_forever(state, port))
    except KeyboardInterrupt:
        pass
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
