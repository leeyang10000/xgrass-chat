import json
import os
import socket
import sys
import threading
import time
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import helpers
from engines import (
    EngineSupervisor,
    build_audio_command,
    build_llama_command,
    build_sd_command,
    parse_sd_capabilities,
    validate_port,
)
from processes import ProcessTree, minimal_env, read_tail, sanitize_log
from store import AppStore, FileLock, StoreError


def make_runtime(store: AppStore, runtime_id="rt-test", engine="llama.cpp", backend="cuda", entry="llama-server.exe"):
    store.write_runtime_manifest(
        runtime_id,
        {
            "engine": engine,
            "backend": backend,
            "tag": "b1",
            "variant": "cuda-12.4" if backend == "cuda" else "vulkan",
            "identity_hash": "x" * 64,
            "entry": entry,
            "dependencies": [],
            "assets": [],
            "total_bytes": 10,
        },
    )
    bin_dir = store.runtime_bin_dir(runtime_id)
    (bin_dir / entry).parent.mkdir(parents=True, exist_ok=True)
    (bin_dir / entry).write_bytes(b"exe")
    return runtime_id


def make_model(store: AppStore, model_id="model-a", engine="llama.cpp", mode="chat", files=None, family=None, task=None):
    files = files or [{"role": "main", "path": "main.gguf"}]
    manifest = {
        "name": model_id,
        "engine": engine,
        "mode": mode,
        "family": family,
        "task": task,
        "source": "huggingface",
        "repo": "org/repo",
        "revision": "r1",
        "identity_hash": "y" * 64,
        "total_bytes": len(files) * 10,
        "files": [
            {
                "role": f["role"],
                "path": f["path"],
                "size": 3,
                "sha256": "a" * 64,
                "verification": "sha256",
                "source": "huggingface",
                "repo": "org/repo",
                "revision": "r1",
                "remote_path": f["path"],
            }
            for f in files
        ],
    }
    store.write_model_manifest(model_id, manifest)
    for f in files:
        target = store.model_files_dir(model_id) / f["path"]
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(b"w" * 3)
    return model_id


class ProbeRecorder:
    def __init__(self, responder):
        self.responder = responder
        self.calls = []

    def __call__(self, port, path):
        self.calls.append((port, path))
        return self.responder(port, path)


class EngineTests(unittest.TestCase):
    def setUp(self):
        self.root = helpers.temp_dir("engine")
        self.store = AppStore(self.root / "data")
        helpers.FakeProcess.instances = []
        helpers.FakeProcess.fail_start = False

    def tearDown(self):
        helpers.cleanup_dir(self.root)

    def test_llama_commands_for_all_modes_and_shards(self):
        rt = make_runtime(self.store)
        manifest = self.store.read_runtime_manifest(rt)
        model = make_model(self.store)
        model_manifest = self.store.read_model_manifest(model)
        cmd = build_llama_command(self.store, rt, manifest, model, model_manifest, 18080)
        self.assertEqual(cmd[0], str(self.store.runtime_bin_dir(rt) / "llama-server.exe"))
        self.assertIn("--host", cmd)
        self.assertEqual(cmd[cmd.index("--host") + 1], "127.0.0.1")
        self.assertEqual(cmd[cmd.index("--port") + 1], "18080")
        self.assertEqual(cmd[cmd.index("-m") + 1], str(self.store.model_files_dir(model) / "main.gguf"))
        self.assertEqual(cmd[cmd.index("--alias") + 1], model)
        self.assertNotIn("--embedding", cmd)

        for mode, flag in (("embedding", "--embedding"), ("rerank", "--reranking")):
            mid = make_model(self.store, f"model-{mode}", mode=mode)
            c = build_llama_command(self.store, rt, manifest, mid, self.store.read_model_manifest(mid), 1234)
            self.assertIn(flag, c)

        vision = make_model(
            self.store,
            "model-vision",
            mode="vision",
            files=[{"role": "main", "path": "main.gguf"}, {"role": "mmproj", "path": "mmproj.gguf"}],
        )
        c = build_llama_command(self.store, rt, manifest, vision, self.store.read_model_manifest(vision), 1234)
        self.assertIn("--mmproj", c)
        self.assertTrue(c[c.index("--mmproj") + 1].endswith("mmproj.gguf"))

        shards = make_model(
            self.store,
            "model-shards",
            files=[
                {"role": "main", "path": "shard-00001-of-00002.gguf"},
                {"role": "main", "path": "shard-00002-of-00002.gguf"},
            ],
        )
        c = build_llama_command(self.store, rt, manifest, shards, self.store.read_model_manifest(shards), 1234)
        self.assertTrue(c[c.index("-m") + 1].endswith("shard-00001-of-00002.gguf"))

        bad_shards = make_model(
            self.store,
            "model-bad-shards",
            files=[
                {"role": "main", "path": "a.gguf"},
                {"role": "main", "path": "b.gguf"},
            ],
        )
        with self.assertRaises(StoreError) as ctx:
            build_llama_command(self.store, rt, manifest, bad_shards, self.store.read_model_manifest(bad_shards), 1234)
        self.assertEqual(ctx.exception.code, "MODEL_INCOMPATIBLE")

        wrong_engine = make_model(self.store, "model-sd", engine="stable-diffusion.cpp", mode="image", files=[{"role": "checkpoint", "path": "m.safetensors"}])
        with self.assertRaises(StoreError):
            build_llama_command(self.store, rt, manifest, wrong_engine, self.store.read_model_manifest(wrong_engine), 1234)

    def test_audio_command_and_multi_model_config(self):
        rt = make_runtime(self.store, "rt-audio", engine="audio.cpp", entry="audiocpp_server.exe")
        manifest = self.store.read_runtime_manifest(rt)
        m1 = make_model(
            self.store,
            "audio-tts",
            engine="audio.cpp",
            mode="tts",
            family="kokoro",
            task="tts",
            files=[{"role": "main", "path": "tts/model.onnx"}],
        )
        m2 = make_model(
            self.store,
            "audio-asr",
            engine="audio.cpp",
            mode="asr",
            family="whisper",
            task="asr",
            files=[{"role": "main", "path": "asr/model.bin"}],
        )
        instance_dir = self.root.resolve() / "inst"
        cmd, config = build_audio_command(
            self.store,
            rt,
            manifest,
            [(m1, self.store.read_model_manifest(m1)), (m2, self.store.read_model_manifest(m2))],
            18090,
            instance_dir,
        )
        self.assertEqual(cmd, [str(self.store.runtime_bin_dir(rt) / "audiocpp_server.exe"), "--config", "server.json", "--no-ui"])
        saved = json.loads((instance_dir / "server.json").read_text(encoding="utf-8"))
        self.assertEqual(saved["host"], "127.0.0.1")
        self.assertEqual(saved["port"], 18090)
        self.assertEqual(saved["backend"], "cuda")
        self.assertTrue(saved["lazy_load"])
        self.assertEqual([m["id"] for m in saved["models"]], [m1, m2])
        self.assertEqual([m["family"] for m in saved["models"]], ["kokoro", "whisper"])
        self.assertEqual([m["task"] for m in saved["models"]], ["tts", "asr"])
        for item in saved["models"]:
            self.assertFalse(Path(item["path"]).is_absolute())
            self.assertTrue((instance_dir / item["path"]).exists())

    def test_sd_commands_checkpoint_and_diffusion_and_capability_prefixes(self):
        rt = make_runtime(self.store, "rt-sd", engine="stable-diffusion.cpp", entry="sd-server.exe")
        manifest = self.store.read_runtime_manifest(rt)
        checkpoint = make_model(
            self.store,
            "sd-ckpt",
            engine="stable-diffusion.cpp",
            mode="image",
            files=[{"role": "checkpoint", "path": "model.safetensors"}],
        )
        cmd = build_sd_command(self.store, rt, manifest, checkpoint, self.store.read_model_manifest(checkpoint), 18100)
        self.assertIn("--listen-ip", cmd)
        self.assertEqual(cmd[cmd.index("--listen-ip") + 1], "127.0.0.1")
        self.assertEqual(cmd[cmd.index("--listen-port") + 1], "18100")
        self.assertIn("--model", cmd)
        self.assertIn("--model-dir", cmd)
        diffusion = make_model(
            self.store,
            "sd-diff",
            engine="stable-diffusion.cpp",
            mode="image",
            files=[
                {"role": "diffusion_model", "path": "diff.safetensors"},
                {"role": "vae", "path": "vae.safetensors"},
                {"role": "llm", "path": "llm.safetensors"},
                {"role": "clip", "path": "clip.safetensors"},
            ],
        )
        cmd = build_sd_command(self.store, rt, manifest, diffusion, self.store.read_model_manifest(diffusion), 18101)
        self.assertIn("--diffusion-model", cmd)
        self.assertIn("--vae", cmd)
        self.assertIn("--llm", cmd)
        self.assertIn("--clip_l", cmd)
        self.assertNotIn("--model", cmd)

        self.assertEqual(parse_sd_capabilities({"endpoints": ["/sdcpp/v1", "/sdapi/v1"]}), ["/sdcpp/v1", "/sdapi/v1"])
        self.assertEqual(parse_sd_capabilities({"sdapi": True, "openai": True}), ["/v1", "/sdapi/v1"])
        self.assertEqual(parse_sd_capabilities({"capabilities": ["txt2img"]}), ["/sdcpp/v1"])

    def test_llama_slow_start_ready_and_clean_stop(self):
        rt = make_runtime(self.store)
        model = make_model(self.store)
        state = {"health": 0}

        def responder(port, path):
            if path == "/health":
                state["health"] += 1
                if state["health"] < 3:
                    return 503, b"loading"
                return 200, b"ok"
            if path == "/v1/models":
                return 200, json.dumps({"data": [{"id": model}]}).encode()
            return 404, b""

        probe = ProbeRecorder(responder)
        sup = EngineSupervisor(self.store, helpers.FakeProcess, probe, start_timeout=2.0, probe_interval=0.02)
        snap = sup.start_instance(rt, [model])
        self.assertEqual(snap["status"], "starting")
        ready = helpers.wait_until(lambda: sup.snapshot(snap["id"])["status"] == "ready" and sup.snapshot(snap["id"]), timeout=3)
        self.assertTrue(ready)
        ready = sup.snapshot(snap["id"])
        self.assertEqual(ready["address"], f"http://127.0.0.1:{ready['port']}/v1")
        self.assertEqual(ready["load_mode"], "eager")
        self.assertTrue(ready["loaded"])
        self.assertEqual(len(sup.references_for(model)), 1)
        self.assertEqual(len(sup.references_for(rt)), 1)
        stopped = sup.stop_instance(snap["id"])
        self.assertEqual(stopped["status"], "stopped")
        self.assertEqual(stopped["addresses"], {})
        proc = helpers.FakeProcess.instances[-1]
        self.assertTrue(proc.terminated)
        self.assertEqual(sup.references_for(model), [])
        again = sup.stop_instance(snap["id"])
        self.assertEqual(again["status"], "stopped")
        self.assertEqual(proc.terminate_calls, 1)

    def test_early_exit_timeout_and_unexpected_ready_exit(self):
        rt = make_runtime(self.store)
        model = make_model(self.store)

        class DyingProcess(helpers.FakeProcess):
            def is_alive(self):
                return False

            def poll(self):
                return 7

        sup = EngineSupervisor(self.store, lambda *a, **k: DyingProcess(*a, **k), ProbeRecorder(lambda p, path: (503, b"")), start_timeout=2.0, probe_interval=0.01)
        snap = sup.start_instance(rt, [model])
        failed = helpers.wait_until(lambda: sup.snapshot(snap["id"])["status"] == "failed" and sup.snapshot(snap["id"]), timeout=2)
        self.assertTrue(failed)
        self.assertEqual(failed["error"]["code"], "PROCESS_EXITED")
        self.assertEqual(failed["addresses"], {})

        sup2 = EngineSupervisor(self.store, helpers.FakeProcess, ProbeRecorder(lambda p, path: (503, b"")), start_timeout=0.25, probe_interval=0.02)
        snap2 = sup2.start_instance(rt, [model])
        timed = helpers.wait_until(lambda: sup2.snapshot(snap2["id"])["status"] == "failed" and sup2.snapshot(snap2["id"]), timeout=3)
        self.assertTrue(timed)
        self.assertEqual(timed["error"]["code"], "START_TIMEOUT")
        self.assertTrue(helpers.FakeProcess.instances[-1].terminated)

        # Ready then unexpected process exit.
        def responder(port, path):
            if path == "/health":
                return 200, b"ok"
            fully = __import__("json").dumps({"data": [{"id": model}]}).encode()
            return 200, fully

        sup3 = EngineSupervisor(self.store, helpers.FakeProcess, ProbeRecorder(responder), start_timeout=2.0, probe_interval=0.02)
        snap3 = sup3.start_instance(rt, [model])
        helpers.wait_until(lambda: sup3.snapshot(snap3["id"])["status"] == "ready", timeout=2)
        proc = helpers.FakeProcess.instances[-1]
        proc.alive = False
        proc.exit_code = 9
        exited = helpers.wait_until(
            lambda: sup3.snapshot(snap3["id"])["status"] == "failed" and sup3.snapshot(snap3["id"]), timeout=2
        )
        self.assertTrue(exited)
        self.assertEqual(exited["error"]["code"], "PROCESS_EXITED")
        self.assertEqual(exited["addresses"], {})
        self.assertEqual(sup3.references_for(model), [])

    def test_stop_during_starting_and_repeated_stop(self):
        rt = make_runtime(self.store)
        model = make_model(self.store)
        sup = EngineSupervisor(
            self.store,
            helpers.FakeProcess,
            ProbeRecorder(lambda p, path: (503, b"loading")),
            start_timeout=5.0,
            probe_interval=0.02,
        )
        snap = sup.start_instance(rt, [model])
        helpers.wait_until(lambda: sup.snapshot(snap["id"])["status"] == "starting", timeout=1)
        stopped = sup.stop_instance(snap["id"])
        self.assertEqual(stopped["status"], "stopped")
        time.sleep(0.1)
        self.assertEqual(sup.snapshot(snap["id"])["status"], "stopped")
        self.assertTrue(helpers.FakeProcess.instances[-1].terminated)
        self.assertEqual(sup.stop_instance(snap["id"])["status"], "stopped")
        self.assertEqual(sup.references_for(model), [])

    def test_audio_multi_model_probe_and_lazy_load(self):
        rt = make_runtime(self.store, "rt-audio", engine="audio.cpp", entry="audiocpp_server.exe")
        m1 = make_model(self.store, "audio-tts", engine="audio.cpp", mode="tts", family="kokoro", task="tts", files=[{"role": "main", "path": "a.bin"}])
        m2 = make_model(self.store, "audio-asr", engine="audio.cpp", mode="asr", family="whisper", task="asr", files=[{"role": "main", "path": "b.bin"}])

        def responder(port, path):
            if path == "/health":
                return 200, b"ok"
            if path == "/v1/models":
                return 200, json.dumps({"data": [{"id": m1}, {"id": m2}]}).encode()
            return 404, b""

        sup = EngineSupervisor(self.store, helpers.FakeProcess, ProbeRecorder(responder), start_timeout=2.0, probe_interval=0.02)
        snap = sup.start_instance(rt, [m1, m2])
        ready = helpers.wait_until(lambda: sup.snapshot(snap["id"])["status"] == "ready" and sup.snapshot(snap["id"]), timeout=2)
        self.assertTrue(ready)
        self.assertEqual(ready["load_mode"], "lazy")
        self.assertFalse(ready["loaded"])
        self.assertEqual([m["id"] for m in ready["models"]], [m1, m2])
        self.assertTrue((self.store.runtime_dir_for(rt) / "instances" / snap["id"] / "server.json").is_file())
        sup.stop_instance(snap["id"])

        # Missing one model in /v1/models never becomes ready.
        def partial(port, path):
            if path == "/health":
                return 200, b"ok"
            return 200, json.dumps({"data": [{"id": m1}]}).encode()

        sup2 = EngineSupervisor(self.store, helpers.FakeProcess, ProbeRecorder(partial), start_timeout=0.25, probe_interval=0.02)
        snap2 = sup2.start_instance(rt, [m1, m2])
        timed = helpers.wait_until(lambda: sup2.snapshot(snap2["id"])["status"] == "failed" and sup2.snapshot(snap2["id"]), timeout=2)
        self.assertEqual(timed["error"]["code"], "START_TIMEOUT")

    def test_sd_capability_addresses_and_port_in_use_and_incompatible(self):
        rt = make_runtime(self.store, "rt-sd", engine="stable-diffusion.cpp", entry="sd-server.exe")
        model = make_model(self.store, "sd", engine="stable-diffusion.cpp", mode="image", files=[{"role": "checkpoint", "path": "m.safetensors"}])

        def responder(port, path):
            if path == "/sdcpp/v1/capabilities":
                return 200, json.dumps({"endpoints": ["/sdcpp/v1", "/v1"]}).encode()
            return 404, b""

        sup = EngineSupervisor(self.store, helpers.FakeProcess, ProbeRecorder(responder), start_timeout=2.0, probe_interval=0.02)
        sock = socket.socket()
        sock.bind(("127.0.0.1", 0))
        sock.listen(1)
        busy_port = sock.getsockname()[1]
        try:
            with self.assertRaises(StoreError) as ctx:
                sup.start_instance(rt, [model], busy_port)
            self.assertEqual(ctx.exception.code, "PORT_IN_USE")
        finally:
            sock.close()
        snap = sup.start_instance(rt, [model], port=0) if False else sup.start_instance(rt, [model])
        ready = helpers.wait_until(lambda: sup.snapshot(snap["id"])["status"] == "ready" and sup.snapshot(snap["id"]), timeout=2)
        self.assertEqual(set(ready["addresses"].keys()), {"sdcpp", "openai"})
        sup.stop_instance(snap["id"])

        llama = make_model(self.store, "llama-model")
        with self.assertRaises(StoreError) as ctx:
            sup.start_instance(rt, [llama])
        self.assertEqual(ctx.exception.code, "MODEL_INCOMPATIBLE")

        with self.assertRaises(StoreError) as ctx:
            sup.start_instance("missing-rt", [model])
        self.assertEqual(ctx.exception.code, "NOT_FOUND")
        with self.assertRaises(StoreError) as ctx:
            validate_port(80)
        self.assertEqual(ctx.exception.code, "INVALID_ARGUMENTS")
        with self.assertRaises(StoreError):
            validate_port(True)

    def test_multiple_instances_same_model_and_reload_marks_stopped(self):
        rt = make_runtime(self.store)
        model = make_model(self.store)

        def responder(port, path):
            if path == "/health":
                return 200, b"ok"
            return 200, json.dumps({"data": [{"id": model}]}).encode()

        sup = EngineSupervisor(self.store, helpers.FakeProcess, ProbeRecorder(responder), start_timeout=2.0, probe_interval=0.02)
        a = sup.start_instance(rt, [model])
        b = sup.start_instance(rt, [model])
        self.assertNotEqual(a["port"], b["port"])
        helpers.wait_until(lambda: sup.snapshot(a["id"])["status"] == "ready" and sup.snapshot(b["id"])["status"] == "ready", timeout=2)
        self.assertEqual(sorted(sup.references_for(model)), sorted([a["id"], b["id"]]))
        sup.stop_instance(a["id"])
        self.assertEqual(sup.references_for(model), [b["id"]])
        self.assertEqual(sup.snapshot(b["id"])["status"], "ready")
        sup.stop_instance(b["id"])

        # Simulate a fresh service process: metadata on disk must not claim a
        # live process from a previous run.
        sup2 = EngineSupervisor(self.store, helpers.FakeProcess, ProbeRecorder(responder), start_timeout=2.0)
        for snap in sup2.snapshot():
            self.assertEqual(snap["status"], "stopped")
            self.assertEqual(snap["addresses"], {})
        self.assertEqual(sup2.references_for(model), [])

    def test_process_tree_job_termination_and_minimal_env(self):
        env = minimal_env({"CUDA_VISIBLE_DEVICES": "0", "OPENAI_API_KEY": "secret", "XGRASS_APP_TOKEN": "tok"})
        self.assertNotIn("XGRASS_APP_TOKEN", env)
        self.assertNotIn("OPENAI_API_KEY", env)
        self.assertEqual(env.get("CUDA_VISIBLE_DEVICES"), "0")
        log = self.root / "bounded.log"
        log.write_text("A" * 700000, encoding="utf-8")
        tail = read_tail(log, 100)
        self.assertEqual(len(tail), 100)
        text = sanitize_log("Bearer abcdef XGRASS_APP_TOKEN=shh\nnormal line", self.root)
        self.assertNotIn("abcdef", text)
        self.assertIn("normal line", text)

        tree = ProcessTree(
            [sys.executable, "-c", "import time; time.sleep(30)"],
            self.root,
            None,
            self.root / "proc.log",
        )
        tree.start()
        self.assertTrue(tree.is_alive())
        tree.terminate(timeout=3)
        self.assertFalse(tree.is_alive())
        self.assertIsNotNone(tree.poll())
        with self.assertRaises(ValueError):
            ProcessTree([], self.root)

    def test_onnxruntime_start_loads_host_session_without_child(self):
        host = helpers.FakeHostApi()
        make_model(
            self.store,
            "sv-small",
            engine="onnxruntime",
            mode="asr",
            family="sensevoice",
            files=[
                {"role": "main", "path": "model_quant.onnx"},
                {"role": "tokenizer", "path": "tokens.json"},
                {"role": "config", "path": "config.yaml"},
                {"role": "other", "path": "am.mvn"},
                {"role": "other", "path": "chn_jpn_yue_eng_ko_spectok.bpe.model"},
                {"role": "vad", "path": "silero_vad.onnx"},
            ],
        )
        helpers.FakeProcess.instances = []
        sup = EngineSupervisor(self.store, helpers.FakeProcess, host_api=host, start_timeout=2.0)
        snap = sup.start_instance("host-onnxruntime", ["sv-small"])
        self.assertEqual(snap["status"], "ready")
        self.assertEqual(snap["engine"], "onnxruntime")
        self.assertEqual(snap["addresses"]["asr"], "http://127.0.0.1:9/api/asr")
        self.assertEqual(host.loaded_onnx["sv-small"]["family"], "sensevoice")
        self.assertTrue(host.loaded_onnx["sv-small"]["files"]["main"].endswith("model_quant.onnx"))
        self.assertTrue(host.loaded_onnx["sv-small"]["files"]["vad"].endswith("silero_vad.onnx"))
        self.assertEqual(helpers.FakeProcess.instances, [])
        stopped = sup.stop_instance(snap["id"])
        self.assertEqual(stopped["status"], "stopped")
        self.assertNotIn("sv-small", host.loaded_onnx)

    def test_onnxruntime_registers_starting_before_host_load_returns(self):
        host = helpers.FakeHostApi()
        host.onnx_load_hold = True
        make_model(
            self.store,
            "sv-small",
            engine="onnxruntime",
            mode="asr",
            family="sensevoice",
            files=[
                {"role": "main", "path": "model_quant.onnx"},
                {"role": "tokenizer", "path": "tokens.json"},
                {"role": "other", "path": "am.mvn"},
                {"role": "vad", "path": "silero_vad.onnx"},
            ],
        )
        sup = EngineSupervisor(self.store, helpers.FakeProcess, host_api=host, start_timeout=2.0)
        result = {}
        error = {}

        def run():
            try:
                result["snap"] = sup.start_instance("host-onnxruntime", ["sv-small"])
            except Exception as exc:  # noqa: BLE001
                error["exc"] = exc

        thread = threading.Thread(target=run)
        thread.start()
        self.assertTrue(host.onnx_load_entered.wait(2))
        snaps = sup.snapshot()
        self.assertEqual(len(snaps), 1)
        self.assertEqual(snaps[0]["status"], "starting")
        host.onnx_load_release.set()
        thread.join(3)
        self.assertFalse(thread.is_alive())
        self.assertNotIn("exc", error)
        self.assertEqual(result["snap"]["status"], "ready")

    def test_onnxruntime_failed_host_load_marks_instance_failed(self):
        host = helpers.FakeHostApi()
        host.onnx_error = ("SERVICE_FAILED", "onnx missing")
        make_model(
            self.store,
            "sv-small",
            engine="onnxruntime",
            mode="asr",
            family="sensevoice",
            files=[
                {"role": "main", "path": "model_quant.onnx"},
                {"role": "tokenizer", "path": "tokens.json"},
                {"role": "other", "path": "am.mvn"},
                {"role": "vad", "path": "silero_vad.onnx"},
            ],
        )
        sup = EngineSupervisor(self.store, helpers.FakeProcess, host_api=host, start_timeout=2.0)
        with self.assertRaises(StoreError) as raised:
            sup.start_instance("host-onnxruntime", ["sv-small"])
        self.assertEqual(raised.exception.code, "SERVICE_FAILED")
        snaps = sup.snapshot()
        self.assertEqual(len(snaps), 1)
        self.assertEqual(snaps[0]["status"], "failed")

    def test_mili_tts_start_loads_host_session_without_child(self):
        host = helpers.FakeHostApi()
        make_model(
            self.store,
            "mili-small",
            engine="mili-tts",
            mode="tts",
            family="mili",
            files=[
                {"role": "main", "path": "mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf"},
                {"role": "yomi", "path": "mili-yomi-zh-q8_0.gguf"},
                {"role": "voice", "path": "mili-tts-zh-en-v0.3.0-suqing-pn1p0-q8_0.film.gguf"},
                {"role": "voice", "path": "mili-tts-zh-en-v0.3.0-linxi-pn1p0-q8_0.film.gguf"},
                {"role": "voice", "path": "mili-tts-zh-en-v0.3.0-luchuan-pn1p0-q8_0.film.gguf"},
            ],
        )
        helpers.FakeProcess.instances = []
        sup = EngineSupervisor(self.store, helpers.FakeProcess, host_api=host, start_timeout=2.0)
        snap = sup.start_instance("host-mili-tts", ["mili-small"])
        self.assertEqual(snap["status"], "ready")
        self.assertEqual(snap["engine"], "mili-tts")
        self.assertEqual(snap["addresses"]["tts"], "http://127.0.0.1:9/api/tts")
        self.assertTrue(host.loaded_tts["mili-small"]["files"]["trunk"].endswith("mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf"))
        self.assertTrue(host.loaded_tts["mili-small"]["files"]["suqing"].endswith("suqing-pn1p0-q8_0.film.gguf"))
        self.assertEqual(helpers.FakeProcess.instances, [])
        stopped = sup.stop_instance(snap["id"])
        self.assertEqual(stopped["status"], "stopped")
        self.assertNotIn("mili-small", host.loaded_tts)

    def test_host_tts_engines_can_run_together(self):
        host = helpers.FakeHostApi()
        make_model(
            self.store,
            "mili-small",
            engine="mili-tts",
            mode="tts",
            family="mili",
            files=[
                {"role": "main", "path": "mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf"},
                {"role": "yomi", "path": "mili-yomi-zh-q8_0.gguf"},
                {"role": "voice", "path": "mili-tts-zh-en-v0.3.0-suqing-pn1p0-q8_0.film.gguf"},
                {"role": "voice", "path": "mili-tts-zh-en-v0.3.0-linxi-pn1p0-q8_0.film.gguf"},
                {"role": "voice", "path": "mili-tts-zh-en-v0.3.0-luchuan-pn1p0-q8_0.film.gguf"},
            ],
        )
        make_model(
            self.store,
            "zhima-small",
            engine="zhima-tts",
            mode="tts",
            family="zhima",
            files=[
                {"role": "wasm", "path": "zhima_tts.wasm"},
                {"role": "g2p_wasm", "path": "zhima_g2p.wasm"},
                {"role": "g2p", "path": "zhima-g2p-10kb.zg2u"},
                {"role": "main", "path": "zhima-voice-2kb.k2fn"},
            ],
        )
        make_model(
            self.store,
            "lvdou-small",
            engine="lvdou-tts",
            mode="tts",
            family="lvdou",
            files=[
                {"role": "wasm", "path": "lvdou.wasm"},
                {"role": "g2p_wasm", "path": "g2p.wasm"},
                {"role": "g2p", "path": "zhima-g2p-10kb.zg2u"},
                {"role": "main", "path": "lvdou-89kb.lvd"},
            ],
        )
        helpers.FakeProcess.instances = []
        sup = EngineSupervisor(self.store, helpers.FakeProcess, host_api=host, start_timeout=2.0)
        mili = sup.start_instance("host-mili-tts", ["mili-small"])
        zhima = sup.start_instance("host-zhima-tts", ["zhima-small"])
        lvdou = sup.start_instance("host-lvdou-tts", ["lvdou-small"])
        self.assertEqual(mili["status"], "ready")
        self.assertEqual(zhima["status"], "ready")
        self.assertEqual(lvdou["status"], "ready")
        self.assertEqual(host.loaded_tts["mili-small"]["engine"], "mili-tts")
        self.assertEqual(host.loaded_tts["zhima-small"]["engine"], "zhima-tts")
        self.assertEqual(host.loaded_tts["lvdou-small"]["engine"], "lvdou-tts")
        self.assertTrue(host.loaded_tts["zhima-small"]["files"]["ttsWasm"].endswith("zhima_tts.wasm"))
        self.assertTrue(host.loaded_tts["lvdou-small"]["files"]["voice"].endswith("lvdou-89kb.lvd"))
        self.assertEqual(helpers.FakeProcess.instances, [])
        stopped = sup.stop_instance(zhima["id"])
        self.assertEqual(stopped["status"], "stopped")
        self.assertNotIn("zhima-small", host.loaded_tts)
        self.assertIn("mili-small", host.loaded_tts)
        self.assertIn("lvdou-small", host.loaded_tts)


if __name__ == "__main__":
    unittest.main()
