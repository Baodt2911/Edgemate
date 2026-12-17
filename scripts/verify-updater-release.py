"""Check a draft release before it is published: latest.json must name every installer the
app updates in place, each entry must point to an asset of this release, and each signature
must verify against the public key the app carries (src-tauri/tauri.conf.json). A release
signed with another key, or with a placeholder key left in the config, is never published.

Usage: verify-updater-release.py <latest.json> <assets.json> <assets dir> <tauri.conf.json>
(assets.json: the release's asset list from the GitHub API, with id, name, url,
browser_download_url). Standard library only: the Ed25519 check below follows RFC 8032.
"""
import base64
import hashlib
import json
import sys
from pathlib import Path

# The generic keys the updater falls back to, and the per-installer keys it tries first
# (tauri-plugin-updater 2.10+). `.deb` updates in place (DEB_IN_APP in src-tauri/src/updater.rs).
REQUIRED = [
    "linux-x86_64", "linux-x86_64-appimage", "linux-x86_64-deb",
    "windows-x86_64", "windows-x86_64-msi", "windows-x86_64-nsis",
    "darwin-aarch64", "darwin-aarch64-app", "darwin-x86_64", "darwin-x86_64-app",
]

# --- Ed25519 verification (RFC 8032, section 6) ---
P = 2**255 - 19
L = 2**252 + 27742317777372353535851937790883648493
D = -121665 * pow(121666, P - 2, P) % P
I = pow(2, (P - 1) // 4, P)


def _add(a, b):
    x1, y1, z1, t1 = a
    x2, y2, z2, t2 = b
    A, B = (y1 - x1) * (y2 - x2) % P, (y1 + x1) * (y2 + x2) % P
    C, Dd = t1 * 2 * D * t2 % P, z1 * 2 * z2 % P
    E, F, G, H = B - A, Dd - C, Dd + C, B + A
    return (E * F % P, G * H % P, F * G % P, E * H % P)


def _mul(s, pt):
    q = (0, 1, 1, 0)
    while s > 0:
        if s & 1:
            q = _add(q, pt)
        pt = _add(pt, pt)
        s >>= 1
    return q


def _eq(a, b):
    return (a[0] * b[2] - b[0] * a[2]) % P == 0 and (a[1] * b[2] - b[1] * a[2]) % P == 0


def _decode(s):
    if len(s) != 32:
        return None
    y = int.from_bytes(s, "little")
    sign = y >> 255
    y &= (1 << 255) - 1
    if y >= P:
        return None
    x2 = (y * y - 1) * pow(D * y * y + 1, P - 2, P) % P
    if x2 == 0:
        if sign:
            return None
        x = 0
    else:
        x = pow(x2, (P + 3) // 8, P)
        if (x * x - x2) % P != 0:
            x = x * I % P
        if (x * x - x2) % P != 0:
            return None
        if (x & 1) != sign:
            x = P - x
    return (x, y, 1, x * y % P)


_GY = 4 * pow(5, P - 2, P) % P
B_POINT = _decode(_GY.to_bytes(32, "little"))


def ed25519_ok(public, msg, sig):
    if len(public) != 32 or len(sig) != 64:
        return False
    A, R = _decode(public), _decode(sig[:32])
    s = int.from_bytes(sig[32:], "little")
    if A is None or R is None or s >= L:
        return False
    h = int.from_bytes(hashlib.sha512(sig[:32] + public + msg).digest(), "little") % L
    return _eq(_mul(s, B_POINT), _add(R, _mul(h, A)))


# --- minisign, as Tauri writes it (base64 of the minisign text files) ---
def _lines(b64):
    return [l for l in base64.b64decode(b64).decode().splitlines() if l.strip()]


def check_signature(pubkey_b64, sig_b64, data):
    """None when `data` carries a valid signature by the key, else what is wrong."""
    if not sig_b64.strip():
        return "empty signature"
    try:
        pk = base64.b64decode(_lines(pubkey_b64)[1])
        lines = _lines(sig_b64)
        sig = base64.b64decode(lines[1])
        trusted = lines[2]
        global_sig = base64.b64decode(lines[3])
    except Exception as e:  # noqa: BLE001 - any malformed input is one answer
        return f"unreadable signature or key ({e})"
    if len(pk) != 42 or pk[:2] != b"Ed" or len(sig) != 74:
        return "unexpected key or signature format"
    if sig[2:10] != pk[2:10]:
        return "signed with another key"
    alg, key = sig[:2], pk[10:]
    msg = hashlib.blake2b(data, digest_size=64).digest() if alg == b"ED" else data if alg == b"Ed" else None
    if msg is None or not ed25519_ok(key, msg, sig[10:]):
        return "signature does not match the package"
    if not trusted.startswith("trusted comment: ") or not ed25519_ok(key, sig[10:] + trusted[len("trusted comment: "):].encode(), global_sig):
        return "trusted comment does not match"
    return None


def pubkey_from(conf_path):
    return json.loads(Path(conf_path).read_text())["plugins"]["updater"]["pubkey"]


# The package each entry must point to, named as Tauri and the release action name it. A correctly
# signed package of another kind, processor or version is still the wrong one.
def expected_names(key, product, version):
    msi, nsis = "x64_en-US.msi", "x64-setup.exe"
    tails = {
        "linux-x86_64": ["amd64.AppImage"], "linux-x86_64-appimage": ["amd64.AppImage"], "linux-x86_64-deb": ["amd64.deb"],
        "windows-x86_64": [msi, nsis], "windows-x86_64-msi": [msi], "windows-x86_64-nsis": [nsis],
        "darwin-aarch64": ["aarch64.app.tar.gz"], "darwin-aarch64-app": ["aarch64.app.tar.gz"],
        "darwin-x86_64": ["x64.app.tar.gz"], "darwin-x86_64-app": ["x64.app.tar.gz"],
    }[key]
    return [f"{product}_{version}_{t}" for t in tails]


def problems(manifest, assets, assets_dir, pubkey, product, version):
    by_url = {}
    for a in assets:
        for k in ("url", "browser_download_url"):
            if a.get(k):
                by_url[a[k]] = a["name"]
    out = []
    if manifest.get("version") != version:
        out.append(f"version: {manifest.get('version')} instead of {version}")
    platforms = manifest.get("platforms") or {}
    for key in REQUIRED:
        entry = platforms.get(key)
        if not entry:
            out.append(f"{key}: missing")
            continue
        name = by_url.get(entry.get("url", ""))
        if not name:
            out.append(f"{key}: {entry.get('url')} is not an asset of this release")
            continue
        want = expected_names(key, product, version)
        if name not in want:
            out.append(f"{key}: {name} instead of {' or '.join(want)}")
            continue
        path = Path(assets_dir) / name
        if not path.is_file():
            out.append(f"{key}: {name} was not downloaded")
            continue
        bad = check_signature(pubkey, entry.get("signature", ""), path.read_bytes())
        if bad:
            out.append(f"{key}: {name}: {bad}")
    return out


def main(argv):
    if len(argv) != 5:
        print(__doc__)
        return 2
    manifest = json.loads(Path(argv[1]).read_text())
    assets = json.loads(Path(argv[2]).read_text())
    conf = json.loads(Path(argv[4]).read_text())
    found = problems(manifest, assets, argv[3], pubkey_from(argv[4]), conf["productName"], conf["version"])
    for p in found:
        print("latest.json:", p)
    if not found:
        print(f"latest.json: {len(REQUIRED)} entries signed by the app's key")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
