"""M9 桌面編輯器的截圖：用 meme-gui 自己的離屏 --screenshot 拍出對應 mockup\\畫面\\編輯器-01～10 的畫面。
不截螢幕、不碰剪貼簿、不動使用者的庫；圖全部是 make_demo_library.py 產的假圖，加一張這裡畫的假 GIF。

    <office venv>\\python.exe tools\\m9_editor_screenshots.py [--target <cargo target 資料夾>] [--only 名稱,...]

需要先編好 debug 版的 meme.exe 與 meme-gui.exe。輸出在 out\\m9-gui\\：
  m9-editor-<狀態>.png   每個 --editor-state 一張
  m9-editor-checks.txt   每張的 PASS／FAIL（最後一行是總結）
庫：out\\m9-gui\\demo（12 張假圖＋1 張 48 格假 GIF，第一次跑會自己產生並跑完 OCR）。
"""
from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "out" / "m9-gui"
DEMO = OUT / "demo"
PY = sys.executable

STATES = [
    ("open", "01 打開編輯"),
    ("typing", "02 加字・打字中"),
    ("move", "03 移動與刪除"),
    ("crop", "04 裁切與旋轉"),
    ("collage", "05 拼圖"),
    ("gif", "06 GIF 加字"),
    ("save", "07 另存新圖"),
    ("erase", "08 去掉原本的字"),
    ("erased", "09 去掉了"),
    ("rough", "09 去不乾淨"),
    ("original", "09 看原圖"),
    ("discard", "10 捨棄修改"),
]


def run(exe: Path, *args: str, timeout: int = 180) -> str:
    proc = subprocess.run([str(exe), *args], capture_output=True, timeout=timeout, cwd=ROOT)
    out = proc.stdout.decode("utf-8", "replace")
    err = proc.stderr.decode("utf-8", "replace")
    if proc.returncode != 0:
        raise RuntimeError(f"{exe.name} {' '.join(args)} 結束碼 {proc.returncode}\n{out}\n{err}")
    return out


def demo_gif(path: Path) -> None:
    """紫色漸層上一張會左右晃的笑臉，48 格、每格 5/100 秒。"""
    frames = []
    w = h = 360
    for i in range(48):
        img = Image.new("RGB", (w, h))
        d = ImageDraw.Draw(img)
        for y in range(h):
            t = y / h
            d.line([(0, y), (w, y)], fill=(int(196 - 80 * t), int(160 - 90 * t), int(250 - 30 * t)))
        dx = int(40 * ((i % 24) / 12 - 1 if i % 24 >= 12 else 1 - (i % 24) / 12) - 20)
        cx, cy, r = w // 2 + dx, h // 2 + 10, 80
        d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=(255, 214, 102), outline=(150, 110, 210), width=4)
        d.ellipse([cx - 32, cy - 22, cx - 14, cy - 4], fill=(30, 30, 30))
        d.ellipse([cx + 14, cy - 22, cx + 32, cy - 4], fill=(30, 30, 30))
        d.arc([cx - 36, cy - 10, cx + 36, cy + 44], 20, 160, fill=(30, 30, 30), width=6)
        frames.append(img)
    frames[0].save(path, save_all=True, append_images=frames[1:], duration=50, loop=0)


def ensure_demo(meme: Path) -> None:
    if (DEMO / "library.sqlite").exists():
        return
    src = OUT / "demo-src"
    subprocess.run(
        [PY, str(ROOT / "tools" / "make_demo_library.py"), "--count", "12", "--out", str(src), "--seed", "1"],
        check=True,
    )
    gif = OUT / "demo-gif" / "五點五十九分.gif"
    gif.parent.mkdir(parents=True, exist_ok=True)
    demo_gif(gif)
    run(meme, "add", "--library", str(DEMO), str(src), timeout=600)
    run(meme, "add", "--library", str(DEMO), str(gif), timeout=600)
    run(meme, "ocr", "--pending", "--library", str(DEMO), timeout=1800)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", type=Path, default=ROOT / "desktop" / "target")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    meme = a.target / "debug" / "meme.exe"
    gui = a.target / "debug" / "meme-gui.exe"
    OUT.mkdir(parents=True, exist_ok=True)
    ensure_demo(meme)
    only = {x for x in a.only.split(",") if x}
    lines = []
    for state, label in STATES:
        if only and state not in only:
            continue
        path = OUT / f"m9-editor-{state}.png"
        out = run(
            gui, "--screenshot", str(path), "--demo", "--library", str(DEMO),
            "--page", "editor", "--editor-state", state, "--size", "1180x740",
        )
        ok = path.exists() and "screenshot=" in out
        lines.append(f"{'PASS' if ok else 'FAIL'} {label}（{state}）：{out.strip().splitlines()[-1] if out.strip() else '沒有輸出'}")
        print(lines[-1])
    fails = sum(1 for l in lines if l.startswith("FAIL"))
    lines.append(f"總結：{len(lines) - fails} 過、{fails} 不過")
    (OUT / "m9-editor-checks.txt").write_bytes(("\n".join(lines) + "\n").encode("utf-8"))
    print(lines[-1])
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
