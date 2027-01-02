import hashlib
import json
import sys
import threading
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import helpers
from downloads import DownloadManager
from engines import EngineSupervisor
from manager import ApiError, Manager
from mcp import McpHandler
from models import SourceHttp, plan_model_download
from store import AppStore, FileLock, StoreError


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def model_fixture(web, name="Test Model", engine="llama.cpp", mode="chat", content=None, files=None, family=None, task=None):
    commit = "5" * 40
    if files is None:
        files = [("main.gguf", "main")]
    content = content or {}
    tree = []
    for path, _role in files:
        data = content.get(path, (path + "-data").encode())
        content[path] = data
        tree.append({"type": "file", "path": path, "size": len(data), "lfs": {"oid": sha(data), "size": len(data)}})

    def handler(url):
        if "/revision/" in url:
            return 200, {"content-type": "application/json"}, json.dumps({"sha": commit}).encode()
        if "/tree/" in url:
            return 200, {"content-type": "application/json"}, json.dumps(tree).encode()
        raise AssertionError(url)

    http = SourceHttp(handler)
    spec = {
        "name": name,
        "engine": engine,
        "mode": mode,
        "files": [
            {"source": "huggingface", "repo": "org/repo", "revision": "main", "path": path, "role": role}
            for path, role in files
        ],
    }
    if family:
        spec["family"] = family
    if task:
        spec["task"] = task
    plan = plan_model_download(http, spec)
    for item in plan["files"]:
        web.add(item["url"], content[item["local_path"]])
    return spec, http, plan


class ManagerEnv:
    def __init__(self, root, host=None, web=None, http=None, releases=None, probe=None):
        self.root = root
        self.data = root / "data"
        self.web = web or helpers.FakeWeb()
        self.host = host or helpers.FakeHostApi()
        self.releases = releases or {
            "llama.cpp": helpers.model_release_fixture("llama.cpp"),
            "audio.cpp": helpers.model_release_fixture("audio.cpp"),
            "stable-diffusion.cpp": helpers.model_release_fixture("stable-diffusion.cpp"),
        }
        self.store = AppStore(self.data)
        self.downloads = DownloadManager(self.store, self.web.open)
        responder = probe or (lambda port, path: (200, b"ok"))
        self.probe = responder
        self.supervisor = EngineSupervisor(
            self.store,
            helpers.FakeProcess,
            self._visit,
            start_timeout=2.0,
            probe_interval=0.02,
            host_api=self.host,
        )
        self.manager = Manager(
            self.data,
            self.host,
            release_fetcher=helpers.fake_release_fetcher(self.releases),
            model_http=http or SourceHttp(lambda url: (404, {}, b"{}")),
            download_manager=self.downloads,
            supervisor=self.supervisor,
        )
        self.manager_host = self.host

    def _visit(self, port, path):
        return self.probe(port, path)

    def close(self):
        self.manager.close()


class ManagerTests(unittest.TestCase):
    def setUp(self):
        self.root = helpers.temp_dir("manager")
        helpers.FakeProcess.instances = []
        helpers.FakeProcess.fail_start = False

    def tearDown(self):
        helpers.cleanup_dir(self.root)

    def wait_op(self, manager, op_id, statuses=("completed", "failed", "denied"), timeout=5.0):
        return helpers.wait_until(
            lambda: manager.operation_status({"operation_id": op_id})["status"] in statuses
            and manager.operation_status({"operation_id": op_id}),
            timeout=timeout,
        )

    def test_empty_state_is_offline_and_identity_loads_lazily(self):
        env = ManagerEnv(self.root)
        try:
            self.assertEqual(env.host.identity_calls, 0)
            state = env.manager.state()
            self.assertEqual(env.host.identity_calls, 1)
            self.assertEqual(state["generation"], 1)
            self.assertEqual(state["models"], [])
            self.assertEqual([item["id"] for item in state["catalog"]], ["lvdou-tts", "mili-tts", "sensevoice-small", "zhima-tts"])
            by_id = {item["id"]: item for item in state["catalog"]}
            self.assertEqual([item["id"] for item in by_id["sensevoice-small"]["runtimes"]], ["host-onnxruntime"])
            self.assertEqual(by_id["sensevoice-small"]["runtime"]["id"], "host-onnxruntime")
            self.assertEqual(by_id["sensevoice-small"]["start"]["endpoint"], "/api/asr")
            self.assertTrue(by_id["sensevoice-small"]["files"][0]["url"].startswith("https://modelscope.cn/"))
            self.assertEqual([item["id"] for item in by_id["mili-tts"]["runtimes"]], ["host-mili-tts"])
            self.assertEqual(by_id["mili-tts"]["runtime"]["id"], "host-mili-tts")
            self.assertEqual(len(state["runtimes"]), 4)
            self.assertEqual(
                [item["id"] for item in state["runtimes"]],
                ["host-lvdou-tts", "host-mili-tts", "host-onnxruntime", "host-zhima-tts"],
            )
            by_runtime = {item["id"]: item for item in state["runtimes"]}
            self.assertEqual(by_runtime["host-mili-tts"]["engine"], "mili-tts")
            self.assertEqual(by_runtime["host-zhima-tts"]["engine"], "zhima-tts")
            self.assertEqual(by_runtime["host-lvdou-tts"]["engine"], "lvdou-tts")
            self.assertEqual(by_runtime["host-onnxruntime"]["engine"], "onnxruntime")
            self.assertTrue(all(item["status"] == "ready" for item in state["runtimes"]))
            self.assertEqual(state["downloads"], [])
            self.assertEqual(state["instances"], [])
            self.assertEqual(state["operations"], [])
            listed = env.manager.runtime_list({})["runtimes"]
            self.assertEqual(
                [item["id"] for item in listed],
                ["host-lvdou-tts", "host-mili-tts", "host-onnxruntime", "host-zhima-tts"],
            )
            self.assertEqual(env.manager.model_list({})["models"], [])
            # No absolute paths in the snapshot.
            self.assertNotIn(str(self.root), json.dumps(state))
            env.host.fail_identity = True
            env.manager._generation = None
            with self.assertRaises(ApiError) as ctx:
                env.manager.state()
            self.assertEqual(ctx.exception.code, "SERVICE_FAILED")
        finally:
            env.close()

    def test_model_reveal_opens_files_dir_without_leaking_path(self):
        env = ManagerEnv(self.root)
        opened = []
        env.manager.open_path = opened.append
        try:
            model_id = "model-ready-1234567890"
            env.store.write_model_manifest(
                model_id,
                {
                    "name": "Ready",
                    "engine": "llama.cpp",
                    "mode": "chat",
                    "files": [{"role": "main", "path": "a.gguf", "size": 3}],
                },
            )
            files_dir = env.store.model_files_dir(model_id)
            files_dir.mkdir(parents=True, exist_ok=True)
            (files_dir / "a.gguf").write_bytes(b"abc")
            calls_before = len(env.host.approval_calls)
            result = env.manager.execute_action("model_reveal", {"model_id": model_id})
            self.assertEqual(result, {"ok": True})
            self.assertEqual(opened, [files_dir.resolve()])
            self.assertNotIn(str(self.root), json.dumps(result))
            self.assertEqual(len(env.host.approval_calls), calls_before)
            with self.assertRaises(ApiError) as missing:
                env.manager.execute_action("model_reveal", {"model_id": "missing-model-0000000000"})
            self.assertEqual(missing.exception.code, "NOT_FOUND")
            with self.assertRaises(ApiError) as extra:
                env.manager.execute_action("model_reveal", {"model_id": model_id, "path": "/tmp"})
            self.assertEqual(extra.exception.code, "INVALID_ARGUMENTS")
        finally:
            env.close()

    def test_pending_approval_dedupe_conflict_and_release(self):
        web = helpers.FakeWeb()
        spec, http, plan = model_fixture(web)
        host = helpers.FakeHostApi()
        host.behavior = "gate"
        host.gate = threading.Event()
        env = ManagerEnv(self.root, host=host, web=web, http=http)
        try:
            args = dict(spec, request_id="req-dl-1")
            result = env.manager.model_download(args)
            self.assertTrue(result["pending_approval"])
            self.assertEqual(result["status"], "pending_approval")
            op_id = result["operation_id"]
            self.assertTrue(helpers.wait_until(lambda: len(host.approval_calls) == 1, timeout=2))
            call = host.approval_calls[0]
            self.assertEqual(call["action"], "model_download")
            self.assertEqual(call["generation"], 1)
            self.assertEqual(len(call["operationDigest"]), 64)
            self.assertIn("Test Model", call["summary"])
            self.assertLessEqual(len(call["details"]), 4096)
            # Nothing was created before approval.
            self.assertFalse((env.store.models_dir / plan["model_id"]).exists())
            self.assertFalse(env.manager.state()["models"])
            # Repeat with the same request_id returns the same pending op.
            again = env.manager.model_download(args)
            self.assertEqual(again["operation_id"], op_id)
            self.assertEqual(len(host.approval_calls), 1)
            with self.assertRaises(StoreError) as ctx:
                env.manager.model_download(dict(args, name="Other"))
            self.assertEqual(ctx.exception.code, "CONFLICT")
            # Release the gate; approve executes once and links a download.
            host.gate.set()
            done = self.wait_op(env.manager, op_id)
            self.assertEqual(done["status"], "completed", done)
            download_id = done["download_id"]
            self.assertTrue(download_id)
            task = env.downloads.wait_for(download_id, timeout=5)
            self.assertEqual(task["phase"], "completed", task)
            listed = env.manager.model_list({"model_id": plan["model_id"]})["model"]
            self.assertEqual(listed["status"], "ready")
            self.assertEqual(listed["files"][0]["sha256"], sha(b"main.gguf-data"))
            # Repeating the same request_id after completion returns the same op.
            same = env.manager.model_download(args)
            self.assertEqual(same["operation_id"], op_id)
            self.assertEqual(same["status"], "completed")
            # Same content without request_id is deduped as an existing no-op.
            noop = env.manager.model_download(dict(spec))
            self.assertEqual(noop["status"], "completed")
            self.assertTrue(noop["result"].get("existing"))
            self.assertEqual(len(host.approval_calls), 1)
        finally:
            env.close()

    def test_download_reuses_existing_model_and_fetches_only_missing_files(self):
        web = helpers.FakeWeb()
        content = {
            "model_quant.onnx": b"MAIN" * 30,
            "tokens.json": b"[]",
            "am.mvn": b"mvn",
            "silero_vad.onnx": b"VAD!" * 30,
        }
        spec, http, plan = model_fixture(
            web,
            name="SenseVoice Small",
            engine="onnxruntime",
            mode="asr",
            family="sensevoice",
            files=[
                ("model_quant.onnx", "main"),
                ("tokens.json", "tokenizer"),
                ("am.mvn", "other"),
                ("silero_vad.onnx", "vad"),
            ],
            content=content,
        )
        old_id = "sensevoice-small-legacy01"
        env = ManagerEnv(self.root, web=web, http=http)
        try:
            env.store.write_model_manifest(
                old_id,
                {
                    "name": "SenseVoice Small",
                    "engine": "onnxruntime",
                    "mode": "asr",
                    "family": "sensevoice",
                    "source": "modelscope",
                    "repo": "iic/SenseVoiceSmall-onnx",
                    "revision": "master",
                    "identity_hash": "a" * 64,
                    "total_bytes": 3,
                    "files": [
                        {
                            "role": role,
                            "path": path,
                            "size": len(content[path]),
                            "sha256": sha(content[path]),
                            "verification": "sha256",
                            "source": "modelscope",
                            "repo": "iic/SenseVoiceSmall-onnx",
                            "revision": "master",
                            "remote_path": path,
                        }
                        for path, role in (
                            ("model_quant.onnx", "main"),
                            ("tokens.json", "tokenizer"),
                            ("am.mvn", "other"),
                        )
                    ],
                },
            )
            for path in ("model_quant.onnx", "tokens.json", "am.mvn"):
                target = env.store.model_files_dir(old_id) / path
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(content[path])
            calls_before = len(env.host.approval_calls)
            op = env.manager.execute_action("model_download", dict(spec, request_id="sv-patch"))
            self.assertFalse(op["pending_approval"])
            self.assertEqual(op["approval_state"], "not_required")
            self.assertEqual(len(env.host.approval_calls), calls_before)
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            self.assertEqual(done["result"]["model_id"], old_id)
            download_id = done.get("download_id") or done["result"].get("download_id")
            task = env.downloads.wait_for(download_id, timeout=5)
            self.assertEqual(task["phase"], "completed", task)
            fetched = [call["url"] for call in web.calls]
            self.assertTrue(any("silero_vad" in url for url in fetched), fetched)
            self.assertFalse(any(url.endswith("model_quant.onnx") for url in fetched), fetched)
            vad = env.store.model_files_dir(old_id) / "silero_vad.onnx"
            self.assertEqual(vad.read_bytes(), content["silero_vad.onnx"])
            self.assertEqual(
                (env.store.model_files_dir(old_id) / "model_quant.onnx").read_bytes(),
                content["model_quant.onnx"],
            )
            listed = env.manager.model_list({"model_id": old_id})["model"]
            self.assertEqual(listed["status"], "ready")
            self.assertIn("vad", {item["role"] for item in listed["files"]})
            self.assertNotIn(plan["model_id"], {item["id"] for item in env.manager.model_list({})["models"]})
        finally:
            env.close()

    def test_full_lifecycle_start_stop_busy_delete(self):
        web = helpers.FakeWeb()
        spec, http, plan = model_fixture(web)
        model_id = plan["model_id"]
        releases = {
            "llama.cpp": helpers.model_release_fixture("llama.cpp"),
            "audio.cpp": helpers.model_release_fixture("audio.cpp"),
            "stable-diffusion.cpp": helpers.model_release_fixture("stable-diffusion.cpp"),
        }
        build, _ = helpers.fake_zip_download_setup(web, "llama.cpp", "cuda", release=releases["llama.cpp"])
        runtime_id = build["runtime_id"]

        def probe(port, path):
            if path == "/health":
                return 200, b"ok"
            if path == "/v1/models":
                return 200, json.dumps({"data": [{"id": model_id}]}).encode()
            return 404, b""

        env = ManagerEnv(self.root, web=web, http=http, releases=releases, probe=probe)
        try:
            # App UI writes skip chat approval.
            op = env.manager.execute_action("runtime_install", {"engine": "llama.cpp", "backend": "cuda", "tag": "latest", "request_id": "rt-1"})
            self.assertFalse(op["pending_approval"])
            self.assertEqual(op["approval_state"], "not_required")
            self.assertEqual(len(env.host.approval_calls), 0)
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            self.assertEqual(done["result"]["runtime_id"], runtime_id)
            task = env.downloads.wait_for(done["download_id"], timeout=5)
            self.assertEqual(task["phase"], "completed", task)
            runtime = env.manager.runtime_list({"runtime_id": runtime_id})["runtime"]
            self.assertEqual(runtime["status"], "ready")
            self.assertEqual(runtime["engine"], "llama.cpp")
            self.assertEqual(runtime["occupied_by"], [])
            self.assertEqual(len(env.host.approval_calls), 0)

            # Model preflight failure directly (no operation, no popup).
            before = len(env.host.approval_calls)
            with self.assertRaises(ApiError) as ctx:
                env.manager.execute_action(
                    "engine_start", {"runtime_id": runtime_id, "model_ids": [model_id]}
                )
            self.assertEqual(ctx.exception.code, "NOT_FOUND")
            self.assertEqual(len(env.host.approval_calls), before)

            # Download model from the app UI: no chat approval.
            calls_before = len(env.host.approval_calls)
            op = env.manager.execute_action("model_download", dict(spec, request_id="mdl-1"))
            self.assertFalse(op["pending_approval"])
            self.assertEqual(op["approval_state"], "not_required")
            self.assertEqual(len(env.host.approval_calls), calls_before)
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            env.downloads.wait_for(done["download_id"], timeout=5)

            # UI Start skips chat approval.
            calls_before = len(env.host.approval_calls)
            op = env.manager.execute_action(
                "engine_start", {"runtime_id": runtime_id, "model_ids": [model_id], "request_id": "start-1"}
            )
            self.assertFalse(op["pending_approval"])
            self.assertEqual(op["approval_state"], "not_required")
            self.assertNotEqual(op["status"], "pending_approval")
            self.assertEqual(len(env.host.approval_calls), calls_before)
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            instance_id = done["result"]["instance_id"]
            ready = helpers.wait_until(
                lambda: env.manager.engine_status({"instance_id": instance_id})["instance"]["status"] == "ready"
                and env.manager.engine_status({"instance_id": instance_id})["instance"],
                timeout=3,
            )
            self.assertTrue(ready)
            self.assertTrue(ready["address"].startswith("http://127.0.0.1:"))
            self.assertTrue(ready["address"].endswith("/v1"))
            state = env.manager.state()
            model = next(m for m in state["models"] if m["id"] == model_id)
            self.assertEqual(model["occupied_by"], [instance_id])
            runtime_item = next(r for r in state["runtimes"] if r["id"] == runtime_id)
            self.assertEqual(runtime_item["occupied_by"], [instance_id])
            self.assertNotIn(str(self.root), json.dumps(state, ensure_ascii=False))
            self.assertNotIn("XGRASS_APP_TOKEN", json.dumps(state, ensure_ascii=False))

            # Delete while running fails directly with RESOURCE_BUSY and no popup.
            calls_before = len(env.host.approval_calls)
            with self.assertRaises(ApiError) as ctx:
                env.manager.execute_action("model_delete", {"model_id": model_id})
            self.assertEqual(ctx.exception.code, "RESOURCE_BUSY")
            with self.assertRaises(ApiError) as ctx2:
                env.manager.execute_action("runtime_delete", {"runtime_id": runtime_id})
            self.assertEqual(ctx2.exception.code, "RESOURCE_BUSY")
            self.assertEqual(len(env.host.approval_calls), calls_before)

            # Restart keeps the runtime, models and port.
            op = env.manager.execute_action("engine_restart", {"instance_id": instance_id, "request_id": "restart-1"})
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            self.assertEqual(done["result"]["previous_instance_id"], instance_id)
            self.assertEqual(done["result"]["port"], ready["port"])
            self.assertEqual(env.manager.engine_status({"instance_id": instance_id})["instance"]["status"], "stopped")
            instance_id = done["result"]["instance_id"]
            restarted = helpers.wait_until(
                lambda: env.manager.engine_status({"instance_id": instance_id})["instance"]["status"] == "ready"
                and env.manager.engine_status({"instance_id": instance_id})["instance"],
                timeout=3,
            )
            self.assertTrue(restarted)
            self.assertEqual(restarted["runtime_id"], runtime_id)
            self.assertEqual(restarted["model_ids"], [model_id])

            # Stop the single instance by id.
            op = env.manager.execute_action("engine_stop", {"instance_id": instance_id, "request_id": "stop-1"})
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            stopped = env.manager.engine_status({"instance_id": instance_id})["instance"]
            self.assertEqual(stopped["status"], "stopped")
            self.assertEqual(stopped["addresses"], {})
            # Repeated stop is a no-op without approval.
            calls_before = len(env.host.approval_calls)
            again = env.manager.execute_action("engine_stop", {"instance_id": instance_id})
            self.assertEqual(again["status"], "completed")
            self.assertTrue(again["result"].get("existing"))
            self.assertEqual(len(env.host.approval_calls), calls_before)

            # Delete both resources from the app UI: no chat approval.
            calls_before = len(env.host.approval_calls)
            op = env.manager.execute_action("model_delete", {"model_id": model_id, "request_id": "del-model"})
            self.assertFalse(op["pending_approval"])
            self.assertEqual(op["approval_state"], "not_required")
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            self.assertEqual(env.manager.model_list({})["models"], [])
            self.assertFalse(env.store.model_dir(model_id).exists())
            op = env.manager.execute_action("runtime_delete", {"runtime_id": runtime_id, "request_id": "del-rt"})
            self.assertFalse(op["pending_approval"])
            self.assertEqual(op["approval_state"], "not_required")
            self.assertEqual(len(env.host.approval_calls), calls_before)
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            leftover = env.manager.runtime_list({})["runtimes"]
            self.assertEqual(
                [item["id"] for item in leftover],
                ["host-lvdou-tts", "host-mili-tts", "host-onnxruntime", "host-zhima-tts"],
            )
            self.assertFalse(env.store.runtime_dir_for(runtime_id).exists())
        finally:
            env.close()

    def test_denial_timeout_generation_change_and_channel_failure_have_zero_side_effects(self):
        web = helpers.FakeWeb()
        spec, http, plan = model_fixture(web)
        host = helpers.FakeHostApi()
        env = ManagerEnv(self.root, host=host, web=web, http=http)
        try:
            host.behavior = "deny"
            op = env.manager.model_download(dict(spec, request_id="deny-1"))
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "denied")
            self.assertEqual(done["error"]["code"], "APPROVAL_DENIED")
            self.assertFalse((env.store.models_dir / plan["model_id"]).exists())
            # Denied operation is returned as-is; no retry of the write.
            same = env.manager.model_download(dict(spec, request_id="deny-1"))
            self.assertEqual(same["status"], "denied")
            self.assertEqual(len(host.approval_calls), 1)

            host.behavior = "timeout"
            op = env.manager.model_download(dict(spec, request_id="timeout-1"))
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "failed")
            self.assertEqual(done["error"]["code"], "APPROVAL_TIMEOUT")
            self.assertEqual(done["approval_state"], "expired")
            self.assertFalse((env.store.models_dir / plan["model_id"]).exists())

            host.behavior = "allow"
            host.identity_change_on_approval = 2
            op = env.manager.model_download(dict(spec, request_id="gen-1"))
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "denied")
            self.assertEqual(done["error"]["code"], "APPROVAL_DENIED")
            self.assertFalse((env.store.models_dir / plan["model_id"]).exists())

            # Restore generation for the channel failure case.
            host.generation = 1
            host.behavior = "error"
            op = env.manager.model_download(dict(spec, request_id="err-1"))
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "failed")
            self.assertFalse((env.store.models_dir / plan["model_id"]).exists())

            # Mismatched approval payload is rejected as well.
            host.behavior = lambda h, payload: h.approve_payload(payload, "allow") | {"operationDigest": "0" * 64}
            op = env.manager.model_download(dict(spec, request_id="mismatch-1"))
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "denied")
            self.assertFalse((env.store.models_dir / plan["model_id"]).exists())
        finally:
            env.close()

    def test_download_cancel_resume_and_busy_delete(self):
        web = helpers.FakeWeb()
        big = bytes(range(256)) * 12000
        spec, http, plan = model_fixture(web, content={"big.gguf": big}, files=[("big.gguf", "main")])
        model_id = plan["model_id"]
        host = helpers.FakeHostApi()
        env = ManagerEnv(self.root, host=host, web=web, http=http)
        try:
            web.delay = 0.02
            op = env.manager.execute_action("model_download", dict(spec, request_id="dl-big"))
            done = self.wait_op(env.manager, op["operation_id"])
            download_id = done["download_id"]
            helpers.wait_until(lambda: env.downloads.snapshot(download_id)["phase"] == "downloading", timeout=5)
            # Write a valid partial manifest to simulate an existing managed
            # resource identity; delete must still refuse while downloading.
            env.store.write_model_manifest(
                model_id,
                {
                    "name": "Test Model",
                    "engine": "llama.cpp",
                    "mode": "chat",
                    "identity_hash": plan["identity_hash"],
                    "files": [{"role": "main", "path": "big.gguf", "size": len(big)}],
                },
            )
            with self.assertRaises(ApiError) as ctx:
                env.manager.execute_action("model_delete", {"model_id": model_id})
            self.assertEqual(ctx.exception.code, "RESOURCE_BUSY")
            # App UI cancel skips chat approval.
            calls_before = len(env.host.approval_calls)
            op = env.manager.execute_action("download_cancel", {"download_id": download_id, "request_id": "cancel-1"})
            self.assertFalse(op["pending_approval"])
            self.assertEqual(op["approval_state"], "not_required")
            self.assertEqual(len(env.host.approval_calls), calls_before)
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            cancelled = env.downloads.wait_for(download_id, timeout=10)
            self.assertEqual(cancelled["phase"], "cancelled", cancelled)
            self.assertTrue(cancelled["resumable"])
            # Cancelling a finished/cancelled task again is a no-op.
            again = env.manager.execute_action("download_cancel", {"download_id": download_id})
            self.assertEqual(again["status"], "completed")
            self.assertTrue(again["result"].get("existing"))
            # Resubmit the same model request: resumes and completes.
            env.store.model_dir(model_id).joinpath("manifest.json").unlink()
            web.delay = 0.0
            op = env.manager.execute_action("model_download", dict(spec, request_id="dl-big-retry"))
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            finished = env.downloads.wait_for(done["download_id"], timeout=15)
            self.assertEqual(finished["phase"], "completed", finished)
            ranges = [c["headers"].get("range") for c in web.calls]
            self.assertTrue(any(r and r.startswith("bytes=") for r in ranges), ranges)
            # Cancelling a completed download is a direct error.
            with self.assertRaises(ApiError) as ctx2:
                env.manager.execute_action("download_cancel", {"download_id": done["download_id"]})
            self.assertEqual(ctx2.exception.code, "INVALID_ARGUMENTS")
        finally:
            env.close()

    def test_cross_process_lock_blocks_delete_and_preflight_port_errors(self):
        web = helpers.FakeWeb()
        spec, http, plan = model_fixture(web, files=[("main.gguf", "main")])
        env = ManagerEnv(self.root, web=web, http=http)
        try:
            op = env.manager.execute_action("model_download", dict(spec, request_id="m1"))
            done = self.wait_op(env.manager, op["operation_id"])
            env.downloads.wait_for(done["download_id"], timeout=5)
            model_id = plan["model_id"]
            lock = FileLock(env.store.model_dir(model_id) / ".lock").acquire(timeout=0)
            try:
                with self.assertRaises(ApiError) as ctx:
                    env.manager.execute_action("model_delete", {"model_id": model_id})
                self.assertEqual(ctx.exception.code, "RESOURCE_BUSY")
            finally:
                lock.release()
            with self.assertRaises(ApiError) as ctx:
                env.manager.execute_action("runtime_list", {"runtime_id": "rt-does-not-exist"})
            self.assertEqual(ctx.exception.code, "NOT_FOUND")
            with self.assertRaises(ApiError) as ctx:
                env.manager.execute_action("engine_start", {"runtime_id": "rt-x", "model_ids": []})
            self.assertEqual(ctx.exception.code, "INVALID_ARGUMENTS")
            with self.assertRaises(ApiError) as ctx:
                env.manager.execute_action("model_list", {"extra": 1})
            self.assertEqual(ctx.exception.code, "INVALID_ARGUMENTS")
            with self.assertRaises(ApiError) as ctx:
                env.manager.execute_action("nope", {})
            self.assertEqual(ctx.exception.code, "NOT_FOUND")
        finally:
            env.close()

    def test_engine_start_explicit_port_busy_fails_preflight_without_popup(self):
        web = helpers.FakeWeb()
        spec, http, plan = model_fixture(web)
        releases = {
            "llama.cpp": helpers.model_release_fixture("llama.cpp"),
            "audio.cpp": helpers.model_release_fixture("audio.cpp"),
            "stable-diffusion.cpp": helpers.model_release_fixture("stable-diffusion.cpp"),
        }
        build, _ = helpers.fake_zip_download_setup(web, "llama.cpp", "vulkan", release=releases["llama.cpp"])
        env = ManagerEnv(self.root, web=web, http=http, releases=releases)
        try:
            op = env.manager.execute_action("runtime_install", {"engine": "llama.cpp", "backend": "vulkan", "tag": releases["llama.cpp"]["tag_name"]})
            done = self.wait_op(env.manager, op["operation_id"])
            env.downloads.wait_for(done["download_id"], timeout=5)
            op = env.manager.execute_action("model_download", dict(spec))
            done = self.wait_op(env.manager, op["operation_id"])
            env.downloads.wait_for(done["download_id"], timeout=5)
            import socket

            sock = socket.socket()
            sock.bind(("127.0.0.1", 0))
            sock.listen(1)
            port = sock.getsockname()[1]
            try:
                calls = len(env.host.approval_calls)
                with self.assertRaises(ApiError) as ctx:
                    env.manager.execute_action(
                        "engine_start",
                        {"runtime_id": build["runtime_id"], "model_ids": [plan["model_id"]], "port": port},
                    )
                self.assertEqual(ctx.exception.code, "PORT_IN_USE")
                self.assertEqual(len(env.host.approval_calls), calls)
            finally:
                sock.close()
        finally:
            env.close()

    def test_mcp_tools_contract_and_business_errors(self):
        env = ManagerEnv(self.root)
        try:
            mcp = McpHandler(env.manager)
            tools = mcp.tools()
            names = [t["name"] for t in tools]
            expected = [
                "runtime_releases",
                "runtime_list",
                "model_files",
                "model_catalog",
                "model_list",
                "operation_status",
                "download_status",
                "engine_status",
                "runtime_install",
                "runtime_delete",
                "model_download",
                "model_delete",
                "download_cancel",
                "engine_start",
                "engine_stop",
            ]
            self.assertEqual(sorted(names), sorted(expected))
            read_only = {t["name"] for t in tools if t["annotations"]["readOnlyHint"]}
            self.assertEqual(
                read_only,
                {
                    "runtime_releases",
                    "runtime_list",
                    "model_files",
                    "model_catalog",
                    "model_list",
                    "operation_status",
                    "download_status",
                    "engine_status",
                },
            )
            for tool in tools:
                self.assertFalse(tool["inputSchema"]["additionalProperties"])
            status, payload = mcp.handle_message({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})
            self.assertEqual(status, 200)
            self.assertEqual(payload["result"]["serverInfo"]["name"], "local-models")
            status, payload = mcp.handle_message({"jsonrpc": "2.0", "method": "notifications/initialized"})
            self.assertEqual(status, 202)
            status, payload = mcp.handle_message({"jsonrpc": "2.0", "id": 2, "method": "ping"})
            self.assertEqual(payload["result"], {})
            status, payload = mcp.handle_message({"jsonrpc": "2.0", "id": 3, "method": "tools/list"})
            self.assertEqual(len(payload["result"]["tools"]), 15)
            status, payload = mcp.handle_message(
                {"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "model_list", "arguments": {}}}
            )
            self.assertFalse(payload["result"]["isError"])
            content = json.loads(payload["result"]["content"][0]["text"])
            self.assertEqual(content["models"], [])
            status, payload = mcp.handle_message(
                {"jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": {"name": "model_catalog", "arguments": {}}}
            )
            self.assertFalse(payload["result"]["isError"])
            catalog = json.loads(payload["result"]["content"][0]["text"])
            self.assertEqual(
                [item["id"] for item in catalog["models"]],
                ["lvdou-tts", "mili-tts", "sensevoice-small", "zhima-tts"],
            )
            sensevoice = next(item for item in catalog["models"] if item["id"] == "sensevoice-small")
            self.assertEqual(sensevoice["start"]["endpoint"], "/api/asr")
            status, payload = mcp.handle_message(
                {
                    "jsonrpc": "2.0",
                    "id": 9,
                    "method": "tools/call",
                    "params": {"name": "model_download", "arguments": {"catalog_id": "missing-preset"}},
                }
            )
            self.assertTrue(payload["result"]["isError"])
            self.assertIn("NOT_FOUND", payload["result"]["content"][0]["text"])
            status, payload = mcp.handle_message(
                {
                    "jsonrpc": "2.0",
                    "id": 5,
                    "method": "tools/call",
                    "params": {"name": "model_download", "arguments": {"name": "bad"}},
                }
            )
            self.assertTrue(payload["result"]["isError"])
            self.assertIn("INVALID_ARGUMENTS", payload["result"]["content"][0]["text"])
            status, payload = mcp.handle_message(
                {"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "nope", "arguments": {}}}
            )
            self.assertTrue(payload["result"]["isError"])
            status, payload = mcp.handle_message({"jsonrpc": "2.0", "id": 7, "method": "unknown/method"})
            self.assertEqual(payload["error"]["code"], -32601)
            self.assertEqual(env.host.identity_calls, 1)
        finally:
            env.close()

    def test_builtin_onnxruntime_start_stop_uses_host_api(self):
        env = ManagerEnv(self.root)
        try:
            with self.assertRaises(ApiError) as denied:
                env.manager.execute_action("runtime_delete", {"runtime_id": "host-onnxruntime"})
            self.assertEqual(denied.exception.code, "INVALID_ARGUMENTS")
            files = [
                {"role": "main", "path": "model_quant.onnx"},
                {"role": "tokenizer", "path": "tokens.json"},
                {"role": "other", "path": "am.mvn"},
                {"role": "vad", "path": "silero_vad.onnx"},
            ]
            env.store.write_model_manifest(
                "sv-small",
                {
                    "name": "SenseVoice",
                    "engine": "onnxruntime",
                    "mode": "asr",
                    "family": "sensevoice",
                    "source": "modelscope",
                    "repo": "iic/SenseVoiceSmall-onnx",
                    "revision": "master",
                    "identity_hash": "y" * 64,
                    "total_bytes": 9,
                    "files": [
                        {
                            "role": item["role"],
                            "path": item["path"],
                            "size": 3,
                            "sha256": "a" * 64,
                            "verification": "sha256",
                            "source": "modelscope",
                            "repo": "iic/SenseVoiceSmall-onnx",
                            "revision": "master",
                            "remote_path": item["path"],
                        }
                        for item in files
                    ],
                },
            )
            for item in files:
                target = env.store.model_files_dir("sv-small") / item["path"]
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(b"w" * 3)
            op = env.manager.execute_action(
                "engine_start",
                {"runtime_id": "host-onnxruntime", "model_ids": ["sv-small"], "request_id": "onnx-start"},
            )
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            instance_id = done["result"]["instance_id"]
            snap = env.manager.engine_status({"instance_id": instance_id})["instance"]
            self.assertEqual(snap["status"], "ready")
            self.assertEqual(snap["addresses"]["asr"], "http://127.0.0.1:9/api/asr")
            self.assertIn("sv-small", env.host.loaded_onnx)
            op = env.manager.execute_action("engine_stop", {"instance_id": instance_id, "request_id": "onnx-stop"})
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            self.assertNotIn("sv-small", env.host.loaded_onnx)
        finally:
            env.close()

    def test_builtin_mili_tts_start_stop_uses_host_api(self):
        env = ManagerEnv(self.root)
        try:
            with self.assertRaises(ApiError) as denied:
                env.manager.execute_action("runtime_delete", {"runtime_id": "host-mili-tts"})
            self.assertEqual(denied.exception.code, "INVALID_ARGUMENTS")
            files = [
                {"role": "main", "path": "mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf"},
                {"role": "yomi", "path": "mili-yomi-zh-q8_0.gguf"},
                {"role": "voice", "path": "mili-tts-zh-en-v0.3.0-suqing-pn1p0-q8_0.film.gguf"},
                {"role": "voice", "path": "mili-tts-zh-en-v0.3.0-linxi-pn1p0-q8_0.film.gguf"},
                {"role": "voice", "path": "mili-tts-zh-en-v0.3.0-luchuan-pn1p0-q8_0.film.gguf"},
            ]
            env.store.write_model_manifest(
                "mili-small",
                {
                    "name": "mili-tts",
                    "engine": "mili-tts",
                    "mode": "tts",
                    "family": "mili",
                    "source": "huggingface",
                    "repo": "kevinzhow/mili-tts",
                    "revision": "main",
                    "identity_hash": "y" * 64,
                    "total_bytes": 15,
                    "files": [
                        {
                            "role": item["role"],
                            "path": item["path"],
                            "size": 3,
                            "sha256": "a" * 64,
                            "verification": "sha256",
                            "source": "huggingface",
                            "repo": "kevinzhow/mili-tts",
                            "revision": "main",
                            "remote_path": item["path"],
                        }
                        for item in files
                    ],
                },
            )
            for item in files:
                target = env.store.model_files_dir("mili-small") / item["path"]
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(b"w" * 3)
            # MCP engine_start still requests chat approval.
            mcp_op = env.manager.engine_start(
                {"runtime_id": "host-mili-tts", "model_ids": ["mili-small"], "request_id": "tts-mcp"}
            )
            self.assertTrue(mcp_op["pending_approval"])
            done = self.wait_op(env.manager, mcp_op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            self.assertEqual(env.host.approval_calls[-1]["action"], "engine_start")
            instance_id = done["result"]["instance_id"]
            snap = env.manager.engine_status({"instance_id": instance_id})["instance"]
            self.assertEqual(snap["status"], "ready")
            self.assertEqual(snap["addresses"]["tts"], "http://127.0.0.1:9/api/tts")
            self.assertIn("mili-small", env.host.loaded_tts)
            stop = env.manager.execute_action("engine_stop", {"instance_id": instance_id, "request_id": "tts-mcp-stop"})
            self.assertFalse(stop["pending_approval"])
            done = self.wait_op(env.manager, stop["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            self.assertNotIn("mili-small", env.host.loaded_tts)
            # App UI writes skip approval.request.
            calls_before = len(env.host.approval_calls)
            op = env.manager.execute_action(
                "engine_start",
                {"runtime_id": "host-mili-tts", "model_ids": ["mili-small"], "request_id": "tts-start"},
            )
            self.assertFalse(op["pending_approval"])
            self.assertEqual(op["approval_state"], "not_required")
            self.assertEqual(len(env.host.approval_calls), calls_before)
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            instance_id = done["result"]["instance_id"]
            snap = env.manager.engine_status({"instance_id": instance_id})["instance"]
            self.assertEqual(snap["status"], "ready")
            self.assertIn("mili-small", env.host.loaded_tts)
            op = env.manager.execute_action("engine_stop", {"instance_id": instance_id, "request_id": "tts-stop"})
            self.assertFalse(op["pending_approval"])
            self.assertEqual(len(env.host.approval_calls), calls_before)
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            self.assertNotIn("mili-small", env.host.loaded_tts)
        finally:
            env.close()

    def test_tts_status_and_set_voice_skip_approval(self):
        env = ManagerEnv(self.root)
        try:
            status = env.manager.execute_action("tts_status", {})
            self.assertEqual(status["voice"], "suqing")
            self.assertEqual(status["engine"], "mili-tts")
            self.assertEqual(len(status["voices"]), 3)
            result = env.manager.execute_action("tts_set_voice", {"voice": "linxi", "model_id": "mili-small"})
            self.assertEqual(result["voice"], "linxi")
            self.assertEqual(env.host.tts_voice, "linxi")
            self.assertEqual(env.manager.execute_action("tts_status", {})["voice"], "linxi")
            snap = env.manager.state()
            self.assertEqual(snap["tts_voice"], "linxi")
            self.assertEqual(snap["tts_voices"]["mili-small"], "linxi")
            result = env.manager.execute_action(
                "tts_set_voice",
                {"voice": "linxi", "model_id": "mili-small", "mix": {"pitch": 2, "place": "phone"}},
            )
            self.assertEqual(result["mix"]["place"], "phone")
            self.assertEqual(env.manager.state()["tts_mix"]["place"], "phone")
            self.assertEqual(env.manager.state()["tts_mixes"]["mili-small"]["pitch"], 2)
            self.assertEqual(len(env.host.approval_calls), 0)
            with self.assertRaises(ApiError) as missing:
                env.manager.execute_action("tts_set_voice", {})
            self.assertEqual(missing.exception.code, "INVALID_ARGUMENTS")
            with self.assertRaises(ApiError) as extra:
                env.manager.execute_action("tts_status", {"voice": "linxi"})
            self.assertEqual(extra.exception.code, "INVALID_ARGUMENTS")
        finally:
            env.close()

    def test_mili_tts_start_reuses_last_selected_voice(self):
        env = ManagerEnv(self.root)
        try:
            files = [
                {"role": "main", "path": "mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf"},
                {"role": "yomi", "path": "mili-yomi-zh-q8_0.gguf"},
                {"role": "voice", "path": "mili-tts-zh-en-v0.3.0-suqing-pn1p0-q8_0.film.gguf"},
                {"role": "voice", "path": "mili-tts-zh-en-v0.3.0-linxi-pn1p0-q8_0.film.gguf"},
                {"role": "voice", "path": "mili-tts-zh-en-v0.3.0-luchuan-pn1p0-q8_0.film.gguf"},
            ]
            env.store.write_model_manifest(
                "mili-small",
                {
                    "name": "mili-tts",
                    "engine": "mili-tts",
                    "mode": "tts",
                    "family": "mili",
                    "source": "huggingface",
                    "repo": "kevinzhow/mili-tts",
                    "revision": "main",
                    "identity_hash": "y" * 64,
                    "total_bytes": 15,
                    "files": [
                        {
                            "role": item["role"],
                            "path": item["path"],
                            "size": 3,
                            "sha256": "a" * 64,
                            "verification": "sha256",
                            "source": "huggingface",
                            "repo": "kevinzhow/mili-tts",
                            "revision": "main",
                            "remote_path": item["path"],
                        }
                        for item in files
                    ],
                },
            )
            for item in files:
                target = env.store.model_files_dir("mili-small") / item["path"]
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(b"w" * 3)
            env.manager.execute_action("tts_set_voice", {"voice": "luchuan", "model_id": "mili-small"})
            self.assertEqual(env.host.tts_voice, "luchuan")
            env.host.tts_voice = "suqing"
            op = env.manager.execute_action(
                "engine_start",
                {"runtime_id": "host-mili-tts", "model_ids": ["mili-small"], "request_id": "tts-reuse"},
            )
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            self.assertEqual(env.host.tts_voice, "luchuan")
            instance_id = done["result"]["instance_id"]
            stop = env.manager.execute_action("engine_stop", {"instance_id": instance_id, "request_id": "tts-reuse-stop"})
            done = self.wait_op(env.manager, stop["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            op = env.manager.execute_action(
                "engine_start",
                {
                    "runtime_id": "host-mili-tts",
                    "model_ids": ["mili-small"],
                    "voice": "linxi",
                    "request_id": "tts-explicit",
                },
            )
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            self.assertEqual(env.host.tts_voice, "linxi")
            self.assertEqual(env.manager.state()["tts_voices"]["mili-small"], "linxi")

            # Restart reloads the same model on the same runtime with the chosen voice.
            instance_id = done["result"]["instance_id"]
            calls_before = len(env.host.approval_calls)
            env.host.host_calls.clear()
            op = env.manager.execute_action(
                "engine_restart", {"instance_id": instance_id, "voice": "suqing", "request_id": "tts-restart"}
            )
            self.assertEqual(op["kind"], "engine_start")
            self.assertEqual(op["resource_ids"]["model_ids"], ["mili-small"])
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "completed", done)
            self.assertEqual(len(env.host.approval_calls), calls_before)
            self.assertEqual(
                [c["capability"] for c in env.host.host_calls if c["method"] == "POST"],
                ["tts.unload", "tts.voice", "tts.load"],
            )
            self.assertEqual(env.host.tts_voice, "suqing")
            self.assertIn("mili-small", env.host.loaded_tts)
            self.assertEqual(env.manager.engine_status({"instance_id": instance_id})["instance"]["status"], "stopped")
            restarted = env.manager.engine_status({"instance_id": done["result"]["instance_id"]})["instance"]
            self.assertEqual(restarted["status"], "ready")
            self.assertEqual(restarted["runtime_id"], "host-mili-tts")
            self.assertEqual(restarted["model_ids"], ["mili-small"])

            # A stale instance id must not start a second copy.
            op = env.manager.execute_action("engine_restart", {"instance_id": instance_id, "request_id": "tts-restart-stale"})
            done = self.wait_op(env.manager, op["operation_id"])
            self.assertEqual(done["status"], "failed", done)
            self.assertEqual(done["error"]["code"], "RESOURCE_BUSY")
        finally:
            env.close()


if __name__ == "__main__":
    unittest.main()
