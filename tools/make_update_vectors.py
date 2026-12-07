r"""產 docs\update-vectors.json（不放 docs\vectors\：那裡每個檔都被當成同步向量讀）：更新清單簽章的測試向量，Rust（meme-core update）與 Kotlin（UpdateTest）共用。

用的是固定的「測試金鑰」，不是發佈金鑰（signing\update-signing.pem）。簽章用 RFC 6979 決定性 ECDSA，重跑結果一樣。
high-S 那份是同一個簽章把 s 換成 n−s：OpenSSL 簽出來的 s 有一半是大的，兩種都必須驗得過。

    <office venv>\python.exe tools\make_update_vectors.py
"""
from __future__ import annotations

import base64
import hashlib
import json
from pathlib import Path

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.asymmetric.utils import decode_dss_signature, encode_dss_signature

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "docs" / "update-vectors.json"
N = 0xFFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551


def key(label: str) -> ec.EllipticCurvePrivateKey:
    scalar = int.from_bytes(hashlib.sha256(label.encode()).digest(), "big") % N
    return ec.derive_private_key(scalar, ec.SECP256R1())


def spki(k: ec.EllipticCurvePrivateKey) -> str:
    der = k.public_key().public_bytes(serialization.Encoding.DER, serialization.PublicFormat.SubjectPublicKeyInfo)
    return base64.b64encode(der).decode()


def sign(k: ec.EllipticCurvePrivateKey, data: bytes) -> bytes:
    return k.sign(data, ec.ECDSA(hashes.SHA256(), deterministic_signing=True))


def b64(data: bytes) -> str:
    return base64.b64encode(data).decode()


def manifest(version: str) -> bytes:
    body = {
        "format": 1,
        "version": version,
        "published": "2026-12-07",
        "notes": "測試用的發佈說明：修正複製 GIF。\n第二行。",
        "min_version": "0.1.0",
        "windows": {
            "name": f"meme-library-setup-{version}.exe",
            "url": f"https://github.com/win81134679-dot/meme-library/releases/download/v{version}/meme-library-setup-{version}.exe",
            "size": 11,
            "sha256": hashlib.sha256(b"hello world").hexdigest(),
        },
        "android": {
            "name": f"meme-library-{version}.apk",
            "url": f"https://github.com/win81134679-dot/meme-library/releases/download/v{version}/meme-library-{version}.apk",
            "size": 3,
            "sha256": hashlib.sha256(b"apk").hexdigest(),
        },
    }
    return (json.dumps(body, ensure_ascii=False, indent=2) + "\n").encode("utf-8")


def main() -> None:
    test_key = key("meme-library update test key")
    other_key = key("meme-library some other key")
    data = manifest("0.2.0")
    sig = sign(test_key, data)
    r, s = decode_dss_signature(sig)
    low, high = (s, N - s) if s <= N // 2 else (N - s, s)
    tampered = data.replace(b'"version": "0.2.0"', b'"version": "9.9.9"')
    assert tampered != data
    vectors = {
        "comment": "tools/make_update_vectors.py 產生；測試金鑰，不是發佈金鑰。manifest 是確切位元組的 base64，簽章是 DER 的 base64。",
        "public_key": spki(test_key),
        "manifest": b64(data),
        "signature_low_s": b64(encode_dss_signature(r, low)),
        "signature_high_s": b64(encode_dss_signature(r, high)),
        "tampered_manifest": b64(tampered),
        "signature_other_key": b64(sign(other_key, data)),
        "expect": {
            "version": "0.2.0",
            "min_version": "0.1.0",
            "windows_name": "meme-library-setup-0.2.0.exe",
            "windows_size": 11,
            "windows_sha256": hashlib.sha256(b"hello world").hexdigest(),
            "android_name": "meme-library-0.2.0.apk",
            "android_sha256": hashlib.sha256(b"apk").hexdigest(),
        },
    }
    OUT.write_bytes((json.dumps(vectors, ensure_ascii=False, indent=2) + "\n").encode("utf-8"))
    print("寫入", OUT.relative_to(ROOT))


if __name__ == "__main__":
    main()
