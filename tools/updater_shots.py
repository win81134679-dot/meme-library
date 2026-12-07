r"""更新機制的桌面實測與截圖：本機假伺服器發一份用「正式發佈金鑰」簽的 update.json，
meme-gui 用編進程式的公鑰驗簽、比版本、下載、核對，再拍設定頁「關於」。

全部走 meme-gui 自己的離屏 --screenshot／--offscreen：不截螢幕、不動滑鼠鍵盤、不碰使用者的庫與「下載」資料夾
（MEME_UPDATE_URL 指到假伺服器、MEME_UPDATE_DIR 指到 out\updater\）。「安裝」那一步在離屏時只印 update_launch，
下載回來的假安裝檔（亂數位元組）從頭到尾不會被執行。

    <office venv>\python.exe tools\updater_shots.py [--target <cargo target 資料夾>]

要先編好 debug 版 meme.exe 與 meme-gui.exe（這個分支）。私鑰從主 repo 的 signing\update-signing.pem 讀。
輸出在 out\updater\：about-<latest|available|ready|badsig|mismatch>-<light|dark>.png、checks.txt（PASS／FAIL 與證據）。
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import shutil
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "out" / "updater"
DEMO = OUT / "demo"
PY = sys.executable
SIZE = "1180x1080"
results: list[str] = []
ROUTES: dict[str, bytes] = {}


class Handler(BaseHTTPRequestHandler):
    def do_GET(self) -> None:
        body = ROUTES.get(self.path)
        self.send_response(200 if body is not None else 404)
        self.send_header("Content-Length", str(len(body or b"")))
        self.end_headers()
        if body:
            self.wfile.write(body)

    def log_message(self, *args: object) -> None:
        pass


def main_repo() -> Path:
    common = subprocess.run(
        ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], capture_output=True, cwd=ROOT, check=True
    ).stdout.decode().strip()
    return Path(common).parent


def check(name: str, ok: bool, evidence: str) -> None:
    line = f"{'PASS' if ok else 'FAIL'} {name}: {evidence}"
    print(line)
    results.append(line)


def run(exe: Path, *args: str, env: dict[str, str] | None = None, timeout: int = 180) -> str:
    proc = subprocess.run([str(exe), *args], capture_output=True, timeout=timeout, cwd=ROOT, env=env)
    out = proc.stdout.decode("utf-8", "replace")
    if proc.returncode != 0:
        raise RuntimeError(f"{exe.name} {' '.join(args)} 結束碼 {proc.returncode}\n{out}\n{proc.stderr.decode('utf-8', 'replace')}")
    return out


def manifest(version: str, asset_name: str, url: str, body: bytes, notes: str) -> bytes:
    data = {
        "format": 1,
        "version": version,
        "published": "2026-12-07",
        "notes": notes,
        "min_version": None,
        "windows": {"name": asset_name, "url": url, "size": len(body), "sha256": hashlib.sha256(body).hexdigest()},
        "android": None,
    }
    return (json.dumps(data, ensure_ascii=False, indent=2) + "\n").encode("utf-8")


def sign(key: ec.EllipticCurvePrivateKey, data: bytes) -> bytes:
    return base64.b64encode(key.sign(data, ec.ECDSA(hashes.SHA256()))) + b"\n"


def files(d: Path) -> list[str]:
    return sorted(p.name for p in d.iterdir()) if d.exists() else []


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", type=Path, default=main_repo() / "desktop" / "target")
    args = ap.parse_args()
    meme = args.target / "debug" / "meme.exe"
    gui = args.target / "debug" / "meme-gui.exe"
    # 共用 target 的 debug\meme-gui.exe 會被別的 worktree 蓋掉：沒有這個分支的字就先擋下來
    if b"update_launch path=" not in gui.read_bytes():
        print(f"{gui} 不是這個分支編的（沒有 update_launch），先 cargo build -p meme-gui")
        return 2
    OUT.mkdir(parents=True, exist_ok=True)
    key_path = main_repo() / "signing" / "update-signing.pem"
    release_key = serialization.load_pem_private_key(key_path.read_bytes(), None)
    stranger = ec.generate_private_key(ec.SECP256R1())

    if not (DEMO / "library.sqlite").exists():
        src = OUT / "demo-src"
        subprocess.run([PY, str(ROOT / "tools" / "make_demo_library.py"), "--count", "12", "--out", str(src), "--seed", "3"], check=True)
        run(meme, "add", "--library", str(DEMO), str(src), timeout=600)

    current = (ROOT / "VERSION").read_text(encoding="ascii").strip()
    major, minor, _ = (int(x) for x in current.split("."))
    newer = f"{major}.{minor + 1}.0"
    name = f"meme-library-setup-{newer}.exe"
    installer = os.urandom(3 * 1024 * 1024 + 17)
    notes = "複製 GIF 到 Discord 會動了。\n快速面板的搜尋快一倍。"

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_address[1]}"
    ROUTES[f"/files/{name}"] = installer

    def publish(case: str, version: str, key: ec.EllipticCurvePrivateKey, body_for_digest: bytes) -> None:
        m = manifest(version, name, f"{base}/files/{name}", body_for_digest, notes)
        ROUTES[f"/{case}/update.json"] = m
        ROUTES[f"/{case}/update.json.sig"] = sign(key, m)

    publish("latest", current, release_key, installer)
    publish("available", newer, release_key, installer)
    publish("badsig", newer, stranger, installer)
    # 一樣大、最後一個位元組不同：清單簽章正確，但伺服器上的檔被換過
    publish("mismatch", newer, release_key, installer[:-1] + bytes([installer[-1] ^ 0xFF]))

    def env(case: str) -> dict[str, str]:
        e = dict(os.environ)
        e.pop("SSLKEYLOGFILE", None)
        e["MEME_UPDATE_URL"] = f"{base}/{case}/update.json"
        e["MEME_UPDATE_DIR"] = str(OUT / f"dl-{case}")
        shutil.rmtree(OUT / f"dl-{case}", ignore_errors=True)
        return e

    def shot(case: str, theme: str, *actions: str) -> str:
        path = OUT / f"about-{case}-{theme}.png"
        dos = [x for a in actions for x in ("--do", a)]
        return run(gui, "--screenshot", str(path), "--library", str(DEMO), "--page", "settings", "--theme", theme,
                   "--size", SIZE, "--demo", *dos, env=env(case))

    for theme in ("light", "dark"):
        shot("latest", theme, "check-update", "wait=2500")
        shot("available", theme, "check-update", "wait=2500")
        shot("badsig", theme, "check-update", "wait=2500")
    for theme in ("light", "dark"):
        shot("available", theme, "check-update", "wait=2500", "update-download", "wait=5000")
        (OUT / f"about-available-{theme}.png").replace(OUT / f"about-ready-{theme}.png")
        got = OUT / "dl-available" / name
        check(f"ready-{theme} 下載落地且等於伺服器上的檔", got.is_file() and got.read_bytes() == installer,
              f"{files(OUT / 'dl-available')}")
        shot("available", theme, "check-update", "wait=2500")
    for theme in ("light", "dark"):
        shot("mismatch", theme, "check-update", "wait=2500", "update-download", "wait=5000")
        check(f"mismatch-{theme} SHA-256 不符時什麼都不留", files(OUT / "dl-mismatch") == [], f"{files(OUT / 'dl-mismatch')}")

    e = env("available")
    out = run(gui, "--offscreen", "--library", str(DEMO), "--page", "settings", "--do", "check-update", "--do", "wait=2500",
              "--do", "update-download", "--do", "wait=5000", "--do", "update-install", "--do", "wait=1000", env=e)
    launched = [line for line in out.splitlines() if line.startswith("update_launch path=")]
    want = str(OUT / "dl-available" / name)
    check("install 交給 launcher 的是核對過的下載檔（離屏只印、不執行）", launched == [f"update_launch path={want}"], repr(launched))

    server.shutdown()
    for p in sorted(OUT.glob("about-*.png")):
        check(f"截圖 {p.name}", p.stat().st_size > 10_000, f"{p.stat().st_size} bytes")
    failed = [r for r in results if r.startswith("FAIL")]
    results.append(f"總結：{len(results) - len(failed)} PASS、{len(failed)} FAIL")
    (OUT / "checks.txt").write_text("\n".join(results) + "\n", encoding="utf-8")
    print(results[-1])
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
