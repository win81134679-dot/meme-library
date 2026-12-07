"""Turn icons from mockup/src/sprite.svg into Android vector drawables, so the app draws the same 24-grid line icons as the mockup.

Usage: python tools/sprite_to_vector.py <symbol id>=<drawable name> ...
Writes android/app/src/main/res/drawable/<name>.xml (LF). Handles <path>, <rect rx> and <circle>, which is all the sprite uses.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SPRITE = ROOT / "mockup" / "src" / "sprite.svg"
OUT = ROOT / "android" / "app" / "src" / "main" / "res" / "drawable"


def attrs(tag: str) -> dict:
    return dict(re.findall(r'([\w-]+)="([^"]*)"', tag))


def num(v: str) -> str:
    f = float(v)
    return str(int(f)) if f == int(f) else str(f)


def rect_path(a: dict) -> str:
    x, y, w, h = (float(a[k]) for k in ("x", "y", "width", "height"))
    r = float(a.get("rx", 0))
    if r == 0:
        return f"M{num(x)},{num(y)} H{num(x + w)} V{num(y + h)} H{num(x)} Z"
    s = lambda v: num(v)
    return (
        f"M{s(x + r)},{s(y)} H{s(x + w - r)} A{s(r)},{s(r)} 0 0 1 {s(x + w)},{s(y + r)} "
        f"V{s(y + h - r)} A{s(r)},{s(r)} 0 0 1 {s(x + w - r)},{s(y + h)} "
        f"H{s(x + r)} A{s(r)},{s(r)} 0 0 1 {s(x)},{s(y + h - r)} "
        f"V{s(y + r)} A{s(r)},{s(r)} 0 0 1 {s(x + r)},{s(y)} Z"
    )


def circle_path(a: dict) -> str:
    cx, cy, r = (float(a[k]) for k in ("cx", "cy", "r"))
    return f"M{num(cx - r)},{num(cy)} A{num(r)},{num(r)} 0 1 1 {num(cx + r)},{num(cy)} A{num(r)},{num(r)} 0 1 1 {num(cx - r)},{num(cy)} Z"


def convert(symbol_id: str) -> str:
    text = SPRITE.read_text(encoding="utf-8")
    m = re.search(rf'<symbol id="{re.escape(symbol_id)}"[^>]*>(.*?)</symbol>', text, re.S)
    if not m:
        sys.exit(f"sprite.svg has no symbol {symbol_id}")
    paths = []
    for tag, body in re.findall(r"<(path|rect|circle)\b([^>]*)/?>", m.group(1)):
        a = attrs(body)
        d = {"path": lambda: a["d"], "rect": lambda: rect_path(a), "circle": lambda: circle_path(a)}[tag]()
        paths.append(
            "  <path\n"
            '    android:strokeColor="#FF000000"\n'
            '    android:strokeWidth="2"\n'
            '    android:strokeLineCap="round"\n'
            '    android:strokeLineJoin="round"\n'
            f'    android:pathData="{d}" />'
        )
    return (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        f"<!-- generated from mockup/src/sprite.svg #{symbol_id} by tools/sprite_to_vector.py -->\n"
        '<vector xmlns:android="http://schemas.android.com/apk/res/android"\n'
        '  android:width="24dp"\n  android:height="24dp"\n'
        '  android:viewportWidth="24"\n  android:viewportHeight="24">\n'
        + "\n".join(paths)
        + "\n</vector>\n"
    )


def main() -> None:
    for pair in sys.argv[1:]:
        symbol_id, name = pair.split("=")
        (OUT / f"{name}.xml").write_bytes(convert(symbol_id).encode("utf-8"))
        print(f"{symbol_id} -> {name}.xml")


if __name__ == "__main__":
    main()
