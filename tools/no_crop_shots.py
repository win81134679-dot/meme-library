"""「整張不裁」（no-crop）的截圖：快速面板四種樣子（淺、深）與桌面拼圖（整張三格、切成填滿的一格）。
全部用 meme-gui 自己的離屏 --screenshot：不截螢幕、不動真的滑鼠鍵盤、不碰剪貼簿（離屏時複製走 Sink::Discard）、不碰使用者的庫，
圖全是 make_demo_library.py 產的假圖。

    <office venv>\\python.exe tools\\no_crop_shots.py [--target <cargo target 資料夾>]

要先編好 debug 版的 meme.exe 與 meme-gui.exe（這個分支的版本）。
輸出在 out\\no-crop\\：nc-quick-<home|results|none|empty>-<light|dark>.png、nc-editor-collage.png、nc-editor-collage-fill.png、
nc-checks.txt（每條 PASS／FAIL 與證據，最後一行是總結）。
庫：out\\no-crop\\demo（60 張假圖，第一次跑會自己產生並跑完 OCR）、out\\no-crop\\work-used（從 demo 複製，複製過 6 張不同的圖，
其中 3 張不只一次，首頁才同時有「最近用過」與「最常用」）、out\\no-crop\\empty。
"""
from __future__ import annotations

import argparse
import os
import shutil
import sqlite3
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "out" / "no-crop"
DEMO = OUT / "demo"
EMPTY = OUT / "empty"
PY = sys.executable
THEMES = ("light", "dark")
# 圖牆上第幾張（1 起算）各複製一次；1、2、3 多幾次。首頁「最近用過」放最近的 4 張，其餘用過的進「最常用」。
COPIES = (1, 2, 3, 4, 5, 6, 1, 2, 3, 1)
# 只有這個分支的 meme-gui 有這兩段字（拼圖格子選單）；共用 target 被別的 worktree 蓋掉時先擋下來。
MARKERS = ("顯示整張".encode(), "填滿格子".encode())

results: list[str] = []


def run(exe: Path, *args: str, timeout: int = 180) -> str:
    proc = subprocess.run([str(exe), *args], capture_output=True, timeout=timeout, cwd=ROOT)
    out = proc.stdout.decode("utf-8", "replace")
    if proc.returncode != 0:
        raise RuntimeError(f"{exe.name} {' '.join(args)} 結束碼 {proc.returncode}\n{out}\n{proc.stderr.decode('utf-8', 'replace')}")
    return out


def check(name: str, ok: bool, evidence: str) -> None:
    line = f"{'PASS' if ok else 'FAIL'} {name}: {evidence}"
    print(line)
    results.append(line)


def used_counts(lib: Path) -> list[int]:
    conn = sqlite3.connect(f"file:{lib / 'library.sqlite'}?mode=ro", uri=True)
    try:
        rows = conn.execute(
            "SELECT count(*) FROM changes WHERE json_extract(op, '$.type') = 'used' GROUP BY json_extract(op, '$.id')"
        ).fetchall()
    finally:
        conn.close()
    return sorted((r[0] for r in rows), reverse=True)


def ensure_demo(meme: Path) -> None:
    if (DEMO / "library.sqlite").exists():
        return
    src = OUT / "demo-src"
    subprocess.run([PY, str(ROOT / "tools" / "make_demo_library.py"), "--count", "60", "--out", str(src), "--seed", "1"], check=True)
    run(meme, "add", "--library", str(DEMO), str(src), timeout=600)
    run(meme, "ocr", "--pending", "--library", str(DEMO), timeout=1800)


def work(name: str) -> Path:
    lib = OUT / f"work-{name}"
    if lib.exists():
        shutil.rmtree(lib)
    shutil.copytree(DEMO, lib)
    return lib


def shot(gui: Path, name: str, lib: Path, *extra: str) -> None:
    path = OUT / f"{name}.png"
    out = run(gui, "--screenshot", str(path), "--demo", "--no-server", "--library", str(lib), *extra)
    check(f"截圖 {name}", path.exists() and "screenshot=" in out, (out.strip().splitlines() or ["沒有輸出"])[-1])


def leftovers() -> str:
    r = subprocess.run(["tasklist", "/FO", "CSV", "/NH"], capture_output=True, text=True, errors="replace")
    return "\n".join(line for line in r.stdout.splitlines() if line.lower().startswith(('"meme.exe"', '"meme-gui.exe"')))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", default=os.environ.get("CARGO_TARGET_DIR", str(ROOT / "desktop" / "target")))
    a = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    debug = Path(a.target) / "debug"
    meme, gui = debug / "meme.exe", debug / "meme-gui.exe"
    body = gui.read_bytes()
    if not all(m in body for m in MARKERS):
        print(f"{gui} 不是 no-crop 分支編的（找不到拼圖選單的字），先在這個 worktree 重編")
        return 2
    OUT.mkdir(parents=True, exist_ok=True)
    EMPTY.mkdir(exist_ok=True)
    ensure_demo(meme)

    used = work("used")
    for n in COPIES:
        run(gui, "--offscreen", "--demo", "--no-server", "--library", str(used), "--do", f"copy={n}")
    counts = used_counts(used)
    check("首頁有「最常用」的資料（用過的圖超過「最近用過」的 4 張）", len(counts) > 4, f"每張用過的次數 {counts}")

    for theme in THEMES:
        for state, lib, extra in [
            ("home", used, []),
            ("results", used, ["--do", "quick-type=下班"]),
            ("none", used, ["--do", "quick-type=加班到天亮"]),
            ("empty", EMPTY, []),
        ]:
            shot(gui, f"nc-quick-{state}-{theme}", lib, "--quick", "--theme", theme, *extra)
        shot(gui, f"nc-quick-arrows-{theme}", used, "--quick", "--theme", theme, "--do", "quick-type=下班",
             "--do", "quick-key=right", "--do", "quick-key=down")

    for state in ("collage", "collage-fill"):
        shot(gui, f"nc-editor-{state}", DEMO, "--page", "editor", "--editor-state", state, "--size", "1180x740")

    left = leftovers()
    check("沒有殘留的 meme／meme-gui 行程", not left, left or "tasklist 裡沒有")
    fails = [r for r in results if r.startswith("FAIL")]
    results.append(f"總結：{len(results)} 項，失敗 {len(fails)} 項")
    (OUT / "nc-checks.txt").write_bytes(("\n".join(results) + "\n").encode("utf-8"))
    print(results[-1])
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
