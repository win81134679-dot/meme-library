"""Scan files for this machine's local paths (UTF-8 and UTF-16LE). Exit 1 if any file has a hit.

Usage: python -I scan_local_paths.py [--pattern TEXT]... FILE...
Default patterns come from the environment so this file never contains the paths it searches for:
the user profile folder (both slash styles), and the project-tree markers "Documents\\TEMP" and the
Chinese project folder name.
"""
import argparse
import os
import re
import sys

from pathlib import Path

# 專案的上一層（放所有專案的那個資料夾）在執行時才算，原始碼裡不寫它的名字
PROJECTS_DIR = Path(__file__).resolve().parents[2]


def default_patterns() -> list[str]:
    patterns = []
    profile = os.environ.get("USERPROFILE")
    if profile:
        patterns += [profile, profile.replace("\\", "/")]
    patterns += [str(PROJECTS_DIR), str(PROJECTS_DIR).replace("\\", "/"), PROJECTS_DIR.name]
    return patterns


def compile_patterns(patterns: list[str]) -> list[tuple[str, str, re.Pattern]]:
    out = []
    for text in patterns:
        for enc in ("utf-8", "utf-16-le"):
            out.append((text, enc, re.compile(re.escape(text.encode(enc)), re.IGNORECASE)))
    return out


def scan(path: str, compiled) -> list[str]:
    data = open(path, "rb").read()
    hits = []
    for text, enc, rx in compiled:
        for m in rx.finditer(data):
            step = 2 if enc == "utf-16-le" else 1
            tail = data[m.start() : m.end() + 40 * step]
            shown = tail.decode(enc, errors="replace").replace("\x00", "")
            hits.append(f"{path}: offset {m.start()} ({enc}) matches '{text}': {shown!r}")
    return hits


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--pattern", action="append", default=[], help="extra text to search for")
    ap.add_argument("files", nargs="+")
    args = ap.parse_args()
    compiled = compile_patterns(default_patterns() + args.pattern)
    bad = 0
    for f in args.files:
        hits = scan(f, compiled)
        for line in hits[:20]:
            print(line)
        if len(hits) > 20:
            print(f"{f}: ... and {len(hits) - 20} more")
        print(f"{'LEAK' if hits else 'clean'}: {f} ({len(hits)} hit(s), {os.path.getsize(f)} bytes)")
        bad += bool(hits)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
