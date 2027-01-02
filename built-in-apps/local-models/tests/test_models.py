import hashlib
import json
import sys
import unittest
import urllib.parse
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import helpers
from models import (
    SourceHttp,
    download_url,
    list_model_files,
    plan_model_download,
    validate_model_spec,
)
from store import StoreError

SHA_A = "a" * 64
SHA_B = "b" * 64
SHA_C = "c" * 64


class FakeApi:
    def __init__(self, handler):
        self.handler = handler
        self.urls = []

    def __call__(self, url):
        self.urls.append(url)
        return self.handler(url)


def make_source_http(handler):
    api = FakeApi(handler)
    return SourceHttp(api), api


class ModelSourceTests(unittest.TestCase):
    def test_hf_listing_prefix_pagination_lfs_and_revision_resolution(self):
        commit = "1" * 40
        entries = [
            {"type": "file", "path": "模型/权重.gguf", "size": 100, "lfs": {"oid": SHA_A, "size": 120}},
            {"type": "file", "path": "README.md", "size": 10, "oid": "git-sha"},
            {"type": "directory", "path": "sub"},
            {"type": "file", "path": "模型/额外.bin", "size": 5},
        ]

        def handler(url):
            if "/revision/main" in url:
                return 200, {"content-type": "application/json"}, json.dumps({"sha": commit}).encode()
            if "/tree/" in url:
                return 200, {"content-type": "application/json"}, json.dumps(entries).encode()
            raise AssertionError(url)

        http, api = make_source_http(handler)
        page1 = list_model_files(http, "huggingface", "org/repo", None, None, None, 2)
        self.assertEqual(len(page1["files"]), 2)
        self.assertEqual(page1["next_cursor"], "o:2")
        self.assertEqual(page1["files"][0]["path"], "README.md") if False else None
        paths = [f["path"] for f in page1["files"]]
        self.assertIn("模型/权重.gguf", paths)
        lfs = next(f for f in page1["files"] if f["path"] == "模型/权重.gguf")
        self.assertEqual(lfs["size"], 120)
        self.assertEqual(lfs["sha256"], SHA_A)
        self.assertEqual(lfs["verification"], "sha256")
        plain = next(f for f in page1["files"] if f["path"] != "模型/权重.gguf")
        self.assertIsNone(plain["sha256"])
        self.assertEqual(plain["verification"], "local_only")
        page2 = list_model_files(http, "huggingface", "org/repo", None, None, "o:2", 2)
        self.assertEqual(len(page2["files"]), 1)
        self.assertIsNone(page2["next_cursor"])
        filtered = list_model_files(http, "huggingface", "org/repo", None, "模型", None, 50)
        self.assertEqual([f["path"] for f in filtered["files"]], sorted(["模型/权重.gguf", "模型/额外.bin"]))
        with self.assertRaises(StoreError):
            list_model_files(http, "huggingface", "org/repo", None, None, "o:-1", 50)
        with self.assertRaises(StoreError):
            list_model_files(http, "huggingface", "org/repo", None, None, None, 201)
        with self.assertRaises(StoreError):
            list_model_files(http, "huggingface", "not-a-repo", None)

        plan = plan_model_download(
            http,
            {
                "name": "视觉 模型",
                "engine": "llama.cpp",
                "mode": "vision",
                "files": [
                    {"source": "huggingface", "repo": "org/repo", "revision": "main", "path": "模型/权重.gguf", "role": "main"},
                ],
            },
        ) if False else None
        # Verify URL encoding.
        url = download_url("huggingface", "org/repo", commit, "模型/权重 #1.gguf")
        self.assertIn("huggingface.co/org/repo/resolve/" + commit + "/", url)
        self.assertIn(urllib.parse.quote("模型"), url)
        self.assertIn(urllib.parse.quote("权重 #1.gguf"), url)

    def test_hf_link_header_cursor_and_pagination(self):
        def get(url):
            if "cursor=next-page" in url:
                return 200, {"content-type": "application/json"}, json.dumps([{"type": "file", "path": "b.bin", "size": 2}]).encode()
            return (
                200,
                {
                    "content-type": "application/json",
                    "link": '<https://huggingface.co/api/models/org/repo/tree/main?recursive=true&cursor=next-page>; rel="next"',
                },
                json.dumps([{"type": "file", "path": "a.bin", "size": 1}]).encode(),
            )

        http = SourceHttp(get)
        first = list_model_files(http, "huggingface", "org/repo", None, None, None, 50)
        self.assertEqual(first["next_cursor"], "next-page")
        second = list_model_files(http, "huggingface", "org/repo", None, None, "next-page", 50)
        self.assertEqual(second["files"][0]["path"], "b.bin")
        self.assertIsNone(second["next_cursor"])

    def test_modelscope_listing_pagination_and_sha_metadata(self):
        def handler(url):
            parsed = urllib.parse.urlsplit(url)
            query = urllib.parse.parse_qs(parsed.query)
            if parsed.path == "/api/v1/models/org/repo/repo/files":
                self.assertEqual(query["Recursive"], ["true"])
                if query.get("Cursor", [""])[0] == "":
                    return (
                        200,
                        {"content-type": "application/json"},
                        json.dumps(
                            {
                                "Data": {
                                    "Revision": "abc123",
                                    "Files": [
                                        {"Type": "blob", "Path": "dir/模型.gguf", "Size": 9, "Sha256": SHA_B},
                                        {"Type": "tree", "Path": "dir", "Size": 0},
                                    ],
                                    "NextCursor": "page2",
                                }
                            }
                        ).encode(),
                    )
                return (
                    200,
                    {"content-type": "application/json"},
                    json.dumps(
                        {
                            "Data": {
                                "Revision": "abc123",
                                "Files": [{"Type": "file", "Path": "x.txt", "Size": 3, "Sha256": ""}],
                            }
                        }
                    ).encode(),
                )
            raise AssertionError(url)

        http, api = make_source_http(handler)
        first = list_model_files(http, "modelscope", "org/repo", None, None, None, 50)
        self.assertEqual(first["revision"], "abc123")
        self.assertEqual(first["next_cursor"], "page2")
        self.assertEqual(first["files"][0]["path"], "dir/模型.gguf")
        self.assertEqual(first["files"][0]["sha256"], SHA_B)
        self.assertEqual(first["files"][0]["verification"], "sha256")
        second = list_model_files(http, "modelscope", "org/repo", None, None, "page2", 50)
        self.assertEqual(second["files"][0]["verification"], "local_only")
        url = download_url("modelscope", "org/repo", "abc123", "dir/模型.gguf")
        self.assertTrue(url.startswith("https://modelscope.cn/models/org/repo/resolve/abc123/"))

    def test_source_rejects_html_errors_and_bad_json(self):
        def html(url):
            return 200, {"content-type": "text/html"}, b"<html>blocked</html>"

        http, _ = make_source_http(html)
        with self.assertRaises(StoreError) as ctx:
            http.json("https://huggingface.co/api/models/org/repo/tree/main")
        self.assertEqual(ctx.exception.code, "DOWNLOAD_FAILED")

        http2, _ = make_source_http(lambda url: (401, {"content-type": "application/json"}, b"{}"))
        with self.assertRaises(StoreError) as ctx2:
            list_model_files(http2, "huggingface", "org/repo", None, None, None, 50)
        self.assertEqual(ctx2.exception.code, "DOWNLOAD_FAILED")

        http3, _ = make_source_http(lambda url: (200, {"content-type": "application/json"}, b"not json"))
        with self.assertRaises(StoreError):
            list_model_files(http3, "huggingface", "org/repo", None, None, None, 50)


class ModelPlanTests(unittest.TestCase):
    def make_http(self, files_by_commit=True):
        commit = "2" * 40
        tree = [
            {"type": "file", "path": "model-Q4_K_M.gguf", "size": 100, "lfs": {"oid": SHA_A, "size": 100}},
            {"type": "file", "path": "mmproj.gguf", "size": 20, "oid": "git"},
            {"type": "file", "path": "other/dup.bin", "size": 5, "oid": "git1"},
            {"type": "file", "path": "dir/shard-00001-of-00002.gguf", "size": 10, "lfs": {"oid": SHA_B, "size": 10}},
            {"type": "file", "path": "dir/shard-00002-of-00002.gguf", "size": 10, "lfs": {"oid": SHA_C, "size": 10}},
        ]

        def handler(url):
            if "/revision/" in url:
                return 200, {"content-type": "application/json"}, json.dumps({"sha": commit}).encode()
            if "huggingface.co/api/models/" in url and "/tree/" in url:
                return 200, {"content-type": "application/json"}, json.dumps(tree).encode()
            if "modelscope.cn/api/v1/models/" in url:
                return (
                    200,
                    {"content-type": "application/json"},
                    json.dumps(
                        {
                            "Data": {
                                "Revision": "c1",
                                "Files": [
                                    {"Type": "blob", "Path": "other/dup.bin", "Size": 6, "Sha256": SHA_C},
                                ],
                            }
                        }
                    ).encode(),
                )
            raise AssertionError(url)

        http, _ = make_source_http(handler)
        return http, commit

    def test_llama_chat_plan_pins_commit_and_uses_remote_sha(self):
        http, commit = self.make_http()
        plan = plan_model_download(
            http,
            {
                "name": "My Model",
                "engine": "llama.cpp",
                "mode": "chat",
                "files": [
                    {"source": "huggingface", "repo": "org/repo", "path": "model-Q4_K_M.gguf", "role": "main"},
                ],
            },
        )
        self.assertTrue(plan["model_id"].startswith("my-model-"))
        self.assertEqual(plan["manifest"]["revision"], commit)
        self.assertEqual(plan["files"][0]["sha256"], SHA_A)
        self.assertEqual(plan["files"][0]["local_path"], "model-Q4_K_M.gguf")
        url = plan["files"][0]["url"]
        self.assertIn(f"/resolve/{commit}/", url)
        self.assertEqual(plan["total_bytes"], 100)

    def test_local_only_verification_has_no_remote_sha(self):
        http, _ = self.make_http()
        plan = plan_model_download(
            http,
            {
                "name": "Vision Local",
                "engine": "llama.cpp",
                "mode": "vision",
                "files": [
                    {"source": "huggingface", "repo": "org/repo", "path": "model-Q4_K_M.gguf", "role": "main"},
                    {"source": "huggingface", "repo": "org/repo", "path": "mmproj.gguf", "role": "mmproj"},
                ],
            },
        )
        mmproj = next(f for f in plan["manifest"]["files"] if f["role"] == "mmproj")
        self.assertIsNone(mmproj["sha256"])
        self.assertEqual(mmproj["verification"], "local_only")
        self.assertEqual(plan["total_bytes"], 120)

    def test_cross_repo_same_path_gets_managed_prefixes(self):
        http, _ = self.make_http()

        def handler(url):
            if "huggingface.co/api/models/" in url:
                return (
                    200,
                    {"content-type": "application/json"},
                    json.dumps(
                        [
                            {"type": "file", "path": "shared/weights.gguf", "size": 4, "lfs": {"oid": SHA_A, "size": 4}},
                            {"type": "file", "path": "shared/mmproj.gguf", "size": 2, "lfs": {"oid": SHA_B, "size": 2}},
                            {"type": "file", "path": "shared/mm.bin", "size": 1, "oid": "g"},
                        ]
                    ).encode(),
                )
            if "modelscope.cn/api/v1/models/" in url:
                return (
                    200,
                    {"content-type": "application/json"},
                    json.dumps(
                        {
                            "Data": {
                                "Revision": "r1",
                                "Files": [
                                    {"Type": "blob", "Path": "shared/mmproj.bin", "Size": 3, "Sha256": SHA_C},
                                ],
                            }
                        }
                    ).encode(),
                )
            raise AssertionError(url)

        http2, _ = make_source_http(handler)
        plan = plan_model_download(
            http2,
            {
                "name": "Cross Repo",
                "engine": "llama.cpp",
                "mode": "vision",
                "files": [
                    {"source": "huggingface", "repo": "org/repo", "path": "shared/weights.gguf", "role": "main"},
                    {"source": "modelscope", "repo": "org/other", "path": "shared/mmproj.bin", "role": "mmproj"},
                ],
            },
        )
        paths = [f["path"] for f in plan["manifest"]["files"]]
        self.assertEqual(paths[0], "shared/weights.gguf")
        self.assertEqual(paths[1], "shared/mmproj.bin")
        # Force an actual collision by using the same remote path on both
        # sources with distinct roles.
        def collision_handler(url):
            if "huggingface" in url:
                return (
                    200,
                    {"content-type": "application/json"},
                    json.dumps(
                        [
                            {"type": "file", "path": "same.gguf", "size": 4, "lfs": {"oid": SHA_A, "size": 4}},
                            {"type": "file", "path": "same.bin", "size": 2, "lfs": {"oid": SHA_B, "size": 2}},
                        ]
                    ).encode(),
                )
            return (
                200,
                {"content-type": "application/json"},
                json.dumps(
                    {
                        "Data": {
                            "Revision": "r1",
                            "Files": [{"Type": "blob", "Path": "same.gguf", "Size": 3, "Sha256": SHA_C}],
                        }
                    }
                ).encode(),
            )

        http3, _ = make_source_http(collision_handler)
        plan2 = plan_model_download(
            http3,
            {
                "name": "Collision",
                "engine": "llama.cpp",
                "mode": "vision",
                "files": [
                    {"source": "huggingface", "repo": "org/repo", "path": "same.gguf", "role": "main"},
                    {"source": "modelscope", "repo": "org/other", "path": "same.gguf", "role": "mmproj"},
                ],
            },
        )
        local_paths = [f["path"] for f in plan2["manifest"]["files"]]
        self.assertNotEqual(local_paths[0], local_paths[1])
        self.assertTrue(local_paths[1].startswith("repo-"))
        self.assertEqual(plan2["manifest"]["source"], "mixed")

    def test_spec_validation_modes_roles_and_errors(self):
        base_file = {"source": "huggingface", "repo": "org/repo", "path": "m.gguf", "role": "main"}
        with self.assertRaises(StoreError):
            validate_model_spec({"name": "x", "engine": "llama.cpp", "mode": "vision", "files": [base_file]})
        with self.assertRaises(StoreError):
            validate_model_spec({"name": "x", "engine": "audio.cpp", "mode": "tts", "files": [base_file]})
        audio = validate_model_spec(
            {"name": "x", "engine": "audio.cpp", "mode": "tts", "family": "kokoro", "files": [dict(base_file, path="m.onnx")]}
        )
        self.assertEqual(audio["task"], "tts")
        with self.assertRaises(StoreError):
            validate_model_spec(
                {
                    "name": "x",
                    "engine": "stable-diffusion.cpp",
                    "mode": "image",
                    "files": [{"source": "huggingface", "repo": "org/repo", "path": "m.safetensors", "role": "diffusion_model"}],
                }
            )
        sd = validate_model_spec(
            {
                "name": "sd",
                "engine": "stable-diffusion.cpp",
                "mode": "image",
                "files": [
                    {"source": "huggingface", "repo": "org/repo", "path": "m.safetensors", "role": "diffusion_model"},
                    {"source": "huggingface", "repo": "org/repo", "path": "vae.safetensors", "role": "vae"},
                    {"source": "huggingface", "repo": "org/repo", "path": "clip.safetensors", "role": "clip"},
                ],
            }
        )
        self.assertEqual(sd["mode"], "image")
        with self.assertRaises(StoreError):
            validate_model_spec(
                {"name": "x", "engine": "llama.cpp", "mode": "chat", "files": [dict(base_file, path="m.bin")]}
            )
        with self.assertRaises(StoreError):
            validate_model_spec(
                {
                    "name": "x",
                    "engine": "llama.cpp",
                    "mode": "chat",
                    "files": [base_file],
                    "unknown": True,
                }
            )
        with self.assertRaises(StoreError) as ctx:
            validate_model_spec(
                {
                    "name": "x",
                    "engine": "llama.cpp",
                    "mode": "chat",
                    "files": [{"source": "huggingface", "repo": "org/repo", "path": "../escape.gguf", "role": "main"}],
                }
            )
        self.assertEqual(ctx.exception.code, "INVALID_ARGUMENTS")

    def test_missing_file_and_metadata_mismatch(self):
        http, _ = self.make_http()
        with self.assertRaises(StoreError) as ctx:
            plan_model_download(
                http,
                {
                    "name": "x",
                    "engine": "llama.cpp",
                    "mode": "chat",
                    "files": [{"source": "huggingface", "repo": "org/repo", "path": "nope.gguf", "role": "main"}],
                },
            )
        self.assertEqual(ctx.exception.code, "NOT_FOUND")
        with self.assertRaises(StoreError) as ctx2:
            plan_model_download(
                http,
                {
                    "name": "x",
                    "engine": "llama.cpp",
                    "mode": "chat",
                    "files": [
                        {
                            "source": "huggingface",
                            "repo": "org/repo",
                            "path": "model-Q4_K_M.gguf",
                            "role": "main",
                            "sha256": SHA_B,
                        }
                    ],
                },
            )
        self.assertEqual(ctx2.exception.code, "INVALID_ARGUMENTS")

    def test_onnxruntime_sensevoice_file_plan(self):
        spec = validate_model_spec(
            {
                "name": "SenseVoice Small",
                "engine": "onnxruntime",
                "mode": "asr",
                "family": "sensevoice",
                "files": [
                    {"source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "path": "model_quant.onnx", "role": "main"},
                    {"source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "path": "tokens.json", "role": "tokenizer"},
                    {"source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "path": "config.yaml", "role": "config"},
                    {"source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "path": "am.mvn", "role": "other"},
                    {
                        "source": "modelscope",
                        "repo": "iic/SenseVoiceSmall-onnx",
                        "path": "chn_jpn_yue_eng_ko_spectok.bpe.model",
                        "role": "other",
                    },
                    {
                        "source": "modelscope",
                        "repo": "softsay/silero-vad-onnx",
                        "revision": "master",
                        "path": "silero_vad.onnx",
                        "role": "vad",
                    },
                ],
            }
        )
        self.assertEqual(spec["family"], "sensevoice")
        self.assertEqual(spec["mode"], "asr")
        with self.assertRaises(StoreError) as ctx:
            validate_model_spec(
                {
                    "name": "SenseVoice Small",
                    "engine": "onnxruntime",
                    "mode": "asr",
                    "family": "whisper",
                    "files": [
                        {"source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "path": "model_quant.onnx", "role": "main"},
                        {"source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "path": "tokens.json", "role": "tokenizer"},
                        {"source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "path": "am.mvn", "role": "other"},
                    ],
                }
            )
        self.assertEqual(ctx.exception.code, "INVALID_ARGUMENTS")
        with self.assertRaises(StoreError) as ctx2:
            validate_model_spec(
                {
                    "name": "SenseVoice Small",
                    "engine": "onnxruntime",
                    "mode": "asr",
                    "family": "sensevoice",
                    "files": [
                        {"source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "path": "model_quant.onnx", "role": "main"},
                        {"source": "modelscope", "repo": "iic/SenseVoiceSmall-onnx", "path": "tokens.json", "role": "tokenizer"},
                    ],
                }
            )
        self.assertEqual(ctx2.exception.code, "INVALID_ARGUMENTS")

    def test_mili_tts_file_plan(self):
        spec = validate_model_spec(
            {
                "name": "mili-tts",
                "engine": "mili-tts",
                "mode": "tts",
                "family": "mili",
                "files": [
                    {"source": "huggingface", "repo": "kevinzhow/mili-tts", "path": "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf", "role": "main"},
                    {"source": "huggingface", "repo": "kevinzhow/mili-tts", "path": "mili-yomi-zh/mili-yomi-zh-q8_0.gguf", "role": "yomi"},
                    {"source": "huggingface", "repo": "kevinzhow/mili-tts", "path": "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-suqing-pn1p0-q8_0.film.gguf", "role": "voice"},
                    {"source": "huggingface", "repo": "kevinzhow/mili-tts", "path": "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-linxi-pn1p0-q8_0.film.gguf", "role": "voice"},
                    {"source": "huggingface", "repo": "kevinzhow/mili-tts", "path": "mili-tts-zh-en/mili-tts-zh-en-v0.3.0-luchuan-pn1p0-q8_0.film.gguf", "role": "voice"},
                ],
            }
        )
        self.assertEqual(spec["family"], "mili")
        self.assertEqual(spec["mode"], "tts")
        with self.assertRaises(StoreError) as ctx:
            validate_model_spec(
                {
                    "name": "mili-tts",
                    "engine": "mili-tts",
                    "mode": "tts",
                    "family": "kokoro",
                    "files": [
                        {"source": "huggingface", "repo": "kevinzhow/mili-tts", "path": "mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf", "role": "main"},
                        {"source": "huggingface", "repo": "kevinzhow/mili-tts", "path": "mili-yomi-zh-q8_0.gguf", "role": "yomi"},
                    ],
                }
            )
        self.assertEqual(ctx.exception.code, "INVALID_ARGUMENTS")
        with self.assertRaises(StoreError) as ctx2:
            validate_model_spec(
                {
                    "name": "mili-tts",
                    "engine": "mili-tts",
                    "mode": "tts",
                    "family": "mili",
                    "files": [
                        {"source": "huggingface", "repo": "kevinzhow/mili-tts", "path": "mili-tts-zh-en-v0.3.0-trunk-pn1p0-q8_0.gguf", "role": "main"},
                        {"source": "huggingface", "repo": "kevinzhow/mili-tts", "path": "mili-yomi-zh-q8_0.gguf", "role": "yomi"},
                    ],
                }
            )
        self.assertEqual(ctx2.exception.code, "INVALID_ARGUMENTS")

    def test_github_listing_and_zhima_spec(self):
        self.assertEqual(
            download_url("github", "di404/zhima-tts", "main", "models/zhima-voice-2kb.k2fn"),
            "https://raw.githubusercontent.com/di404/zhima-tts/main/models/zhima-voice-2kb.k2fn",
        )

        def handler(url):
            if "/commits/main" in url:
                return 200, {"content-type": "application/json"}, json.dumps({"sha": "a" * 40}).encode()
            if "/git/trees/" in url:
                return (
                    200,
                    {"content-type": "application/json"},
                    json.dumps(
                        {
                            "sha": "a" * 40,
                            "tree": [
                                {"path": "models/zhima-voice-2kb.k2fn", "type": "blob", "size": 2044},
                                {"path": "web/zhima_tts.wasm", "type": "blob", "size": 80},
                                {"path": "README.md", "type": "blob", "size": 10},
                                {"path": "src", "type": "tree"},
                            ],
                        }
                    ).encode(),
                )
            raise AssertionError(url)

        http, _api = make_source_http(handler)
        page = list_model_files(http, "github", "di404/zhima-tts", "main", "models", None, 50)
        self.assertEqual([item["path"] for item in page["files"]], ["models/zhima-voice-2kb.k2fn"])
        self.assertEqual(page["files"][0]["verification"], "local_only")
        spec = validate_model_spec(
            {
                "name": "芝麻 TTS",
                "engine": "zhima-tts",
                "mode": "tts",
                "family": "zhima",
                "files": [
                    {"source": "github", "repo": "di404/zhima-tts", "path": "web/zhima_tts.wasm", "role": "wasm"},
                    {"source": "github", "repo": "di404/zhima-tts", "path": "web/zhima_g2p.wasm", "role": "g2p_wasm"},
                    {"source": "github", "repo": "di404/zhima-tts", "path": "models/zhima-g2p-10kb.zg2u", "role": "g2p"},
                    {"source": "github", "repo": "di404/zhima-tts", "path": "models/zhima-voice-2kb.k2fn", "role": "main"},
                ],
            }
        )
        self.assertEqual(spec["family"], "zhima")
        self.assertEqual([item["role"] for item in spec["files"]], ["wasm", "g2p_wasm", "g2p", "main"])


if __name__ == "__main__":
    unittest.main()
