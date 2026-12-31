import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import helpers
from releases import (
    ReleaseFetcher,
    list_releases,
    parse_builds_for_release,
    resolve_build,
)
from store import StoreError


class ReleaseTests(unittest.TestCase):
    def test_parses_three_engines_and_both_backends(self):
        for engine in ("llama.cpp", "audio.cpp", "stable-diffusion.cpp"):
            release = helpers.model_release_fixture(engine)
            cuda = parse_builds_for_release(release, engine, "cuda")
            vulkan = parse_builds_for_release(release, engine, "vulkan")
            self.assertEqual(len(cuda), 1, engine)
            self.assertEqual(len(vulkan), 1, engine)
            self.assertEqual(cuda[0]["backend"], "cuda")
            self.assertIn("cudart", cuda[0]["dependencies"][0])
            self.assertEqual(vulkan[0]["dependencies"], [])
            if engine == "llama.cpp":
                self.assertEqual(cuda[0]["variant"], "cuda-12.4")
                self.assertEqual(vulkan[0]["variant"], "vulkan")
            if engine == "audio.cpp":
                self.assertEqual(cuda[0]["variant"], "cuda-12.4")
                self.assertTrue(cuda[0]["expected_dependency_patterns"])
            if engine == "stable-diffusion.cpp":
                self.assertEqual(cuda[0]["variant"], "cuda12")
                self.assertEqual(vulkan[0]["variant"], "vulkan")

    def test_multiple_cuda_versions_require_explicit_variant(self):
        release = {
            "tag_name": "b1",
            "assets": [
                {
                    "name": "llama-b1-bin-win-cuda-12.4-x64.zip",
                    "size": 10,
                    "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/b1/a.zip",
                    "digest": "sha256:" + "1" * 64,
                },
                {
                    "name": "llama-b1-bin-win-cuda-13.0-x64.zip",
                    "size": 11,
                    "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/b1/b.zip",
                    "digest": "sha256:" + "2" * 64,
                },
                {
                    "name": "cudart-llama-bin-win-cuda-12.4-x64.zip",
                    "size": 1,
                    "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/b1/c.zip",
                    "digest": "sha256:" + "3" * 64,
                },
                {
                    "name": "cudart-llama-bin-win-cuda-13.0-x64.zip",
                    "size": 1,
                    "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/b1/d.zip",
                    "digest": "sha256:" + "4" * 64,
                },
            ],
        }
        fetcher = ReleaseFetcher(fetch_json=lambda url: release, fetch_text=lambda url: "")
        with self.assertRaises(StoreError) as ctx:
            resolve_build(fetcher, "llama.cpp", "cuda", "b1")
        self.assertEqual(ctx.exception.code, "INVALID_ARGUMENTS")
        self.assertIn("variant", ctx.exception.message)
        build = resolve_build(fetcher, "llama.cpp", "cuda", "b1", "cuda-13.0")
        self.assertEqual(build["variant"], "cuda-13.0")
        self.assertEqual([a["role"] for a in build["assets"]], ["main", "dependency"])

    def test_checksum_asset_is_used_when_asset_digest_missing(self):
        release = {
            "tag_name": "v1",
            "assets": [
                {
                    "name": "llama-v1-bin-win-vulkan-x64.zip",
                    "size": 5,
                    "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/v1/main.zip",
                },
                {
                    "name": "SHA256SUMS",
                    "size": 70,
                    "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/v1/SHA256SUMS",
                },
            ],
        }
        digest = "a" * 64
        fetcher = ReleaseFetcher(
            fetch_json=lambda url: release,
            fetch_text=lambda url: f"{digest}  llama-v1-bin-win-vulkan-x64.zip\n",
        )
        build = resolve_build(fetcher, "llama.cpp", "vulkan", "v1")
        self.assertEqual(build["assets"][0]["sha256"], digest)

        missing = {
            "tag_name": "v1",
            "assets": [
                {
                    "name": "llama-v1-bin-win-vulkan-x64.zip",
                    "size": 5,
                    "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/v1/main.zip",
                }
            ],
        }
        fetcher2 = ReleaseFetcher(fetch_json=lambda url: missing, fetch_text=lambda url: "")
        with self.assertRaises(StoreError) as ctx:
            resolve_build(fetcher2, "llama.cpp", "vulkan", "v1")
        self.assertEqual(ctx.exception.code, "CHECKSUM_MISMATCH")

    def test_missing_cudart_dependency_is_rejected(self):
        release = {
            "tag_name": "v1",
            "assets": [
                {
                    "name": "audio-v1-bin-windows-x64-cuda12.4.zip",
                    "size": 5,
                    "browser_download_url": "https://github.com/0xShug0/audio.cpp/releases/download/v1/main.zip",
                    "digest": "sha256:" + "a" * 64,
                }
            ],
        }
        fetcher = ReleaseFetcher(fetch_json=lambda url: release, fetch_text=lambda url: "")
        with self.assertRaises(StoreError) as ctx:
            resolve_build(fetcher, "audio.cpp", "cuda", "v1")
        self.assertEqual(ctx.exception.code, "UNSUPPORTED_PLATFORM")

    def test_latest_resolves_to_exact_tag_and_listing_is_offline_injected(self):
        release = helpers.model_release_fixture("llama.cpp")
        fetcher = helpers.fake_release_fetcher({"llama.cpp": release})
        listing = list_releases(fetcher, "llama.cpp")
        self.assertEqual({b["variant"] for b in listing["builds"]}, {"cuda-12.4", "vulkan"})
        for build in listing["builds"]:
            self.assertTrue(build["checksum_available"])
            self.assertGreater(build["total_bytes"], 0)
        resolved = resolve_build(fetcher, "llama.cpp", "cuda", "latest")
        self.assertEqual(resolved["tag"], "b5000")
        self.assertEqual(resolved["platform"], "windows-x64")
        self.assertTrue(resolved["runtime_id"].startswith("rt-"))

    def test_latest_skips_source_only_and_keeps_github_prerelease_windows_builds(self):
        """llama.cpp official bXXXX Windows ZIPs are GitHub prereleases."""
        from releases import ReleaseFetcher, REPOS

        windows = helpers.model_release_fixture("llama.cpp")
        windows["tag_name"] = "b13852"
        windows["prerelease"] = True
        windows["draft"] = False
        windows["published_at"] = "2026-12-31T00:00:00Z"
        windows["id"] = 2
        windows["assets"][0]["name"] = "llama-b13852-bin-win-cuda-12.4-x64.zip"
        windows["assets"][2]["name"] = "llama-b13852-bin-win-vulkan-x64.zip"
        source_only = {
            "tag_name": "v1.2.0",
            "prerelease": False,
            "draft": False,
            "published_at": "2026-12-30T00:00:00Z",
            "id": 1,
            "assets": [
                {
                    "name": "source.tar.gz",
                    "size": 10,
                    "browser_download_url": "https://github.com/ggml-org/llama.cpp/releases/download/v1.2.0/source.tar.gz",
                    "digest": "sha256:" + "a" * 64,
                }
            ],
        }

        def fetch_json(url):
            repo = REPOS["llama.cpp"]
            if f"/repos/{repo}/releases" not in url:
                raise AssertionError(url)
            return [source_only, windows]

        fetcher = ReleaseFetcher(fetch_json=fetch_json, fetch_text=lambda url: "")
        listing = list_releases(fetcher, "llama.cpp", "cuda")
        self.assertEqual([b["tag"] for b in listing["builds"]], ["b13852"])
        resolved = resolve_build(fetcher, "llama.cpp", "cuda", "latest", "cuda-12.4")
        self.assertEqual(resolved["tag"], "b13852")

    def test_sd_windows_zip_uses_short_commit_not_full_release_tag(self):
        release = {
            "tag_name": "master-1352-400a530",
            "assets": [
                {
                    "name": "sd-master-400a530-bin-win-cuda12-x64.zip",
                    "size": 80,
                    "browser_download_url": "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1352-400a530/sd-master-400a530-bin-win-cuda12-x64.zip",
                    "digest": "sha256:" + "a" * 64,
                },
                {
                    "name": "cudart-sd-bin-win-cu12-x64.zip",
                    "size": 20,
                    "browser_download_url": "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1352-400a530/cudart-sd-bin-win-cu12-x64.zip",
                    "digest": "sha256:" + "b" * 64,
                },
                {
                    "name": "sd-master-400a530-bin-win-vulkan-x64.zip",
                    "size": 30,
                    "browser_download_url": "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1352-400a530/sd-master-400a530-bin-win-vulkan-x64.zip",
                    "digest": "sha256:" + "c" * 64,
                },
            ],
        }
        fetcher = helpers.fake_release_fetcher({"stable-diffusion.cpp": release})
        cuda = resolve_build(fetcher, "stable-diffusion.cpp", "cuda", "master-1352-400a530")
        self.assertEqual(cuda["tag"], "master-1352-400a530")
        self.assertEqual(cuda["assets"][0]["name"], "sd-master-400a530-bin-win-cuda12-x64.zip")
        vulkan = resolve_build(fetcher, "stable-diffusion.cpp", "vulkan", "master-1352-400a530")
        self.assertEqual(vulkan["assets"][0]["name"], "sd-master-400a530-bin-win-vulkan-x64.zip")

    def test_wrong_backend_or_missing_release_reports_stable_error(self):
        release = helpers.model_release_fixture("stable-diffusion.cpp")
        fetcher = helpers.fake_release_fetcher({"stable-diffusion.cpp": release})
        build = resolve_build(fetcher, "stable-diffusion.cpp", "cuda", release["tag_name"])
        self.assertEqual(build["variant"], "cuda12")
        self.assertIn("cudart-sd-bin-win-cu12-x64.zip", build["dependencies"])
        with self.assertRaises(StoreError) as ctx:
            resolve_build(fetcher, "stable-diffusion.cpp", "cuda", "missing-tag")
        self.assertEqual(ctx.exception.code, "NOT_FOUND")


if __name__ == "__main__":
    unittest.main()
