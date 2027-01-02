import hashlib
import sys
import time
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import helpers
from downloads import DownloadManager, ManifestError, safe_extract_zip
from models import SourceHttp, plan_model_download
from store import AppStore, StoreError


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def make_model_plan(web, content_map, name="Test Model", mode="chat", engine="llama.cpp"):
    tree = []
    for path, content in content_map.items():
        tree.append(
            {
                "type": "file",
                "path": path,
                "size": len(content),
                "lfs": {"oid": sha(content), "size": len(content)},
            }
        )

    def handler(url):
        if "/revision/" in url:
            return 200, {"content-type": "application/json"}, b'{"sha":"' + (b"3" * 40) + b'"}'
        if "/tree/" in url:
            import json

            return 200, {"content-type": "application/json"}, json.dumps(tree).encode()
        raise AssertionError(url)

    files = []
    for index, (path, content) in enumerate(content_map.items()):
        if "mmproj" in path.lower():
            role = "mmproj"
        elif index == 0:
            role = "main"
        else:
            role = "other"
        if engine == "audio.cpp":
            role = "main"
        if engine == "stable-diffusion.cpp":
            role = "checkpoint"
        files.append(
            {
                "source": "huggingface",
                "repo": "org/repo",
                "revision": "main",
                "path": path,
                "role": role,
            }
        )
    http = SourceHttp(handler)
    plan = plan_model_download(
        http,
        {"name": name, "engine": engine, "mode": mode, "files": files, **({"family": "kokoro"} if engine == "audio.cpp" else {})},
    )
    for item in plan["files"]:
        entry = next(f for f in plan["manifest"]["files"] if f["path"] == item["local_path"])
        web.add(item["url"], content_map[entry["remote_path"]])
    return plan


class DownloadTests(unittest.TestCase):
    def setUp(self):
        self.root = helpers.temp_dir("dl")
        self.store = AppStore(self.root / "data")
        self.web = helpers.FakeWeb()

    def tearDown(self):
        helpers.cleanup_dir(self.root)

    def test_model_download_installs_verified_files_and_manifest(self):
        content = {"模型 权重.gguf": b"GGUF-CONTENT" * 100}
        plan = make_model_plan(self.web, content)
        manager = DownloadManager(self.store, self.web.open)
        task = manager.submit_model(plan)
        result = manager.wait_for(task.id)
        self.assertEqual(result["phase"], "completed", result)
        self.assertEqual(result["error"], None)
        manifest = self.store.read_model_manifest(plan["model_id"])
        self.assertEqual(manifest["files"][0]["sha256"], sha(content["模型 权重.gguf"]))
        installed = self.store.model_files_dir(plan["model_id"]) / "模型 权重.gguf"
        self.assertEqual(installed.read_bytes(), content["模型 权重.gguf"])
        self.assertFalse((self.store.model_dir(plan["model_id"]) / ".work").exists())
        scanned = {i["dir"]: i for i in self.store.scan_models()}
        self.assertEqual(scanned[plan["model_id"]]["status"], "ready")

    def test_model_download_skips_files_already_installed(self):
        content = {"keep.gguf": b"KEEP" * 40, "extra.gguf": b"NEW!" * 40}
        plan = make_model_plan(self.web, content)
        files_dir = self.store.model_files_dir(plan["model_id"])
        files_dir.mkdir(parents=True, exist_ok=True)
        (files_dir / "keep.gguf").write_bytes(content["keep.gguf"])
        manager = DownloadManager(self.store, self.web.open)
        task = manager.submit_model(plan)
        result = manager.wait_for(task.id)
        self.assertEqual(result["phase"], "completed", result)
        fetched = [call["url"] for call in self.web.calls]
        self.assertFalse(any(url.endswith("keep.gguf") for url in fetched), fetched)
        self.assertTrue(any(url.endswith("extra.gguf") for url in fetched), fetched)
        self.assertEqual((files_dir / "keep.gguf").read_bytes(), content["keep.gguf"])
        self.assertEqual((files_dir / "extra.gguf").read_bytes(), content["extra.gguf"])
        roles = {item["path"]: item["role"] for item in self.store.read_model_manifest(plan["model_id"])["files"]}
        self.assertEqual(set(roles), {"keep.gguf", "extra.gguf"})

    def test_interrupted_download_resumes_with_range_206(self):
        payload = bytes(range(256)) * 4096  # 1 MiB, multiple chunks
        plan = make_model_plan(self.web, {"m.gguf": payload})
        self.web.truncate_first = True
        manager = DownloadManager(self.store, self.web.open)
        task = manager.submit_model(plan)
        result = manager.wait_for(task.id, timeout=15)
        self.assertEqual(result["phase"], "completed", result)
        ranges = [call["headers"].get("range") for call in self.web.calls if call["url"].endswith("m.gguf")]
        self.assertTrue(any(r and r.startswith("bytes=") for r in ranges), ranges)
        installed = self.store.model_files_dir(plan["model_id"]) / "m.gguf"
        self.assertEqual(installed.read_bytes(), payload)

    def test_server_ignoring_range_200_overwrites_from_zero(self):
        payload = b"A" * 500000
        plan = make_model_plan(self.web, {"m.gguf": payload})
        self.web.truncate_first = True
        self.web.ignore_range = True
        manager = DownloadManager(self.store, self.web.open)
        task = manager.submit_model(plan)
        result = manager.wait_for(task.id, timeout=15)
        self.assertEqual(result["phase"], "completed", result)
        self.assertEqual((self.store.model_files_dir(plan["model_id"]) / "m.gguf").read_bytes(), payload)

    def test_416_full_range_verifies_existing_or_restarts(self):
        payload = b"B" * 300000
        plan = make_model_plan(self.web, {"m.gguf": payload})
        model_dir = self.store.model_dir(plan["model_id"])
        parts = model_dir / ".work" / "parts"
        parts.mkdir(parents=True)
        part = parts / "000.part"
        part.write_bytes(payload)
        (parts / "000.part.json").write_text(
            __import__("json").dumps({"url": plan["files"][0]["url"], "sha256": sha(payload), "size": len(payload)}),
            encoding="utf-8",
        )
        manager = DownloadManager(self.store, self.web.open)
        task = manager.submit_model(plan)
        result = manager.wait_for(task.id, timeout=10)
        self.assertEqual(result["phase"], "completed", result)
        self.assertTrue(any(call["headers"].get("range") for call in self.web.calls))
        self.assertEqual((self.store.model_files_dir(plan["model_id"]) / "m.gguf").read_bytes(), payload)

    def test_checksum_mismatch_fails_without_manifest(self):
        content = b"C" * 1000
        plan = make_model_plan(self.web, {"m.gguf": content})
        self.web.files[plan["files"][0]["url"]] = b"X" * 1000
        manager = DownloadManager(self.store, self.web.open)
        task = manager.submit_model(plan)
        result = manager.wait_for(task.id, timeout=10)
        self.assertEqual(result["phase"], "failed")
        self.assertEqual(result["error"]["code"], "CHECKSUM_MISMATCH")
        self.assertFalse((self.store.model_dir(plan["model_id"]) / "manifest.json").exists())

    def test_html_error_page_and_lfs_pointer_are_rejected(self):
        content = b"D" * 2000
        plan = make_model_plan(self.web, {"m.gguf": content})
        self.web.html_urls.add(plan["files"][0]["url"])
        manager = DownloadManager(self.store, self.web.open)
        task = manager.submit_model(plan)
        result = manager.wait_for(task.id, timeout=10)
        self.assertEqual(result["phase"], "failed")
        self.assertEqual(result["error"]["code"], "DOWNLOAD_FAILED")

        # LFS pointer served for a large expected file.
        self.web2 = helpers.FakeWeb()
        big = b"E" * 5000
        plan2 = make_model_plan(self.web2, {"big.gguf": big})
        self.web2.files[plan2["files"][0]["url"]] = (
            b"version https://git-lfs.github.com/spec/v1\noid sha256:abc\nsize 5000\n"
        )
        manager2 = DownloadManager(self.store, self.web2.open)
        task2 = manager2.submit_model(plan2)
        result2 = manager2.wait_for(task2.id, timeout=10)
        self.assertEqual(result2["phase"], "failed")
        self.assertEqual(result2["error"]["code"], "DOWNLOAD_FAILED")

    def test_cancel_then_resubmit_same_plan_resumes(self):
        payload = bytes(range(256)) * 20000  # ~5 MiB
        plan = make_model_plan(self.web, {"big.gguf": payload})
        self.web.delay = 0.02
        manager = DownloadManager(self.store, self.web.open)
        task = manager.submit_model(plan)
        helpers.wait_until(lambda: manager.snapshot(task.id)["phase"] == "downloading", timeout=5)
        time.sleep(0.05)
        manager.cancel(task.id)
        result = manager.wait_for(task.id, timeout=15)
        self.assertEqual(result["phase"], "cancelled", result)
        self.assertTrue(result["resumable"])
        self.assertFalse((self.store.model_dir(plan["model_id"]) / "manifest.json").exists())
        self.web.delay = 0.0
        task2 = manager.submit_model(plan)
        result2 = manager.wait_for(task2.id, timeout=15)
        self.assertEqual(result2["phase"], "completed", result2)
        ranges = [call["headers"].get("range") for call in self.web.calls]
        self.assertTrue(any(r and r.startswith("bytes=") for r in ranges))
        self.assertEqual((self.store.model_files_dir(plan["model_id"]) / "big.gguf").read_bytes(), payload)

    def test_local_only_model_marks_local_hash_and_does_not_resume(self):
        tree = [{"type": "file", "path": "m.gguf", "size": 100, "oid": "git"}]

        def handler(url):
            if "/revision/" in url:
                return 200, {"content-type": "application/json"}, b'{"sha":"' + (b"4" * 40) + b'"}'
            import json

            return 200, {"content-type": "application/json"}, json.dumps(tree).encode()

        http = SourceHttp(handler)
        plan = plan_model_download(
            http,
            {
                "name": "Local Only",
                "engine": "llama.cpp",
                "mode": "chat",
                "files": [{"source": "huggingface", "repo": "org/repo", "path": "m.gguf", "role": "main"}],
            },
        )
        content = b"G" * 100
        self.web.add(plan["files"][0]["url"], content)
        manager = DownloadManager(self.store, self.web.open)
        task = manager.submit_model(plan)
        self.assertFalse(task.resumable)
        result = manager.wait_for(task.id, timeout=10)
        self.assertEqual(result["phase"], "completed", result)
        manifest = self.store.read_model_manifest(plan["model_id"])
        self.assertEqual(manifest["files"][0]["verification"], "local_only")
        self.assertEqual(manifest["files"][0]["sha256"], sha(content))

    def test_safe_extract_rejects_traversal_absolute_symlink_and_corrupt(self):
        root = self.root / "extract"
        cases = {
            "traversal": helpers.make_zip({"../evil.txt": b"x"}),
            "absolute": helpers.make_zip({"/abs.txt": b"x"}),
            "ads": helpers.make_zip({"a.txt:stream": b"x"}),
            "reserved": helpers.make_zip({"NUL.txt": b"x"}),
            "duplicate_case": helpers.make_zip({"A.txt": b"1", "a.txt": b"2"}),
        }
        for label, blob in cases.items():
            with self.subTest(label=label):
                path = self.root / f"{label}.zip"
                path.write_bytes(blob)
                with self.assertRaises(ManifestError):
                    safe_extract_zip(path, root / label)
                self.assertFalse((self.root / "evil.txt").exists())
        symlink_zip = self.root / "symlink.zip"
        with zipfile.ZipFile(symlink_zip, "w") as archive:
            info = zipfile.ZipInfo("link")
            info.external_attr = (0o120777 << 16)
            archive.writestr(info, "/etc/passwd")
        with self.assertRaises(ManifestError):
            safe_extract_zip(symlink_zip, root / "symlink")
        corrupt = self.root / "corrupt.zip"
        corrupt.write_bytes(b"not a zip")
        with self.assertRaises(ManifestError):
            safe_extract_zip(corrupt, root / "corrupt")

    def test_runtime_install_all_engines_and_backends(self):
        for engine in ("llama.cpp", "audio.cpp", "stable-diffusion.cpp"):
            for backend in ("cuda", "vulkan"):
                with self.subTest(engine=engine, backend=backend):
                    web = helpers.FakeWeb()
                    build, _ = helpers.fake_zip_download_setup(web, engine, backend)
                    manager = DownloadManager(self.store, web.open)
                    task = manager.submit_runtime(build)
                    result = manager.wait_for(task.id, timeout=15)
                    self.assertEqual(result["phase"], "completed", result)
                    manifest = self.store.read_runtime_manifest(build["runtime_id"])
                    self.assertEqual(manifest["engine"], engine)
                    self.assertEqual(manifest["backend"], backend)
                    self.assertTrue(manifest["entry"].lower().endswith(".exe"))
                    exe = self.store.runtime_bin_dir(build["runtime_id"]) / manifest["entry"]
                    self.assertTrue(exe.is_file())
                    if engine == "audio.cpp" and backend == "cuda":
                        self.assertTrue(any("cufft" in d.lower() for d in manifest["dependencies"]))
                    scanned = {i["dir"]: i for i in self.store.scan_runtimes()}
                    self.assertEqual(scanned[build["runtime_id"]]["status"], "ready")

    def test_runtime_install_rejects_missing_program_dependency_and_bad_zip(self):
        engine = "audio.cpp"
        build, _ = helpers.fake_zip_download_setup(self.web, engine, "cuda")
        # Replace main zip with one missing audiocpp_server.exe.
        main_asset = build["assets"][0]
        self.web.files[main_asset["url"]] = helpers.make_zip({"other.exe": b"x"})
        new_sha = sha(self.web.files[main_asset["url"]])
        build["assets"][0]["sha256"] = new_sha
        build["identity"]["assets"][0] = (build["identity"]["assets"][0][0], new_sha, build["identity"]["assets"][0][2])
        manager = DownloadManager(self.store, self.web.open)
        task = manager.submit_runtime(build)
        result = manager.wait_for(task.id, timeout=10)
        self.assertEqual(result["phase"], "failed")
        self.assertEqual(result["error"]["code"], "DOWNLOAD_FAILED")
        self.assertFalse((self.store.runtime_dir_for(build["runtime_id"]) / "manifest.json").exists())

        # Missing cufft DLL in companion package.
        web2 = helpers.FakeWeb()
        build2, _ = helpers.fake_zip_download_setup(web2, "audio.cpp", "cuda")
        dep = build2["assets"][1]
        web2.files[dep["url"]] = helpers.make_zip({"notcufft.dll": b"x"})
        build2["assets"][1]["sha256"] = sha(web2.files[dep["url"]])
        manager2 = DownloadManager(self.store, web2.open)
        task2 = manager2.submit_runtime(build2)
        result2 = manager2.wait_for(task2.id, timeout=10)
        self.assertEqual(result2["phase"], "failed")

        # Corrupt zip.
        web3 = helpers.FakeWeb()
        build3, _ = helpers.fake_zip_download_setup(web3, "llama.cpp", "vulkan")
        main3 = build3["assets"][0]
        web3.files[main3["url"]] = b"PK\x03\x04corrupt"
        build3["assets"][0]["sha256"] = sha(web3.files[main3["url"]])
        manager3 = DownloadManager(self.store, web3.open)
        task3 = manager3.submit_runtime(build3)
        result3 = manager3.wait_for(task3.id, timeout=10)
        self.assertEqual(result3["phase"], "failed")

    def test_disk_space_preflight_failure(self):
        plan = make_model_plan(self.web, {"m.gguf": b"x" * 100})
        original_free = self.store.disk_free
        self.store.disk_free = lambda path: 1
        try:
            manager = DownloadManager(self.store, self.web.open)
            task = manager.submit_model(plan)
            result = manager.wait_for(task.id, timeout=10)
            self.assertEqual(result["phase"], "failed")
            self.assertEqual(result["error"]["code"], "DOWNLOAD_FAILED")
        finally:
            self.store.disk_free = original_free


if __name__ == "__main__":
    unittest.main()
