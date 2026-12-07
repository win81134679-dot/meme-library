"""快速面板修正（quick-fix）的截圖：四種樣子淺、深色，首頁用「只用過 1 張」的庫拍（使用者回報的情況）。
全部用 meme-gui 自己的離屏 --screenshot：不截螢幕、不動真的滑鼠鍵盤、不碰剪貼簿（離屏時複製走 Sink::Discard）、
不碰使用者的庫，圖全是 make_demo_library.py 產的假圖。

    <office venv>\\python.exe tools\\quick_fix_shots.py --gui <meme-gui.exe> --meme <meme.exe> [--count 19]

輸出在 out\\quick-fix\\：qf-quick-<home|home-never|results|none|empty>-<light|dark>.png、qf-shots.txt。
庫：out\\quick-fix\\shots-src（假圖）→ shots（匯入並跑完 OCR）、work-used1（複製 shots，只複製過第 1 張圖一次）、empty。
每張截圖檢查：程式輸出有這個分支才有的那行（共用 target 被別的 worktree 蓋掉時擋下來）、
圖的四邊都是面板底色（視窗＝面板，沒有透明邊距與 egui 自己畫的陰影）。
"""
from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "out" / "quick-fix"
PY = sys.executable
MARKER = "quick panel frame size="
SURFACE_HIGH = {"light": (0xE6, 0xE8, 0xEF), "dark": (0x28, 0x2A, 0x2F)}

results: list[str] = []


def check(name: str, ok: bool, evidence: str) -> None:
    line = f"{'PASS' if ok else 'FAIL'} {name}: {evidence}"
    print(line)
    results.append(line)


def run(exe: Path, *args: str, timeout: int = 180) -> str:
    proc = subprocess.run([str(exe), *args], capture_output=True, timeout=timeout, cwd=ROOT)
    out = proc.stdout.decode("utf-8", "replace")
    if proc.returncode != 0:
        raise RuntimeError(f"{exe.name} {' '.join(args)} 結束碼 {proc.returncode}\n{out}\n{proc.stderr.decode('utf-8', 'replace')}")
    return out


def edges_are(path: Path, bg: tuple[int, int, int]) -> list[str]:
    img = Image.open(path).convert("RGB")
    w, h = img.size
    px = img.load()
    pts = [(x, y) for y in (0, h - 1) for x in range(w)] + [(x, y) for x in (0, w - 1) for y in range(h)]
    return [f"({x},{y})={'#%02X%02X%02X' % px[x, y]}" for x, y in pts if max(abs(a - b) for a, b in zip(px[x, y], bg)) > 2]


def shot(gui: Path, name: str, lib: Path, theme: str, *extra: str) -> None:
    path = OUT / f"{name}.png"
    out = run(gui, "--screenshot", str(path), "--demo", "--no-server", "--library", str(lib), "--quick", "--theme", theme, *extra)
    check(f"截圖 {name}（這個分支的程式）", path.exists() and MARKER in out, next((l for l in out.splitlines() if l.startswith(MARKER)), "輸出沒有標記行"))
    if path.exists():
        size = Image.open(path).size
        misses = edges_are(path, SURFACE_HIGH[theme])
        check(f"{name} 整張就是面板、四邊都是底色", not misses, f"{size} " + (" ".join(misses[:6]) if misses else "四邊全部相符"))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--gui", required=True, type=Path)
    ap.add_argument("--meme", required=True, type=Path)
    ap.add_argument("--count", type=int, default=19)
    a = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    OUT.mkdir(parents=True, exist_ok=True)
    lib = OUT / "shots"
    if not (lib / "library.sqlite").exists():
        src = OUT / "shots-src"
        subprocess.run([PY, str(ROOT / "tools" / "make_demo_library.py"), "--count", str(a.count), "--out", str(src), "--seed", "1"], check=True)
        run(a.meme, "add", "--library", str(lib), str(src), timeout=600)
        run(a.meme, "ocr", "--pending", "--library", str(lib), timeout=1800)
    used1 = OUT / "work-used1"
    if used1.exists():
        shutil.rmtree(used1)
    shutil.copytree(lib, used1)
    run(a.gui, "--offscreen", "--demo", "--no-server", "--library", str(used1), "--do", "copy=1")
    empty = OUT / "empty"
    empty.mkdir(exist_ok=True)
    for theme in ("light", "dark"):
        shot(a.gui, f"qf-quick-home-{theme}", used1, theme)
        shot(a.gui, f"qf-quick-home-never-{theme}", lib, theme)
        shot(a.gui, f"qf-quick-home-down-{theme}", used1, theme, "--do", "quick-key=down")
        shot(a.gui, f"qf-quick-results-{theme}", used1, theme, "--do", "quick-type=下班")
        shot(a.gui, f"qf-quick-none-{theme}", used1, theme, "--do", "quick-type=加班到天亮")
        shot(a.gui, f"qf-quick-empty-{theme}", empty, theme)
    fails = [r for r in results if r.startswith("FAIL")]
    results.append(f"總結：{len(results)} 項，失敗 {len(fails)} 項")
    (OUT / "qf-shots.txt").write_bytes(("\n".join(results) + "\n").encode("utf-8"))
    print(results[-1])
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
