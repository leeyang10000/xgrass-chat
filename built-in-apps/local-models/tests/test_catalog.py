import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import helpers  # noqa: F401
from catalog import CATALOG_DIR, catalog_download_spec, get_catalog_entry, load_catalog
from models import download_url
from store import StoreError


class CatalogTests(unittest.TestCase):
    def test_bundled_catalog_lists_presets_with_files_runtime_and_start(self):
        files = sorted(path.stem for path in CATALOG_DIR.glob("*.json"))
        self.assertEqual(files, ["lvdou-tts", "mili-tts", "sensevoice-small", "zhima-tts"])
        models = load_catalog()
        self.assertEqual([item["id"] for item in models], ["lvdou-tts", "mili-tts", "sensevoice-small", "zhima-tts"])
        for entry in models:
            self.assertEqual((CATALOG_DIR / f"{entry['id']}.json").is_file(), True)

        sensevoice = get_catalog_entry("sensevoice-small")
        self.assertEqual(sensevoice["engine"], "onnxruntime")
        self.assertEqual(sensevoice["mode"], "asr")
        self.assertEqual([item["id"] for item in sensevoice["runtimes"]], ["host-onnxruntime"])
        self.assertEqual(sensevoice["runtime"]["id"], "host-onnxruntime")
        self.assertEqual(sensevoice["start"]["runtime_id"], "host-onnxruntime")
        self.assertEqual(sensevoice["start"]["endpoint"], "/api/asr")
        self.assertEqual(len(sensevoice["files"]), 6)
        self.assertEqual(sensevoice["files"][0]["path"], "model_quant.onnx")
        self.assertEqual(sensevoice["files"][0]["role"], "main")
        self.assertEqual(
            sensevoice["files"][0]["url"],
            download_url("modelscope", "iic/SenseVoiceSmall-onnx", "master", "model_quant.onnx"),
        )
        vad = sensevoice["files"][-1]
        self.assertEqual(vad["role"], "vad")
        self.assertEqual(vad["source"], "modelscope")
        self.assertEqual(vad["repo"], "softsay/silero-vad-onnx")
        self.assertEqual(vad["path"], "silero_vad.onnx")
        self.assertEqual(
            vad["url"],
            download_url("modelscope", "softsay/silero-vad-onnx", "master", "silero_vad.onnx"),
        )

        mili = get_catalog_entry("mili-tts")
        self.assertEqual(mili["engine"], "mili-tts")
        self.assertEqual([item["id"] for item in mili["runtimes"]], ["host-mili-tts"])
        self.assertEqual(mili["runtime"]["id"], "host-mili-tts")
        self.assertEqual(mili["start"]["endpoint"], "/api/tts")
        self.assertEqual(len(mili["files"]), 5)
        self.assertTrue(mili["files"][0]["path"].endswith("mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf"))
        self.assertEqual(
            mili["files"][0]["url"],
            download_url("huggingface", "kevinzhow/mili-tts", "main", mili["files"][0]["path"]),
        )

        zhima = get_catalog_entry("zhima-tts")
        self.assertEqual(zhima["engine"], "zhima-tts")
        self.assertEqual(zhima["source"], "github")
        self.assertEqual([item["id"] for item in zhima["runtimes"]], ["host-zhima-tts"])
        self.assertEqual(zhima["start"]["runtime_id"], "host-zhima-tts")
        self.assertTrue(zhima["files"][0]["url"].startswith("https://raw.githubusercontent.com/di404/zhima-tts/"))

        lvdou = get_catalog_entry("lvdou-tts")
        self.assertEqual(lvdou["engine"], "lvdou-tts")
        self.assertEqual([item["id"] for item in lvdou["runtimes"]], ["host-lvdou-tts"])
        g2p = next(item for item in lvdou["files"] if item["role"] == "g2p")
        self.assertEqual(g2p["repo"], "di404/zhima-tts")
        self.assertEqual(
            g2p["url"],
            download_url("github", "di404/zhima-tts", "main", "models/zhima-g2p-10kb.zg2u"),
        )

        spec = catalog_download_spec("sensevoice-small")
        self.assertEqual(spec["name"], "SenseVoice Small")
        self.assertEqual(spec["engine"], "onnxruntime")
        self.assertEqual(spec["family"], "sensevoice")
        self.assertEqual([item["path"] for item in spec["files"]], [item["path"] for item in sensevoice["files"]])

        with self.assertRaises(StoreError) as ctx:
            get_catalog_entry("missing-model")
        self.assertEqual(ctx.exception.code, "NOT_FOUND")

    def test_catalog_file_name_must_match_id(self):
        root = Path(tempfile.mkdtemp(prefix="lm-catalog-"))
        try:
            (root / "wrong-name.json").write_text(
                (CATALOG_DIR / "mili-tts.json").read_text(encoding="utf-8"),
                encoding="utf-8",
            )
            with self.assertRaises(StoreError) as ctx:
                load_catalog(root)
            self.assertEqual(ctx.exception.code, "SERVICE_FAILED")
            self.assertIn("file name", ctx.exception.message)
        finally:
            helpers.cleanup_dir(root)

    def test_catalog_accepts_multiple_runtimes(self):
        root = Path(tempfile.mkdtemp(prefix="lm-catalog-multi-rt-"))
        try:
            (root / "demo-chat.json").write_text(
                """
{
  "id": "demo-chat",
  "name": "Demo Chat",
  "engine": "llama.cpp",
  "mode": "chat",
  "source": "huggingface",
  "repo": "org/demo",
  "revision": "main",
  "runtimes": [
    { "engine": "llama.cpp", "kind": "package", "backend": "cuda" },
    { "engine": "llama.cpp", "kind": "package", "backend": "vulkan" }
  ],
  "start": {},
  "files": [{ "path": "model.gguf", "role": "main" }]
}
""".strip(),
                encoding="utf-8",
            )
            models = load_catalog(root)
            self.assertEqual(len(models), 1)
            runtimes = models[0]["runtimes"]
            self.assertEqual([item["backend"] for item in runtimes], ["cuda", "vulkan"])
            self.assertEqual(models[0]["runtime"]["backend"], "cuda")
        finally:
            helpers.cleanup_dir(root)
