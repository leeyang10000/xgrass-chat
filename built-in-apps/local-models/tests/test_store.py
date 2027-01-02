import os
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import helpers  # noqa: F401
from store import (
    AppStore,
    FileLock,
    StoreError,
    atomic_write_json,
    host_onnx_backend,
    safe_join,
    safe_rmtree,
    validate_relative,
)


class StoreTests(unittest.TestCase):
    def setUp(self):
        self.root = helpers.temp_dir("store")
        self.data = self.root / "数据 目录"
        self.store = AppStore(self.data)

    def tearDown(self):
        helpers.cleanup_dir(self.root)

    def test_relative_path_validation_rejects_escapes_and_windows_hazards(self):
        bad = [
            "",
            "/abs",
            "C:/abs",
            "C:\\abs",
            "\\\\server\\share",
            "a/../b",
            "../x",
            "a/./b",
            "a\\b",
            "file.txt:ads",
            "dir/",
            "a//b",
            "CON",
            "dir/NUL.txt",
            "com1",
            "trailing.",
            "trailing ",
            "a/\x00b",
            "x" * 300,
        ]
        for value in bad:
            with self.subTest(value=value):
                with self.assertRaises(StoreError):
                    validate_relative(value)
        self.assertEqual(validate_relative("中文 目录/模型-Q4.gguf"), ("中文 目录", "模型-Q4.gguf"))

    def test_safe_join_allows_unicode_and_spaces_inside_root(self):
        target = safe_join(self.store.models_dir, "测试 模型/权重.bin")
        self.assertTrue(str(target).startswith(str(self.store.models_dir.resolve())))
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(b"data")
        self.assertEqual(target.read_bytes(), b"data")

    def test_safe_rmtree_refuses_symlink_or_reparse_entries(self):
        folder = self.root / "target"
        folder.mkdir()
        (folder / "a.txt").write_text("a", encoding="utf-8")
        external = self.root / "external"
        external.mkdir()
        (external / "keep.txt").write_text("keep", encoding="utf-8")
        link = folder / "link"
        try:
            os.symlink(external, link, target_is_directory=True)
        except (OSError, NotImplementedError):
            self.skipTest("symlink creation is not permitted on this host")
        with self.assertRaises(StoreError):
            safe_rmtree(folder)
        self.assertTrue((external / "keep.txt").is_file())
        link.unlink()
        safe_rmtree(folder)
        self.assertFalse(folder.exists())

    def test_file_lock_is_exclusive_across_handles(self):
        lock_path = self.root / "x.lock"
        first = FileLock(lock_path).acquire(timeout=0)
        second = FileLock(lock_path)
        with self.assertRaises(StoreError) as ctx:
            second.acquire(timeout=0)
        self.assertEqual(ctx.exception.code, "RESOURCE_BUSY")
        first.release()
        second.acquire(timeout=0).release()

    def test_manifest_scan_ready_partial_and_broken(self):
        model_id = "model-ready-1234567890"
        self.store.write_model_manifest(
            model_id,
            {
                "name": "Ready",
                "engine": "llama.cpp",
                "mode": "chat",
                "files": [{"role": "main", "path": "a.gguf", "size": 3}],
                "total_bytes": 3,
            },
        )
        files_dir = self.store.model_files_dir(model_id)
        files_dir.mkdir(parents=True, exist_ok=True)
        (files_dir / "a.gguf").write_bytes(b"abc")
        self.store.write_model_manifest(
            "model-broken-0000000000",
            {"name": "Broken", "engine": "llama.cpp", "files": [{"role": "main", "path": "missing.gguf", "size": 4}]},
        )
        (self.store.models_dir / "model-partial-0000000000" / ".work").mkdir(parents=True)
        # Unknown directory names are ignored, not taken over.
        (self.store.models_dir / "Unknown Dir").mkdir()
        scanned = {item["dir"]: item for item in self.store.scan_models()}
        self.assertEqual(scanned[model_id]["status"], "ready")
        self.assertEqual(scanned["model-broken-0000000000"]["status"], "broken")
        self.assertEqual(scanned["model-partial-0000000000"]["status"], "partial")
        self.assertNotIn("Unknown Dir", scanned)

    def test_atomic_write_roundtrip(self):
        path = self.root / "a" / "b.json"
        atomic_write_json(path, {"中文": "值", "n": 1})
        self.assertIn("值", path.read_text(encoding="utf-8"))
        leftovers = [p.name for p in path.parent.iterdir() if p.name.startswith(".tmp-")]
        self.assertEqual(leftovers, [])

    def test_builtin_onnx_runtime_is_always_ready(self):
        scanned = {item["dir"]: item for item in self.store.scan_runtimes()}
        self.assertEqual(scanned["host-onnxruntime"]["status"], "ready")
        self.assertEqual(scanned["host-onnxruntime"]["manifest"]["engine"], "onnxruntime")
        self.assertEqual(
            self.store.read_runtime_manifest("host-onnxruntime")["backend"],
            host_onnx_backend(),
        )
        self.assertEqual(scanned["host-mili-tts"]["status"], "ready")
        self.assertEqual(scanned["host-mili-tts"]["manifest"]["engine"], "mili-tts")
        self.assertEqual(self.store.read_runtime_manifest("host-mili-tts")["backend"], "cpu")
        self.assertEqual(scanned["host-zhima-tts"]["status"], "ready")
        self.assertEqual(scanned["host-zhima-tts"]["manifest"]["engine"], "zhima-tts")
        self.assertEqual(scanned["host-lvdou-tts"]["status"], "ready")
        self.assertEqual(scanned["host-lvdou-tts"]["manifest"]["engine"], "lvdou-tts")


if __name__ == "__main__":
    unittest.main()
