r"""改版本號。正本是 repo 根目錄的 VERSION（一行 x.y.z）：

- Android（android\app\build.gradle.kts）建置時直接讀它，versionCode 由它算（version_code()）。
- 桌面的 Cargo.toml 必須寫字面值，所以這支一起改 desktop\Cargo.toml 與 Cargo.lock；
  兩邊不同時 build.rs 會讓 cargo 編不過（desktop\build\windows_resource.rs）。

    python tools\bump_version.py patch|minor|major|<x.y.z>
    python tools\bump_version.py --check      # 只檢查 VERSION 與 Cargo.toml 一致，印版本與 versionCode
"""
from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
VERSION = ROOT / "VERSION"
CARGO_TOML = ROOT / "desktop" / "Cargo.toml"
CARGO_LOCK = ROOT / "desktop" / "Cargo.lock"
WORKSPACE_CRATES = ("meme-core", "meme-cli", "meme-gui", "meme-server")
PATTERN = re.compile(r"^(\d+)\.(\d+)\.(\d+)$")


def parse(text: str) -> tuple[int, int, int]:
    m = PATTERN.match(text.strip())
    if not m:
        raise ValueError(f"版本要是 x.y.z：{text!r}")
    major, minor, patch = (int(g) for g in m.groups())
    if minor >= 1000 or patch >= 1000:
        raise ValueError("minor、patch 要小於 1000（versionCode 每段留三位數）")
    return major, minor, patch


def version_code(v: tuple[int, int, int]) -> int:
    """Android versionCode：0.1.10 → 1010。跟 build.gradle.kts 同一條公式，必須只增不減。"""
    return v[0] * 1_000_000 + v[1] * 1_000 + v[2]


def text(v: tuple[int, int, int]) -> str:
    return ".".join(map(str, v))


def read_version() -> tuple[int, int, int]:
    return parse(VERSION.read_text(encoding="utf-8"))


def cargo_version() -> str:
    section = CARGO_TOML.read_text(encoding="utf-8").split("[workspace.package]", 1)[1]
    m = re.search(r'^version\s*=\s*"([^"]+)"', section, re.M)
    if not m:
        raise ValueError("desktop\\Cargo.toml 的 [workspace.package] 沒有 version")
    return m.group(1)


def replace_bytes(path: Path, pattern: bytes, repl: bytes, expected: int) -> None:
    """位元組層級替換，保留原本的行尾。"""
    data = path.read_bytes()
    new, n = re.subn(pattern, repl, data, flags=re.M)
    if n != expected:
        raise ValueError(f"{path.name}：預期改 {expected} 處，實際 {n} 處")
    path.write_bytes(new)


def apply(new: tuple[int, int, int]) -> None:
    old = cargo_version().encode()
    nv = text(new).encode()
    head, tail = CARGO_TOML.read_bytes().split(b"[workspace.package]", 1)
    tail2, n = re.subn(rb'^(version\s*=\s*")' + re.escape(old) + rb'"', rb"\g<1>" + nv + b'"', tail, count=1, flags=re.M)
    if n != 1:
        raise ValueError("改不到 desktop\\Cargo.toml 的 version")
    CARGO_TOML.write_bytes(head + b"[workspace.package]" + tail2)
    for crate in WORKSPACE_CRATES:
        replace_bytes(
            CARGO_LOCK,
            rb'(^name = "' + crate.encode() + rb'"\r?\nversion = ")' + re.escape(old) + rb'"',
            rb"\g<1>" + nv + b'"',
            1,
        )
    VERSION.write_bytes(nv + b"\n")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("to", nargs="?", help="patch、minor、major，或直接給 x.y.z")
    ap.add_argument("--check", action="store_true")
    args = ap.parse_args()
    current = read_version()
    if args.check or not args.to:
        cargo = cargo_version()
        ok = cargo == text(current)
        print(f"VERSION {text(current)}（Android versionCode {version_code(current)}）；desktop\\Cargo.toml {cargo}")
        if not ok:
            print("不一致：用 bump_version.py 改，不要手改其中一邊")
        return 0 if ok else 1
    if args.to == "major":
        new = (current[0] + 1, 0, 0)
    elif args.to == "minor":
        new = (current[0], current[1] + 1, 0)
    elif args.to == "patch":
        new = (current[0], current[1], current[2] + 1)
    else:
        new = parse(args.to)
    if new <= current:
        print(f"新版本 {text(new)} 要大於現在的 {text(current)}（已安裝的才收得到更新）")
        return 1
    apply(new)
    print(f"{text(current)} → {text(new)}（Android versionCode {version_code(new)}）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
