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
        shutil.copy(FIX / "pkg.bin", self.assets / "pkg.bin")
        self.list = [{"id": 7, "name": "pkg.bin", "url": "https://api.github.com/repos/o/r/releases/assets/7",
                      "browser_download_url": "https://github.com/o/r/releases/download/v1/pkg.bin"}]

    def tearDown(self):
        shutil.rmtree(self.dir)

    def manifest(self, keys, sig=SIG, url="https://api.github.com/repos/o/r/releases/assets/7"):
        return {"version": "1.0.0", "platforms": {k: {"signature": sig, "url": url} for k in keys}}

    def test_every_required_platform_signed_by_the_key_passes(self):
        m = self.manifest(verify.REQUIRED)
        self.assertEqual(verify.problems(m, self.list, self.assets, PUB), [])

    def test_a_missing_deb_entry_is_named(self):
        m = self.manifest([k for k in verify.REQUIRED if k != "linux-x86_64-deb"])
        self.assertEqual(verify.problems(m, self.list, self.assets, PUB), ["linux-x86_64-deb: missing"])

    def test_a_url_that_is_no_asset_of_the_release_is_named(self):
        m = self.manifest(verify.REQUIRED, url="https://example.com/pkg.bin")
        self.assertTrue(all("not an asset of this release" in p for p in verify.problems(m, self.list, self.assets, PUB)))

    def test_a_signature_from_another_key_is_named(self):
        m = self.manifest(verify.REQUIRED, sig=OTHER)
        probs = verify.problems(m, self.list, self.assets, PUB)
        self.assertEqual(len(probs), len(verify.REQUIRED))
        self.assertIn("another key", probs[0])

    def test_the_browser_download_url_also_names_the_asset(self):
        m = self.manifest(verify.REQUIRED, url="https://github.com/o/r/releases/download/v1/pkg.bin")
        self.assertEqual(verify.problems(m, self.list, self.assets, PUB), [])

    def test_the_public_key_is_read_from_tauri_conf(self):
        conf = self.dir / "tauri.conf.json"
        conf.write_text(json.dumps({"plugins": {"updater": {"pubkey": PUB}}}))
        self.assertEqual(verify.pubkey_from(conf), PUB)
        self.assertTrue(base64.b64decode(PUB))


if __name__ == "__main__":
    unittest.main()
