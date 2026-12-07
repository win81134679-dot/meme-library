r"""發一版：編安裝檔與 APK → 產 update.json 並用發佈金鑰簽 → 驗簽 → gh release create。流程與出事怎麼辦在 docs\更新機制.md。

    <office venv>\python.exe tools\publish_release.py --notes "這版改了什麼" [--bump patch|minor|major|x.y.z]
        [--min-version x.y.z] [--skip-build] [--cargo-arg <給 cargo 的參數> ...] [--dry-run]

--dry-run：編、產清單、簽、驗都照做，印出會執行的 gh 指令就停，不建 repo、不建 Release、不推任何東西。
  不能和 --bump 一起用（乾跑不改版本號；要先改就單獨跑 tools\bump_version.py）。
--skip-build：不重編，直接用 out\installer\ 裡這個版本的安裝檔與 APK。

dist\ 只放正式版：上傳的檔先放 out\release-v<版本>\，gh release create 成功後才整個搬到 dist\v<版本>\。
乾跑與失敗的發佈不會在 dist\ 留下任何東西。

私鑰 signing\update-signing.pem 與 APK 金鑰 signing\meme-release.jks 都在主 repo 的 signing\（不進版本庫）；
在 worktree 跑時從主 repo 找。發佈前核對：私鑰算出的公鑰要等於桌面 update.rs 與 Android Update.kt 裡編進去的那串。
"""
from __future__ import annotations

import argparse
import base64
import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec

ROOT = Path(__file__).resolve().parents[1]
REPO = "win81134679-dot/meme-library"
RUST_KEY_FILE = ROOT / "desktop" / "crates" / "meme-core" / "src" / "update.rs"
KOTLIN_KEY_FILE = ROOT / "android" / "app" / "src" / "main" / "java" / "app" / "memelib" / "update" / "Update.kt"
TRIPLE = "x86_64-pc-windows-msvc"


def main_repo() -> Path:
    common = subprocess.run(
        ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"], capture_output=True, cwd=ROOT, check=True
    ).stdout.decode().strip()
    return Path(common).parent


def signing_dir() -> Path:
    for d in (ROOT / "signing", main_repo() / "signing"):
        if (d / "update-signing.pem").is_file():
            return d
    sys.exit("找不到 signing\\update-signing.pem（主 repo 的 signing\\，靠每週備份與離線拷貝；遺失就不能再發更新，見 docs\\更新機制.md）")


def embedded_key(path: Path, pattern: str) -> str:
    m = re.search(pattern, path.read_text(encoding="utf-8"))
    if not m:
        sys.exit(f"{path.relative_to(ROOT)} 裡找不到公鑰常數")
    return m.group(1)


def spki_b64(public_key: ec.EllipticCurvePublicKey) -> str:
    der = public_key.public_bytes(serialization.Encoding.DER, serialization.PublicFormat.SubjectPublicKeyInfo)
    return base64.b64encode(der).decode()


def asset(path: Path, name: str, version: str) -> dict:
    data = path.read_bytes()
    return {
        "name": name,
        "url": f"https://github.com/{REPO}/releases/download/v{version}/{name}",
        "size": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
    }


def run(cmd: list[str], **kw) -> None:
    print("＞", " ".join(cmd), flush=True)
    subprocess.run(cmd, check=True, cwd=ROOT, **kw)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--notes", help="發佈說明（設定頁「關於」會顯示）；正式發佈必填")
    ap.add_argument("--bump", help="先改版本：patch、minor、major 或 x.y.z")
    ap.add_argument("--min-version", help="比這版舊的不能直接更新，只能重裝（改了資料形狀才需要）")
    ap.add_argument("--skip-build", action="store_true")
    ap.add_argument("--cargo-arg", action="append", default=[], help="原樣傳給 build-installer.ps1 -ExtraCargoArgs")
    ap.add_argument("--dry-run", action="store_true")
    args = ap.parse_args()

    if args.bump and args.dry_run:
        sys.exit("--dry-run 不改版本號；要先改就單獨跑 tools\\bump_version.py")
    if not args.dry_run and not args.notes:
        sys.exit("正式發佈要 --notes（使用者在「關於」看到的說明）")
    if args.bump:
        run([sys.executable, str(ROOT / "tools" / "bump_version.py"), args.bump])
    run([sys.executable, str(ROOT / "tools" / "bump_version.py"), "--check"])
    version = (ROOT / "VERSION").read_text(encoding="ascii").strip()
    notes = args.notes or f"梗圖庫 v{version}（乾跑）"
    if args.min_version and not re.fullmatch(r"\d+\.\d+\.\d+", args.min_version):
        sys.exit("--min-version 要是 x.y.z")

    sign_dir = signing_dir()
    private = serialization.load_pem_private_key((sign_dir / "update-signing.pem").read_bytes(), None)
    assert isinstance(private, ec.EllipticCurvePrivateKey) and isinstance(private.curve, ec.SECP256R1)
    derived = spki_b64(private.public_key())
    rust_key = embedded_key(RUST_KEY_FILE, r'pub const PUBLIC_KEY: &str = "([^"]+)"')
    kotlin_key = embedded_key(KOTLIN_KEY_FILE, r'const val RELEASE_KEY = "([^"]+)"')
    if not (derived == rust_key == kotlin_key):
        sys.exit(f"公鑰不一致：私鑰 {derived}\n  update.rs {rust_key}\n  Update.kt {kotlin_key}\n不要換金鑰，見 docs\\更新機制.md")
    print("公鑰一致：signing\\update-signing.pem ＝ update.rs ＝ Update.kt", flush=True)
    # gradle 與 build-installer.ps1 只看這份程式碼旁邊的 signing\（worktree 裡沒有），不是上面找到私鑰的那個
    if not (ROOT / "signing" / "signing.properties").is_file():
        msg = f"{ROOT / 'signing'} 沒有 signing.properties：APK 會用 debug 金鑰簽，裝不上已安裝的 release 版（正式發佈要在主 repo 跑）"
        if not args.dry_run:
            sys.exit(msg)
        print("警告：" + msg, flush=True)

    build = ROOT / "out" / "installer"
    setup = build / f"梗圖庫-Setup-v{version}.exe"
    apk = build / f"梗圖庫-v{version}.apk"
    shipped = ROOT / "dist" / f"v{version}"
    if shipped.exists() and not args.dry_run:
        sys.exit(f"{shipped} 已經有了：v{version} 發佈過，要發新版請帶 --bump patch")
    if not args.skip_build:
        ps = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(ROOT / "tools" / "build-installer.ps1"), "-Apk"]
        if args.cargo_arg:
            ps += ["-ExtraCargoArgs", ",".join(args.cargo_arg)]
        run(ps)
    for p in (setup, apk):
        if not p.is_file():
            sys.exit(f"沒有 {p}（先不帶 --skip-build 跑一次）")

    # GitHub 會把資產檔名裡的非 ASCII 字換掉，網址就對不上；上傳的副本一律用英文檔名
    out = ROOT / "out" / f"release-v{version}"
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    names = {"windows": f"meme-library-setup-{version}.exe", "android": f"meme-library-{version}.apk"}
    shutil.copyfile(setup, out / names["windows"])
    shutil.copyfile(apk, out / names["android"])
    manifest = {
        "format": 1,
        "version": version,
        "published": datetime.date.today().isoformat(),
        "notes": notes,
        "min_version": args.min_version,
        "windows": asset(out / names["windows"], names["windows"], version),
        "android": asset(out / names["android"], names["android"], version),
    }
    manifest_bytes = (json.dumps(manifest, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    signature = base64.b64encode(private.sign(manifest_bytes, ec.ECDSA(hashes.SHA256()))) + b"\n"
    (out / "update.json").write_bytes(manifest_bytes)
    (out / "update.json.sig").write_bytes(signature)

    public_from_source = serialization.load_der_public_key(base64.b64decode(rust_key))
    try:
        public_from_source.verify(base64.b64decode(signature), (out / "update.json").read_bytes(), ec.ECDSA(hashes.SHA256()))
    except InvalidSignature:
        sys.exit("剛簽好的 update.json 用程式裡的公鑰驗不過")
    print("Python 驗簽：通過（用 update.rs 裡的公鑰）")
    target = Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "desktop" / "target")
    meme = target / TRIPLE / "release" / "meme.exe"
    if meme.is_file():
        run([str(meme), "verify-update", str(out / "update.json"), str(out / "update.json.sig")])
    else:
        print(f"（沒有 {meme}，略過用桌面程式驗簽）")

    gh = [
        "gh", "release", "create", f"v{version}",
        str(out / names["windows"]), str(out / names["android"]), str(out / "update.json"), str(out / "update.json.sig"),
        "--repo", REPO, "--title", f"v{version}", "--notes", notes, "--latest",
    ]
    if args.dry_run:
        print("乾跑：不執行。正式發佈會跑：")
        print(subprocess.list2cmdline(gh))
        return 0
    run(gh)
    shipped.parent.mkdir(exist_ok=True)
    shutil.move(str(out), str(shipped))
    print(f"正式版放在 {shipped}")
    print(f"已發佈 v{version}：https://github.com/{REPO}/releases/tag/v{version}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
