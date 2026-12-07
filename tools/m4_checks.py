"""M4 快速面板的截圖與實機檢查。全部用 meme-gui 自己的離屏畫面：不截螢幕、不按真的鍵、不讀寫剪貼簿、不動使用者的庫。

    <office venv>\\python.exe tools\\m4_checks.py [--target <cargo target 資料夾>] [--only 名稱,...]

名稱：shots、double-enter、conflict、bench。要先編好 debug 版的 meme.exe、meme-gui.exe；bench 要 release 版 meme-gui.exe。
輸出在 out\\m4\\：
  m4-quick-<home|results|none|empty>-<light|dark>.png  快速面板四種樣子；m4-quick-light.png、m4-quick-dark.png 是剛叫出來那張
  m4-double-enter.txt     連按兩次 Enter 前後 changes 裡 used 的筆數
  m4-hotkey-conflict.png  快捷鍵被別的程式佔用時的設定頁（這支腳本先用 Ctrl+Alt+Shift+F23 佔住，拍完馬上放掉）
  m4-hotkey-from-tray.txt、m4-bench-quick.txt  主視窗藏在系統匣時投 WM_HOTKEY 叫面板 20 次的紀錄與中位數
  m4-checks.txt           每條檢查的 PASS／FAIL 與證據（最後一行是總結）
庫：out\\m4\\demo（200 張假圖，第一次跑會自己產生並跑完 OCR）、out\\m4\\work（從 demo 複製，加幾筆使用紀錄）、out\\m4\\empty。
"""
from __future__ import annotations

import argparse
import ctypes
import json
import os
import shutil
import sqlite3
import subprocess
import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "out" / "m4"
DEMO = OUT / "demo"
WORK = OUT / "work"
EMPTY = OUT / "empty"
PY = sys.executable
# 跟 resident.rs 的 PANEL_SIZE 一樣（邏輯像素）；視窗就是這麼大。
PANEL_W, PANEL_H = 580, 470
# 做使用紀錄用的搜尋：「下班」三次、「收到」兩次，其餘各一次。
HISTORY = ["下班", "收到", "好喔", "下班", "謝謝", "收到", "週五", "下班"]

results: list[str] = []


def run(exe: Path, *args: str, timeout: int = 180) -> str:
    proc = subprocess.run([str(exe), *args], capture_output=True, timeout=timeout, cwd=ROOT)
    out = proc.stdout.decode("utf-8", "replace")
    err = proc.stderr.decode("utf-8", "replace")
    if proc.returncode != 0:
        raise RuntimeError(f"{exe.name} {' '.join(args)} 結束碼 {proc.returncode}\n{out}\n{err}")
    return out


def check(name: str, ok: bool, evidence: str) -> None:
    line = f"{'PASS' if ok else 'FAIL'} {name}: {evidence}"
    print(line)
    results.append(line)


def query(lib: Path, sql: str, *params: object) -> list[tuple]:
    conn = sqlite3.connect(f"file:{lib / 'library.sqlite'}?mode=ro", uri=True)
    try:
        return conn.execute(sql, params).fetchall()
    finally:
        conn.close()


def used_rows(lib: Path) -> int:
    return query(lib, "SELECT COUNT(*) FROM changes WHERE json_extract(op, '$.type') = 'used'")[0][0]


def ensure_demo(meme: Path) -> None:
    if (DEMO / "library.sqlite").exists():
        return
    src = OUT / "demo-src"
    subprocess.run([PY, str(ROOT / "tools" / "make_demo_library.py"), "--count", "200", "--out", str(src), "--seed", "1"], check=True)
    run(meme, "add", "--library", str(DEMO), str(src), timeout=600)
    run(meme, "ocr", "--pending", "--library", str(DEMO), timeout=1800)


def ensure_work(gui: Path) -> None:
    """從 demo 複製一份，照 HISTORY 用快速面板複製幾張（剪貼簿那步丟掉），面板才有「最近用過」「最常用」。"""
    if (WORK / "library.sqlite").exists() and used_rows(WORK) >= len(HISTORY):
        return
    if WORK.exists():
        shutil.rmtree(WORK)
    shutil.copytree(DEMO, WORK)
    for q in HISTORY:
        run(gui, "--quick", "--offscreen", "--library", str(WORK), "--do", f"quick-type={q}", "--do", "quick-key=enter")


def check_panel_shape(name: str, path: Path) -> None:
    """視窗就是面板（quick-fix 起圓角與陰影由系統畫）：截圖的長寬比是面板的 580×470，四邊每個像素都不透明、
    都是面板底色（沒有透明邊距、沒有 egui 自己畫的陰影或標題列）。視窗本身的大小與 DWM 外框另由 quick_frame_check.py 量。"""
    img = Image.open(path).convert("RGBA")
    s = img.width / PANEL_W
    size_ok = abs(img.height - PANEL_H * s) <= 1
    bg = img.getpixel((img.width // 2, int(6 * s)))
    w, h = img.size
    edge = [(x, y) for y in (0, h - 1) for x in range(w)] + [(x, y) for x in (0, w - 1) for y in range(h)]
    # egui 的 glow 會抖色（dithering），同一個底色的像素差 1 是正常的。
    misses = [p for p in edge if max(abs(a - b) for a, b in zip(img.getpixel(p), bg)) > 2]
    check(f"第 1 條 {name} 整張就是面板、四邊是面板底色", size_ok and bg[3] == 255 and not misses,
          f"{w}x{h}（縮放 {s:.2f}）；底色 {bg}；四邊不符 {len(misses)} 點 {misses[:4]}")


def shot(gui: Path, name: str, lib: Path, *extra: str) -> Path:
    path = OUT / f"{name}.png"
    out = run(gui, "--quick", "--screenshot", str(path), "--demo", "--library", str(lib), *extra)
    ok = path.exists() and "screenshot=" in out
    check(f"截圖 {name}", ok, " / ".join(l for l in out.strip().splitlines() if l.startswith(("screenshot", "hotkey"))))
    return path


BIG_SRC = OUT / "big-src"
BIG = OUT / "big"


def ensure_big(meme: Path) -> Path:
    """只有一張約 3 MB 的雜訊 PNG 的庫（PLAN 的預算是「PNG 3 MB 以內」複製 ≤ 100 ms）。"""
    if (BIG / "library.sqlite").exists():
        return BIG
    import random
    BIG_SRC.mkdir(parents=True, exist_ok=True)
    rnd = random.Random(4)
    img = Image.frombytes("RGB", (1000, 1000), bytes(rnd.getrandbits(8) for _ in range(3_000_000)))
    img.save(BIG_SRC / "noise.png")
    run(meme, "add", "--library", str(BIG), str(BIG_SRC), timeout=300)
    return BIG


def occupy_hotkey() -> bool:
    """用 Ctrl+Alt+Shift+F23 佔住全域快捷鍵（模擬另一個常駐程式）；不會跟任何人撞，拍完馬上放掉。"""
    MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_NOREPEAT, VK_F23 = 0x1, 0x2, 0x4, 0x4000, 0x86
    return bool(ctypes.windll.user32.RegisterHotKey(None, 0x4D34, MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, VK_F23))


def release_hotkey() -> None:
    ctypes.windll.user32.UnregisterHotKey(None, 0x4D34)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", default=os.environ.get("CARGO_TARGET_DIR", str(ROOT / "desktop" / "target")))
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    only = {x for x in a.only.split(",") if x}
    want = lambda k: not only or k in only
    target = Path(a.target)
    meme, gui, gui_release = target / "debug" / "meme.exe", target / "debug" / "meme-gui.exe", target / "release" / "meme-gui.exe"
    # 好幾個 worktree 共用同一個 target 資料夾時，最後編的那支會蓋掉 meme-gui.exe；確認是有快速面板的版本。
    for exe in (gui, gui_release):
        if exe.exists() and b"hotkey fired, quick panel shown" not in exe.read_bytes():
            print(f"{exe} 不是 M4 的版本（被別的 worktree 蓋掉了），先在這個 worktree 重編")
            return 2
    OUT.mkdir(parents=True, exist_ok=True)
    EMPTY.mkdir(exist_ok=True)
    ensure_demo(meme)
    ensure_work(gui)

    if want("shots"):
        for theme in ("light", "dark"):
            for state, lib, extra in [
                ("home", WORK, []),
                ("results", WORK, ["--do", "quick-type=下班"]),
                ("none", WORK, ["--do", "quick-type=加班到天亮"]),
                ("empty", EMPTY, []),
            ]:
                p = shot(gui, f"m4-quick-{state}-{theme}", lib, "--theme", theme, *extra)
                check_panel_shape(f"m4-quick-{state}-{theme}", p)
            shutil.copyfile(OUT / f"m4-quick-home-{theme}.png", OUT / f"m4-quick-{theme}.png")

    if want("double-enter"):
        before = used_rows(WORK)
        out = run(gui, "--quick", "--offscreen", "--library", str(WORK), "--do", "quick-type=下班", "--do", "quick-key=enter", "--do", "quick-key=enter")
        after = used_rows(WORK)
        copied = [l for l in out.splitlines() if l.startswith("copied ")]
        text = (f"command: meme-gui --quick --offscreen --do quick-type=下班 --do quick-key=enter --do quick-key=enter\n"
                f"changes used before={before} after={after}\n" + "\n".join(copied) + "\n")
        (OUT / "m4-double-enter.txt").write_text(text, encoding="utf-8")
        check("第 6 條 連按兩次 Enter 只複製一張、只多一筆 used", after - before == 1 and len(copied) == 1,
              f"used {before} → {after}；複製 {len(copied)} 次；{copied[0] if copied else ''}")
        check("第 4 條（剪貼簿打包） 庫裡的圖三種格式一次放", bool(copied) and "formats=CF_DIBV5,PNG,CF_HDROP " in copied[0] + " ",
              copied[0] if copied else "沒有複製")

    if want("conflict"):
        cfg = OUT / "conflict-config"
        cfg.mkdir(exist_ok=True)
        (cfg / "gui.json").write_text(json.dumps({"hotkey": "Ctrl+Alt+Shift+F23"}), encoding="utf-8")
        occupied = occupy_hotkey()
        try:
            path = OUT / "m4-hotkey-conflict.png"
            out = run(gui, "--screenshot", str(path), "--demo", "--page", "settings", "--theme", "light",
                      "--library", str(WORK), "--config", str(cfg), "--register-hotkey", "--size", "1180x740")
        finally:
            release_hotkey()
        check("第 5 條 快捷鍵被佔用時設定頁說清楚（截圖要目視：有「這組快捷鍵被其他程式佔用」）", occupied and path.exists(),
              f"先佔住 Ctrl+Alt+Shift+F23：{'成功' if occupied else '失敗'}；{out.strip().splitlines()[-1] if out.strip() else ''}")
        ok_path = OUT / "m4-hotkey-ok.png"
        out = run(gui, "--screenshot", str(ok_path), "--demo", "--page", "settings", "--theme", "light",
                  "--library", str(WORK), "--config", str(cfg), "--register-hotkey", "--size", "1180x740")
        check("第 5 條（對照） 沒被佔用時沒有錯誤列（截圖要目視）", ok_path.exists(), out.strip().splitlines()[-1] if out.strip() else "")

    if want("bench"):
        if not gui_release.exists():
            check("效能 --bench quick", False, f"沒有 {gui_release}，先 cargo build --release")
        else:
            out = run(gui_release, "--bench", "quick", "--library", str(WORK), timeout=120)
            big_lib = ensure_big(meme)
            big = run(gui_release, "--bench", "quick", "--library", str(big_lib), timeout=120)
            big_line = [l for l in big.splitlines() if l.startswith("bench=quick")]
            (OUT / "m4-bench-quick-3mb.txt").write_text(big, encoding="utf-8")
            big_fields = dict(kv.split("=", 1) for kv in big_line[0].split()[1:]) if big_line else {}
            big_copy = float(big_fields.get("copy_ms_median", "inf"))
            png_bytes = (BIG_SRC / "noise.png").stat().st_size
            check("效能 3 MB PNG 的複製 ≤ 100 ms（release，中位數）", big_copy <= 100,
                  f"noise.png {png_bytes} 位元組；{big_line[0] if big_line else '沒有 bench 行'}")
            fired = [l for l in out.splitlines() if l.startswith("hotkey fired")]
            bench = [l for l in out.splitlines() if l.startswith("bench=quick")]
            (OUT / "m4-hotkey-from-tray.txt").write_text(
                "主視窗藏在系統匣（Visible=false），每 400 ms 對隱藏視窗投 WM_HOTKEY，面板擺在螢幕外、不搶焦點。\n" + "\n".join(fired) + "\n",
                encoding="utf-8")
            (OUT / "m4-bench-quick.txt").write_text(out, encoding="utf-8")
            fields = dict(kv.split("=", 1) for kv in bench[0].split()[1:]) if bench else {}
            panel_ms = float(fields.get("hotkey_to_frame_ms_median", "inf"))
            copy_ms = float(fields.get("copy_ms_median", "inf"))
            check("第 4 條 主視窗關著時按快捷鍵，面板出現", len(fired) >= 20, f"{len(fired)} 行 hotkey fired；第一行：{fired[0] if fired else ''}")
            check("效能 面板 ≤ 150 ms、複製 ≤ 100 ms（release，中位數）", panel_ms <= 150 and copy_ms <= 100, bench[0] if bench else "沒有 bench 行")

    passed = sum(r.startswith("PASS") for r in results)
    failed = sum(r.startswith("FAIL") for r in results)
    results.append(f"總結：{passed} 項通過、{failed} 項失敗")
    (OUT / "m4-checks.txt").write_text("\n".join(results) + "\n", encoding="utf-8")
    print(results[-1])
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
