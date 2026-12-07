#!/usr/bin/env python3
"""Unit tests for MooshieUI Colab worker proxy and notebook."""

from __future__ import annotations

import asyncio
import gzip
import json
import sys
import tempfile
import unittest
import urllib.parse
from pathlib import Path
from unittest import mock

import aiohttp
from aiohttp import web

COLAB_DIR = Path(__file__).resolve().parent
if str(COLAB_DIR) not in sys.path:
    sys.path.insert(0, str(COLAB_DIR))

import worker_proxy  # noqa: E402


class ValidationTests(unittest.TestCase):
    def test_safe_model_destinations_and_rejections(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cat_dir, dest = worker_proxy.resolve_model_destination(
                root, "loras", "sub/style.safetensors"
            )
            self.assertEqual(cat_dir, (root / "loras").resolve())
            self.assertEqual(dest, (root / "loras" / "sub" / "style.safetensors").resolve())

            for bad_cat, bad_name in [
                ("custom_nodes", "bad.py"),
                ("../custom_nodes", "bad.py"),
                ("loras", "../evil.safetensors"),
                ("loras", "/abs.safetensors"),
                ("loras", "sub\\evil.safetensors"),
                ("loras", "a\x00b.safetensors"),
                ("loras", ""),
                ("loras", "."),
            ]:
                with self.assertRaises(ValueError, msg=f"{bad_cat}/{bad_name}"):
                    worker_proxy.resolve_model_destination(root, bad_cat, bad_name)

    def test_notebook_is_valid_nbformat_with_safeguards(self) -> None:
        nb_path = COLAB_DIR / "mooshieui_colab_worker.ipynb"
        nb = json.loads(nb_path.read_text(encoding="utf-8"))
        self.assertEqual(nb.get("nbformat"), 4)
        self.assertGreaterEqual(len(nb.get("cells", [])), 2)
        code = "".join(nb["cells"][1]["source"])
        self.assertIn('COMFYUI_REF = "v0.47.0"', code)
        self.assertIn("PAID_COMPUTE_UNITS_CONFIRMED", code)
        self.assertIn("MOUNT_GOOGLE_DRIVE", code)
        self.assertIn("runtime.unassign()", code)
        self.assertNotIn("eval(", code)


class ProxyServerTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self) -> None:
        self.tmpdir = tempfile.TemporaryDirectory()
        self.models_dir = Path(self.tmpdir.name) / "models"
        self.models_dir.mkdir(parents=True, exist_ok=True)
        self.sentinel = Path(self.tmpdir.name) / "shutdown.flag"
        self.token = "test-secret-token-with-enough-entropy-123456"
        self.prompts_received: list[dict] = []

        # Mock local ComfyUI upstream on 127.0.0.1
        async def handle_stats(_req: web.Request) -> web.Response:
            return web.json_response(
                {
                    "system": {"comfyui_version": "0.47.0"},
                    "devices": [
                        {
                            "name": "cuda:0 NVIDIA L4",
                            "vram_total": 24 * 1024 * 1024 * 1024,
                            "vram_free": 20 * 1024 * 1024 * 1024,
                        }
                    ],
                }
            )

        async def handle_queue(_req: web.Request) -> web.Response:
            return web.json_response({"queue_running": [], "queue_pending": []})

        async def handle_prompt(req: web.Request) -> web.Response:
            body = await req.json()
            self.prompts_received.append(body)
            return web.json_response({"prompt_id": "colab-prompt-1"})

        async def handle_gzip(_req: web.Request) -> web.Response:
            raw = gzip.compress(json.dumps({"CLIPTextEncode": {}}).encode("utf-8"))
            return web.Response(
                body=raw,
                headers={"Content-Type": "application/json", "Content-Encoding": "gzip"},
            )

        async def handle_ws(req: web.Request) -> web.WebSocketResponse:
            ws = web.WebSocketResponse()
            await ws.prepare(req)
            await ws.send_json({"type": "status", "data": {"status": {"exec_info": {"queue_remaining": 0}}}})
            async for msg in ws:
                if msg.type == aiohttp.WSMsgType.TEXT:
                    await ws.send_str(f"echo:{msg.data}")
            return ws

        comfy_app = web.Application()
        comfy_app.router.add_get("/system_stats", handle_stats)
        comfy_app.router.add_get("/queue", handle_queue)
        comfy_app.router.add_post("/prompt", handle_prompt)
        comfy_app.router.add_get("/object_info_gz", handle_gzip)
        comfy_app.router.add_get("/ws", handle_ws)
        self.comfy_runner = web.AppRunner(comfy_app)
        await self.comfy_runner.setup()
        self.comfy_site = web.TCPSite(self.comfy_runner, "127.0.0.1", 0)
        await self.comfy_site.start()
        comfy_port = self.comfy_site._server.sockets[0].getsockname()[1]

        self.shutdown_event = asyncio.Event()
        self.unassigned = False

        def fake_unassign() -> None:
            self.unassigned = True

        self.state = worker_proxy.ColabProxyState(
            token=self.token,
            comfy_url=f"http://127.0.0.1:{comfy_port}",
            models_dir=self.models_dir,
            drive_mounted=True,
            idle_shutdown_minutes=15,
            disable_unassign=False,
            unassign_fn=fake_unassign,
            shutdown_sentinel=self.sentinel,
            on_shutdown_complete=self.shutdown_event,
        )
        proxy_app = worker_proxy.create_app(self.state)
        self.proxy_runner = web.AppRunner(proxy_app)
        self.state.runner = self.proxy_runner
        await self.proxy_runner.setup()
        self.proxy_site = web.TCPSite(self.proxy_runner, "127.0.0.1", 0)
        await self.proxy_site.start()
        self.proxy_port = self.proxy_site._server.sockets[0].getsockname()[1]
        self.base_url = f"http://127.0.0.1:{self.proxy_port}"
        self.client = aiohttp.ClientSession()

    async def asyncTearDown(self) -> None:
        await self.client.close()
        if not self.state.shutting_down:
            await self.proxy_runner.cleanup()
        await self.comfy_runner.cleanup()
        self.tmpdir.cleanup()

    def auth_headers(self) -> dict[str, str]:
        return {"Authorization": f"Bearer {self.token}"}

    async def test_auth_required_and_rate_limited(self) -> None:
        async with self.client.get(f"{self.base_url}/system_stats") as resp:
            self.assertEqual(resp.status, 401)

        async with self.client.get(
            f"{self.base_url}/system_stats",
            headers={"Authorization": "Bearer wrong-token"},
        ) as resp:
            self.assertEqual(resp.status, 401)

        for _ in range(worker_proxy.AUTH_FAIL_MAX_PER_WINDOW):
            async with self.client.get(
                f"{self.base_url}/system_stats",
                headers={"Authorization": "Bearer wrong-token"},
            ) as resp:
                self.assertIn(resp.status, (401, 429))

        async with self.client.get(
            f"{self.base_url}/system_stats",
            headers=self.auth_headers(),
        ) as resp:
            self.assertEqual(resp.status, 429)

    async def test_proxy_http_ws_and_idle_activity(self) -> None:
        self.state.last_active_monotonic -= 300
        before_poll = self.state.last_active_monotonic

        async with self.client.get(
            f"{self.base_url}/system_stats", headers=self.auth_headers()
        ) as resp:
            self.assertEqual(resp.status, 200)
            data = await resp.json()
            self.assertEqual(data["system"]["comfyui_version"], "0.47.0")

        async with self.client.get(
            f"{self.base_url}/object_info_gz", headers=self.auth_headers()
        ) as resp:
            self.assertEqual(resp.status, 200)
            gz_data = await resp.json()
            self.assertEqual(gz_data, {"CLIPTextEncode": {}})

        # Passive GET must not reset idle timer.
        self.assertEqual(self.state.last_active_monotonic, before_poll)

        async with self.client.post(
            f"{self.base_url}/prompt",
            headers=self.auth_headers(),
            json={"prompt": {"1": {}}},
        ) as resp:
            self.assertEqual(resp.status, 200)
            body = await resp.json()
            self.assertEqual(body["prompt_id"], "colab-prompt-1")

        self.assertGreater(self.state.last_active_monotonic, before_poll)

        async with self.client.ws_connect(
            f"ws://127.0.0.1:{self.proxy_port}/ws?clientId=test",
            headers=self.auth_headers(),
        ) as ws:
            first = await ws.receive_json()
            self.assertEqual(first["type"], "status")
            await ws.send_str("ping")
            echoed = await ws.receive_str()
            self.assertEqual(echoed, "echo:ping")

    async def test_colab_status_config_and_shutdown(self) -> None:
        async with self.client.get(
            f"{self.base_url}/mooshie/colab/status", headers=self.auth_headers()
        ) as resp:
            self.assertEqual(resp.status, 200)
            status = await resp.json()
            self.assertEqual(status["provider"], "colab")
            self.assertTrue(status["drive_mounted"])
            self.assertTrue(status["remote_downloads_supported"])
            self.assertEqual(status["idle_shutdown_minutes"], 15)

        async with self.client.post(
            f"{self.base_url}/mooshie/colab/config",
            headers=self.auth_headers(),
            json={"idle_shutdown_minutes": 3},
        ) as resp:
            self.assertEqual(resp.status, 400)

        async with self.client.post(
            f"{self.base_url}/mooshie/colab/config",
            headers=self.auth_headers(),
            json={"idle_shutdown_minutes": 45},
        ) as resp:
            self.assertEqual(resp.status, 200)
            updated = await resp.json()
            self.assertEqual(updated["idle_shutdown_minutes"], 45)

        async with self.client.post(
            f"{self.base_url}/mooshie/colab/shutdown", headers=self.auth_headers()
        ) as resp:
            self.assertEqual(resp.status, 200)

        await asyncio.wait_for(self.shutdown_event.wait(), timeout=3.0)
        self.assertTrue(self.unassigned)
        self.assertTrue(self.sentinel.exists())

    async def test_download_rejects_ssrf_and_traversal_and_completes_valid_file(self) -> None:
        for bad_url in [
            "http://example.com/model.safetensors",
            "https://127.0.0.1/model.safetensors",
            "https://169.254.169.254/latest/meta-data/",
            "https://10.0.0.5/model.safetensors",
            "https://localhost/model.safetensors",
        ]:
            async with self.client.post(
                f"{self.base_url}/mooshie/remote/download",
                headers=self.auth_headers(),
                json={
                    "url": bad_url,
                    "category": "loras",
                    "filename": "test.safetensors",
                },
            ) as resp:
                self.assertEqual(resp.status, 400, f"expected 400 for {bad_url}")

        async with self.client.post(
            f"{self.base_url}/mooshie/remote/download",
            headers=self.auth_headers(),
            json={
                "url": "https://example.com/model.safetensors",
                "category": "custom_nodes",
                "filename": "evil.py",
            },
        ) as resp:
            self.assertEqual(resp.status, 400)

        # Serve a real model payload on 127.0.0.1 and patch URL check for this unit test.
        payload = b"safetensors-mock-payload-bytes" * 64
        import hashlib

        digest = hashlib.sha256(payload).hexdigest()

        async def handle_file(_req: web.Request) -> web.Response:
            return web.Response(
                body=payload,
                content_type="application/octet-stream",
                headers={"Content-Length": str(len(payload))},
            )

        file_app = web.Application()
        file_app.router.add_get("/test_lora.safetensors", handle_file)
        file_runner = web.AppRunner(file_app)
        await file_runner.setup()
        file_site = web.TCPSite(file_runner, "127.0.0.1", 0)
        await file_site.start()
        file_port = file_site._server.sockets[0].getsockname()[1]

        try:
            async def fake_validate(raw_url: str) -> urllib.parse.SplitResult:
                return urllib.parse.urlsplit(raw_url)

            with mock.patch.object(
                worker_proxy, "validate_external_https_url", side_effect=fake_validate
            ):
                async with self.client.post(
                    f"{self.base_url}/mooshie/remote/download",
                    headers=self.auth_headers(),
                    json={
                        "url": f"http://127.0.0.1:{file_port}/test_lora.safetensors",
                        "category": "loras",
                        "filename": "sub/test_lora.safetensors",
                        "expected_sha256": digest,
                    },
                ) as resp:
                    self.assertEqual(resp.status, 200)
                    started = await resp.json()
                    dl_id = started["download_id"]

                for _ in range(40):
                    async with self.client.get(
                        f"{self.base_url}/mooshie/remote/downloads/{dl_id}",
                        headers=self.auth_headers(),
                    ) as resp:
                        self.assertEqual(resp.status, 200)
                        st = await resp.json()
                        if st["status"] != "downloading":
                            break
                    await asyncio.sleep(0.05)

                self.assertEqual(st["status"], "completed")
                saved = self.models_dir / "loras" / "sub" / "test_lora.safetensors"
                self.assertTrue(saved.exists())
                self.assertEqual(saved.read_bytes(), payload)
        finally:
            await file_runner.cleanup()


if __name__ == "__main__":
    unittest.main()
