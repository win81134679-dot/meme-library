"""Where an APK's bytes go: compressed size per group (native libs by ABI, ML Kit models, fonts, dex, the rest).

    python tools/apk_size.py <a.apk> [<b.apk> ...] [--top 15]
"""
import argparse
import sys
import zipfile
from collections import defaultdict


def group(name: str) -> str:
    if name.startswith("lib/"):
        abi = name.split("/")[1]
        return f"native lib {abi}"
    if name.startswith("assets/mlkit") or "/mlkit" in name or name.startswith("assets/ocr"):
        return "ML Kit model assets"
    if name.startswith("assets/fonts/"):
        return "editor fonts"
    if name.endswith(".dex"):
        return "dex"
    if name.startswith("res/") or name == "resources.arsc":
        return "resources"
    return "other"


def report(path: str, top: int) -> None:
    with zipfile.ZipFile(path) as z:
        infos = z.infolist()
    total = sum(i.compress_size for i in infos)
    groups = defaultdict(int)
    for i in infos:
        groups[group(i.filename)] += i.compress_size
    print(f"== {path}")
    print(f"   entries compressed total {total:,} bytes")
    for g, n in sorted(groups.items(), key=lambda kv: -kv[1]):
        print(f"   {n:>12,}  {n * 100 / total:5.1f}%  {g}")
    print(f"   largest {top} entries (compressed / uncompressed):")
    for i in sorted(infos, key=lambda i: -i.compress_size)[:top]:
        print(f"   {i.compress_size:>12,} / {i.file_size:>12,}  {i.filename}")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("apks", nargs="+")
    ap.add_argument("--top", type=int, default=15)
    args = ap.parse_args()
    for p in args.apks:
        report(p, args.top)
    return 0


if __name__ == "__main__":
    sys.exit(main())
