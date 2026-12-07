"""桌面補齊（desktop-gaps）的截圖與實機檢查：配對管理、多選與批次標籤、拖曳懸停、設定頁、詳細面板、編輯器另存、快速面板。
全部用 meme-gui 自己的離屏 --screenshot：不截螢幕、不動真的滑鼠鍵盤、不讀寫剪貼簿、不碰使用者的庫，圖全是 make_demo_library.py 產的假圖。
配對用真的 `meme serve`（只綁 127.0.0.1）＋三個假手機庫跑 `meme pair`，拍完把 serve 關掉。

    <office venv>\\python.exe tools\\desktop_gaps_shots.py [--target <cargo target 資料夾>] [--only 名稱,...]

名稱：pair、select、hover、settings、detail、wall、trash、import、quick、editor。要先編好 debug 版的 meme.exe 與 meme-gui.exe。
輸出在 out\\desktop-gaps\\：dg-*.png 與 dg-checks.txt（每條 PASS／FAIL 與證據，最後一行是總結）。
庫：out\\desktop-gaps\\demo（60 張假圖＋1 張假 GIF，第一次跑會自己產生並跑完 OCR）；會改資料的檢查每次從 demo 複製到 work-*。
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import sqlite3
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "out" / "desktop-gaps"
DEMO = OUT / "demo"
PY = sys.executable
HOST, PORT = "127.0.0.1", 45831
THEMES = ("light", "dark")

sys.path.insert(0, str(ROOT / "tools"))
from m9_editor_screenshots import demo_gif  # noqa: E402

results: list[str] = []


def run(exe: Path, *args: str, timeout: int = 180, ok_codes: tuple[int, ...] = (0,)) -> subprocess.CompletedProcess:
    proc = subprocess.run([str(exe), *args], capture_output=True, timeout=timeout, cwd=ROOT)
    proc.out = proc.stdout.decode("utf-8", "replace")  # type: ignore[attr-defined]
    proc.err = proc.stderr.decode("utf-8", "replace")  # type: ignore[attr-defined]
    if proc.returncode not in ok_codes:
        raise RuntimeError(f"{exe.name} {' '.join(args)} 結束碼 {proc.returncode}\n{proc.out}\n{proc.err}")
    return proc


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


def ops(lib: Path, kind: str) -> int:
    return query(lib, "SELECT count(*) FROM changes WHERE json_extract(op, '$.type') = ?", kind)[0][0]


def ensure_demo(meme: Path) -> None:
    if (DEMO / "library.sqlite").exists():
        return
    src = OUT / "demo-src"
    subprocess.run([PY, str(ROOT / "tools" / "make_demo_library.py"), "--count", "60", "--out", str(src), "--seed", "1"], check=True)
    gif = OUT / "demo-gif" / "五點五十九分.gif"
    gif.parent.mkdir(parents=True, exist_ok=True)
    demo_gif(gif)
    run(meme, "add", "--library", str(DEMO), str(src), timeout=600)
    run(meme, "add", "--library", str(DEMO), str(gif), timeout=600)
    run(meme, "ocr", "--pending", "--library", str(DEMO), timeout=1800)


def work(name: str) -> Path:
    lib = OUT / f"work-{name}"
    if lib.exists():
        shutil.rmtree(lib)
    shutil.copytree(DEMO, lib)
    return lib


def shot(gui: Path, name: str, lib: Path, *extra: str) -> str:
    path = OUT / f"{name}.png"
    p = run(gui, "--screenshot", str(path), "--demo", "--no-server", "--library", str(lib), *extra)
    ok = path.exists() and "screenshot=" in p.out
    check(f"截圖 {name}", ok, p.out.strip().splitlines()[-1] if p.out.strip() else "沒有輸出")
    return p.out


def demo_images(name: str, count: int, seed: int) -> list[Path]:
    src = OUT / name
    if not src.exists():
        subprocess.run([PY, str(ROOT / "tools" / "make_demo_library.py"), "--count", str(count), "--out", str(src), "--seed", str(seed)],
                       check=True, capture_output=True)
    return sorted(src.glob("demo-*.png"))[:count]


# ---- 配對管理 ----

def pair_phones(meme: Path, lib: Path) -> dict[str, str]:
    """開 meme serve（只綁 127.0.0.1），三台假手機配對，Pixel 9 同步一次；回傳 名稱 → 權杖。"""
    log = open(OUT / "serve.log", "wb")
    server = subprocess.Popen([str(meme), "serve", "--library", str(lib), "--bind", HOST, "--port", str(PORT)],
                              stdout=log, stderr=subprocess.STDOUT, cwd=ROOT)
    url = f"http://{HOST}:{PORT}"
    tokens: dict[str, str] = {}
    try:
        time.sleep(1.5)
        for name in ("Pixel 9", "iPad", "舊手機"):
            phone = OUT / f"phone-{len(tokens)}"
            if phone.exists():
                shutil.rmtree(phone)
            run(meme, "init", "--library", str(phone))
            pin = run(meme, "pair-pin", "--library", str(lib)).out.strip().splitlines()[0]
            tokens[name] = run(meme, "pair", "--library", str(phone), "--peer", url, "--pin", pin, "--name", name).out.strip().splitlines()[-1]
            time.sleep(1.1)
        sync = run(meme, "sync", "--library", str(OUT / "phone-0"), "--peer", url, "--token", tokens["Pixel 9"])
        check("Pixel 9 同步一輪", True, sync.out.strip().splitlines()[-1] if sync.out.strip() else "（沒有輸出）")
    finally:
        server.terminate()
        server.wait(timeout=10)
        log.close()
    return tokens


def sync_with(meme: Path, lib: Path, phone: Path, token: str) -> subprocess.CompletedProcess:
    log = open(OUT / "serve-after.log", "wb")
    server = subprocess.Popen([str(meme), "serve", "--library", str(lib), "--bind", HOST, "--port", str(PORT)],
                              stdout=log, stderr=subprocess.STDOUT, cwd=ROOT)
    try:
        time.sleep(1.5)
        return run(meme, "sync", "--library", str(phone), "--peer", f"http://{HOST}:{PORT}", "--token", token, ok_codes=(0, 1, 2))
    finally:
        server.terminate()
        server.wait(timeout=10)
        log.close()


def do_pair(meme: Path, gui: Path) -> None:
    base = work("pair-base")
    tokens = pair_phones(meme, base)
    listed = run(meme, "devices", "--library", str(base)).out
    check("meme devices 列出三台", all(n in listed for n in tokens), listed.strip().replace("\n", " ／ "))
    old_index = 2
    for theme in THEMES:
        lib = OUT / f"work-pair-{theme}"
        if lib.exists():
            shutil.rmtree(lib)
        shutil.copytree(base, lib)
        shot(gui, f"dg-settings-paired-{theme}", lib, "--page", "settings", "--theme", theme)
        shot(gui, f"dg-unpair-ask-{theme}", lib, "--page", "settings", "--theme", theme, "--do", f"unpair={old_index}")
        shot(gui, f"dg-settings-unpaired-{theme}", lib, "--page", "settings", "--theme", theme,
             "--do", f"unpair={old_index}", "--do", "confirm")
        after = run(meme, "devices", "--library", str(lib)).out
        check(f"GUI 移除後 meme devices 剩兩台（{theme}）", "舊手機" not in after and "Pixel 9" in after and "iPad" in after,
              after.strip().replace("\n", " ／ "))
    lib = OUT / "work-pair-light"
    rejected = sync_with(meme, lib, OUT / "phone-2", tokens["舊手機"])
    text = (rejected.out + rejected.err).strip().replace("\n", " ")
    check("移除的舊手機再同步被拒", rejected.returncode != 0, f"結束碼 {rejected.returncode}：{text[:200]}")
    still = sync_with(meme, lib, OUT / "phone-0", tokens["Pixel 9"])
    check("沒移除的 Pixel 9 照常同步", still.returncode == 0, (still.out.strip().splitlines() or ["（沒有輸出）"])[-1])
    rename = OUT / "work-pair-rename"
    if rename.exists():
        shutil.rmtree(rename)
    shutil.copytree(base, rename)
    shot(gui, "dg-settings-pcname-light", rename, "--page", "settings", "--theme", "light", "--do", "pc-name=辦公室電腦")
    status = query(rename, "SELECT name FROM devices WHERE is_self = 1")
    check("改電腦名稱存進庫（手機與 QR 用同一個）", status[:1] == [("辦公室電腦",)], f"devices.is_self 那列的名稱 {status}")


# ---- 多選、批次 ----

def tagged_library(meme: Path, gui: Path) -> Path:
    """圖牆前三張都有「上班」、第一張另有「週末」，後面幾張有「開會」「心累」：批次面板才看得到三種勾選狀態。"""
    lib = work("tagged")
    ids = [l.strip() for l in run(gui, "--dump-visible", "--demo", "--no-server", "--library", str(lib)).out.splitlines()
           if len(l.strip()) == 26]
    for i in ids[:3]:
        run(meme, "tag", i, "上班", "--library", str(lib))
    run(meme, "tag", ids[0], "週末", "--library", str(lib))
    for i in ids[6:9]:
        run(meme, "tag", i, "開會", "--library", str(lib))
    run(meme, "tag", ids[9], "心累", "--library", str(lib))
    return lib


def do_select(meme: Path, gui: Path) -> None:
    lib = tagged_library(meme, gui)
    for theme in THEMES:
        shot(gui, f"dg-select-{theme}", lib, "--theme", theme, "--do", "pick=0", "--do", "pick=2", "--do", "pick-range=5")
        shot(gui, f"dg-batch-tags-{theme}", lib, "--theme", theme, "--do", "pick=0", "--do", "pick=1", "--do", "pick=2",
             "--do", "batch-tags", "--do", "batch-type=週五")
    lib = work("batch")
    before = ops(lib, "tag_add")
    shot(gui, "dg-batch-applied-light", lib, "--theme", "light", "--do", "pick=0", "--do", "pick=1", "--do", "pick=2",
         "--do", "batch-tags", "--do", "batch-type=週五", "--do", "batch-apply")
    rows = query(lib, "SELECT count(*) FROM changes WHERE json_extract(op, '$.type') = 'tag_add' AND json_extract(op, '$.tag') = '週五'")
    check("批次加標籤：三張各一筆 tag_add", ops(lib, "tag_add") - before == 3 and rows[0][0] == 3,
          f"tag_add {before} → {ops(lib, 'tag_add')}；標籤「週五」的 tag_add {rows[0][0]} 筆")
    before = ops(lib, "delete")
    shot(gui, "dg-batch-deleted-light", lib, "--theme", "light", "--do", "pick=0", "--do", "pick=1", "--do", "pick=2",
         "--do", "batch-delete")
    check("批次刪除：三張各一筆 delete", ops(lib, "delete") - before == 3, f"delete {before} → {ops(lib, 'delete')}")


def do_hover(gui: Path) -> None:
    for theme in THEMES:
        shot(gui, f"dg-drop-hover-{theme}", DEMO, "--theme", theme, "--do", "hover=5")


def do_settings(gui: Path) -> None:
    for theme in THEMES:
        shot(gui, f"dg-settings-paused-{theme}", DEMO, "--page", "settings", "--theme", theme, "--do", "toggle-pause")
        shot(gui, f"dg-settings-full-{theme}", DEMO, "--page", "settings", "--theme", theme, "--size", "1180x2100")
    shot(gui, "dg-settings-min-light", DEMO, "--page", "settings", "--theme", "light", "--size", "680x520")


def do_detail(gui: Path) -> None:
    for theme in THEMES:
        shot(gui, f"dg-detail-{theme}", DEMO, "--page", "detail", "--theme", theme, "--do", "select=1")
        shot(gui, f"dg-min-detail-{theme}", DEMO, "--page", "detail", "--theme", theme, "--size", "680x520")
    shot(gui, "dg-edit-ocr-light", DEMO, "--page", "detail", "--theme", "light", "--do", "select=1", "--do", "edit-ocr")


def do_wall(gui: Path) -> None:
    for theme in THEMES:
        shot(gui, f"dg-tile-hover-{theme}", DEMO, "--theme", theme, "--do", "point=1")
        lib = work(f"copy-{theme}")
        shot(gui, f"dg-copied-{theme}", lib, "--theme", theme, "--do", "copy=1", "--do", "wait=450")
        for n in (3, 4, 3, 7):
            run(gui, "--offscreen", "--demo", "--no-server", "--library", str(lib), "--do", f"copy={n}")
        shot(gui, f"dg-recent-used-{theme}", lib, "--page", "recent", "--theme", theme)
        clip = lib / "clipboard"
        copies = sorted(p.name for p in clip.glob("*")) if clip.exists() else []
        check(f"複製在 <庫>\\clipboard\\ 放以標題命名的副本（{theme}）", bool(copies) and not any(c.endswith(".part") for c in copies),
              f"clipboard\\ 裡：{copies}")
        used = ops(lib, "used")
        check(f"「最近用過」有資料（{theme}）", used >= 5, f"changes 裡 used {used} 筆")


def do_trash(gui: Path) -> None:
    lib = work("trash")
    run(gui, "--offscreen", "--demo", "--no-server", "--library", str(lib), "--do", "pick=0", "--do", "pick=1", "--do", "batch-delete")
    for theme in THEMES:
        shot(gui, f"dg-empty-trash-ask-{theme}", lib, "--page", "trash", "--theme", theme, "--do", "ask-empty-trash")


def do_import(gui: Path) -> None:
    from PIL import Image
    for theme in THEMES:
        lib = work(f"paste-{theme}")
        png = demo_images("paste-src", 1, 77)[0]
        shot(gui, f"dg-paste-toast-{theme}", lib, "--theme", theme, "--do", f"paste={png}")
        lib = work(f"similar-{theme}")
        first = sorted((OUT / "demo-src").glob("demo-*.png"))[0]
        near = OUT / "near" / "差不多的那張.png"
        near.parent.mkdir(exist_ok=True)
        img = Image.open(first).convert("RGB")
        img.resize((int(img.width * 0.9), int(img.height * 0.9))).save(near)
        shot(gui, f"dg-similar-{theme}", lib, "--theme", theme, "--do", f"drop={near}")


def do_quick(meme: Path, gui: Path) -> None:
    used = work("quick-used")
    for n in (1, 3, 1, 4, 7, 1, 3):
        run(gui, "--offscreen", "--demo", "--no-server", "--library", str(used), "--do", f"copy={n}")
    empty = OUT / "empty"
    empty.mkdir(exist_ok=True)
    for theme in THEMES:
        for state, lib, extra in [
            ("home", used, []),
            ("results", used, ["--do", "quick-type=下班"]),
            ("none", used, ["--do", "quick-type=加班到天亮"]),
            ("empty", empty, []),
        ]:
            path = OUT / f"dg-quick-{state}-{theme}.png"
            p = run(gui, "--quick", "--screenshot", str(path), "--demo", "--no-server", "--library", str(lib), "--theme", theme, *extra)
            check(f"截圖 dg-quick-{state}-{theme}", path.exists() and "screenshot=" in p.out,
                  (p.out.strip().splitlines() or ["沒有輸出"])[-1])
    lib = work("quick-ocr")
    fresh = demo_images("quick-src", 6, 55)
    run(meme, "add", "--library", str(lib), *map(str, fresh), timeout=300)
    pending = run(meme, "ocr", "--status", "--library", str(lib)).out.splitlines()[0]
    words = run(meme, "search", "下班", "--json", "--library", str(lib)).out
    hits = len(json.loads(words)) if words.strip() else 0
    for theme in THEMES:
        path = OUT / f"dg-quick-ocr-pending-{theme}.png"
        p = run(gui, "--quick", "--screenshot", str(path), "--demo", "--no-server", "--library", str(lib), "--theme", theme,
                "--do", "quick-type=下班")
        check(f"截圖 dg-quick-ocr-pending-{theme}", path.exists() and "screenshot=" in p.out,
              f"新加 6 張沒跑 OCR（meme ocr --status：{pending}）、「下班」命中 {hits} 張")


def do_editor(gui: Path) -> None:
    for theme in THEMES:
        for state in ("saving", "save", "discard", "typing", "move", "collage"):
            shot(gui, f"dg-editor-{state}-{theme}", DEMO, "--page", "editor", "--editor-state", state, "--theme", theme,
                 "--size", "1180x740")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--target", default=os.environ.get("CARGO_TARGET_DIR", str(ROOT / "desktop" / "target")))
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    only = {x for x in a.only.split(",") if x}
    target = Path(a.target) / "debug"
    meme, gui = target / "meme.exe", target / "meme-gui.exe"
    OUT.mkdir(parents=True, exist_ok=True)
    ensure_demo(meme)
    want = lambda k: not only or k in only  # noqa: E731
    if want("pair"):
        do_pair(meme, gui)
    if want("select"):
        do_select(meme, gui)
    if want("hover"):
        do_hover(gui)
    if want("settings"):
        do_settings(gui)
    if want("detail"):
        do_detail(gui)
    if want("wall"):
        do_wall(gui)
    if want("trash"):
        do_trash(gui)
    if want("import"):
        do_import(gui)
    if want("quick"):
        do_quick(meme, gui)
    if want("editor"):
        do_editor(gui)
    fails = [r for r in results if r.startswith("FAIL")]
    results.append(f"總結：{len(results)} 項，失敗 {len(fails)} 項")
    name = "dg-checks.txt" if not only else f"dg-checks-{'-'.join(sorted(only))}.txt"
    (OUT / name).write_bytes(("\n".join(results) + "\n").encode("utf-8"))
    print(results[-1])
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
