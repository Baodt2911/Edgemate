"""Tests for scripts/verify-updater-release.py (run by `npm run test:workflows`)."""
import sys
sys.dont_write_bytecode = True  # no __pycache__ beside the scripts
import base64
import importlib.util
import json
import shutil
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIX = HERE / "fixtures" / "updater"
spec = importlib.util.spec_from_file_location("verify", HERE / "verify-updater-release.py")
verify = importlib.util.module_from_spec(spec)
spec.loader.exec_module(verify)

PUB = (FIX / "test-key.pub").read_text().strip()
SIG = (FIX / "pkg.bin.sig").read_text().strip()
OTHER = (FIX / "other-key.sig").read_text().strip()

API = "https://api.github.com/repos/o/r/releases/assets/"
WEB = "https://github.com/o/r/releases/download/v1/"
NAMES = ["E_1.0.0_amd64.AppImage", "E_1.0.0_amd64.deb", "E_1.0.0_x64_en-US.msi", "E_1.0.0_x64-setup.exe", "E_1.0.0_aarch64.app.tar.gz", "E_1.0.0_x64.app.tar.gz"]
FOR = {"linux-x86_64": 0, "linux-x86_64-appimage": 0, "linux-x86_64-deb": 1, "windows-x86_64": 2, "windows-x86_64-msi": 2,
       "windows-x86_64-nsis": 3, "darwin-aarch64": 4, "darwin-aarch64-app": 4, "darwin-x86_64": 5, "darwin-x86_64-app": 5}


class Signature(unittest.TestCase):
    def test_rfc8032_vector_1(self):
        pk = bytes.fromhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
        sig = bytes.fromhex("e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b")
        self.assertTrue(verify.ed25519_ok(pk, b"", sig))
        self.assertFalse(verify.ed25519_ok(pk, b"x", sig))

    def test_a_package_signed_by_the_key_passes(self):
        self.assertEqual(verify.check_signature(PUB, SIG, (FIX / "pkg.bin").read_bytes()), None)

    def test_a_changed_package_fails(self):
        self.assertIn("does not match", verify.check_signature(PUB, SIG, b"edgemate updater fixture!\n"))

    def test_another_key_fails(self):
        self.assertIn("another key", verify.check_signature(PUB, OTHER, (FIX / "pkg.bin").read_bytes()))

    def test_an_empty_signature_fails(self):
        self.assertIn("empty", verify.check_signature(PUB, "", b""))


class Manifest(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp())
        self.assets = self.dir / "assets"
        self.assets.mkdir()
        # The names a release has (tauri-action puts version and processor into the macOS ones).
        self.list = []
        for i, name in enumerate(NAMES):
            shutil.copy(FIX / "pkg.bin", self.assets / name)
            self.list.append({"id": i, "name": name, "url": API + str(i), "browser_download_url": WEB + name})

    def tearDown(self):
        shutil.rmtree(self.dir)

    def manifest(self, keys, sig=SIG, url=None):
        return {"version": "1.0.0", "platforms": {k: {"signature": sig, "url": url or API + str(FOR[k])} for k in keys}}

    def test_every_required_platform_signed_by_the_key_passes(self):
        m = self.manifest(verify.REQUIRED)
        self.assertEqual(verify.problems(m, self.list, self.assets, PUB, "E", "1.0.0"), [])

    def test_a_missing_deb_entry_is_named(self):
        m = self.manifest([k for k in verify.REQUIRED if k != "linux-x86_64-deb"])
        self.assertEqual(verify.problems(m, self.list, self.assets, PUB, "E", "1.0.0"), ["linux-x86_64-deb: missing"])

    def test_a_url_that_is_no_asset_of_the_release_is_named(self):
        m = self.manifest(verify.REQUIRED, url="https://example.com/pkg.bin")
        self.assertTrue(all("not an asset of this release" in p for p in verify.problems(m, self.list, self.assets, PUB, "E", "1.0.0")))

    def test_a_signature_from_another_key_is_named(self):
        m = self.manifest(verify.REQUIRED, sig=OTHER)
        probs = verify.problems(m, self.list, self.assets, PUB, "E", "1.0.0")
        self.assertEqual(len(probs), len(verify.REQUIRED))
        self.assertIn("another key", probs[0])

    def test_the_browser_download_url_also_names_the_asset(self):
        m = self.manifest(verify.REQUIRED)
        for k, e in m["platforms"].items():
            e["url"] = WEB + NAMES[FOR[k]]
        self.assertEqual(verify.problems(m, self.list, self.assets, PUB, "E", "1.0.0"), [])

    def test_a_signed_package_of_another_kind_or_processor_is_named(self):
        m = self.manifest(verify.REQUIRED)
        m["platforms"]["darwin-aarch64"]["url"] = API + str(FOR["darwin-x86_64"])
        m["platforms"]["linux-x86_64-deb"]["url"] = API + str(FOR["linux-x86_64"])
        probs = verify.problems(m, self.list, self.assets, PUB, "E", "1.0.0")
        self.assertEqual(sorted(p.split(":")[0] for p in probs), ["darwin-aarch64", "linux-x86_64-deb"])

    def test_a_signed_package_of_an_older_release_or_processor_is_named(self):
        for name in ("E_0.9.0_amd64.deb", "E_1.0.0_arm64.deb"):
            shutil.copy(FIX / "pkg.bin", self.assets / name)
            m = self.manifest(verify.REQUIRED)
            m["platforms"]["linux-x86_64-deb"]["url"] = WEB + name
            extra = self.list + [{"name": name, "browser_download_url": WEB + name}]
            self.assertEqual(verify.problems(m, extra, self.assets, PUB, "E", "1.0.0"), [f"linux-x86_64-deb: {name} instead of E_1.0.0_amd64.deb"])

    def test_another_version_is_named(self):
        m = self.manifest(verify.REQUIRED)
        self.assertEqual(verify.problems(m, self.list, self.assets, PUB, "E", "1.0.0"), [])
        self.assertIn("1.0.0 instead of 2.0.0", verify.problems(m, self.list, self.assets, PUB, "E", "2.0.0")[0])

    def test_the_public_key_is_read_from_tauri_conf(self):
        conf = self.dir / "tauri.conf.json"
        conf.write_text(json.dumps({"plugins": {"updater": {"pubkey": PUB}}}))
        self.assertEqual(verify.pubkey_from(conf), PUB)
        self.assertTrue(base64.b64decode(PUB))


if __name__ == "__main__":
    unittest.main()
