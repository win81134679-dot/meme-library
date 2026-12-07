"""M3 桌面主視窗的截圖與實機檢查。全部用 meme-gui 自己的離屏 --screenshot，不截螢幕、不碰剪貼簿、不動使用者的庫。

    <office venv>\\python.exe tools\\m3_screenshots.py [--target <cargo target 資料夾>] [--only 名稱,...]

需要先編好 debug 版的 meme.exe 與 meme-gui.exe。輸出在 out\\m3\\：
  m3-<頁>-<light|dark>.png   各頁截圖
  m3-search.png、m3-tag-persist.png、m3-restore.png、m3-min-size.png、m3-drop.png、m3-paste.png
  m3-checks.txt              每條檢查的 PASS／FAIL 與證據（最後一行是總結）
庫：out\\m3\\demo（200 張假圖，第一次跑會自己產生並跑完 OCR）、out\\m3\\work（每次從 demo 複製，給會改資料的檢查用）、out\\m3\\empty（空庫）。
"""
from __future__ import annotations

import argparse
import json
import os
import shutil
import sqlite3
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "out" / "m3"
DEMO = OUT / "demo"
WORK = OUT / "work"
EMPTY = OUT / "empty"
PY = sys.executable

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


def ensure_demo(meme: Path) -> None:
    if (DEMO / "library.sqlite").exists():
        return
    src = OUT / "demo-src"
    subprocess.run([PY, str(ROOT / "tools" / "make_demo_library.py"), "--count", "200", "--out", str(src), "--seed", "1"], check=True)
    run(meme, "add", "--library", str(DEMO), str(src), timeout=600)
    run(meme, "ocr", "--pending", "--library", str(DEMO), timeout=1800)


def fresh_work() -> None:
    if WORK.exists():
        shutil.rmtree(WORK)
    shutil.copytree(DEMO, WORK)


def visible(gui: Path, lib: Path, *extra: str) -> list[str]:
    out = run(gui, "--dump-visible", "--demo", "--library", str(lib), *extra)
    return [l.strip() for l in out.splitlines() if len(l.strip()) == 26]


def shot(gui: Path, name: str, lib: Path, *extra: str) -> str:
    path = OUT / f"{name}.png"
    out = run(gui, "--screenshot", str(path), "--demo", "--library", str(lib), *extra)
    ok = path.exists() and "screenshot=" in out
    check(f"截圖 {name}", ok, out.strip().splitlines()[-1] if out.strip() else "沒有輸出")
    return out


def query(lib: Path, sql: str, *params: object) -> list[tuple]:
    conn = sqlite3.connect(f"file:{lib / 'library.sqlite'}?mode=ro", uri=True)
    try:
        return conn.execute(sql, params).fetchall()
    finally:
        conn.close()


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
    EMPTY.mkdir(exist_ok=True)
    want = lambda k: not only or k in only

    if want("pages"):
        for theme in ("light", "dark"):
            shot(gui, f"m3-wall-{theme}", DEMO, "--page", "wall", "--theme", theme)
            shot(gui, f"m3-detail-{theme}", DEMO, "--page", "detail", "--theme", theme)
            shot(gui, f"m3-recent-{theme}", DEMO, "--page", "recent", "--theme", theme)
            shot(gui, f"m3-recent-added-{theme}", DEMO, "--page", "recent-added", "--theme", theme)
            shot(gui, f"m3-settings-{theme}", DEMO, "--page", "settings", "--theme", theme)
            shot(gui, f"m3-first-run-{theme}", EMPTY, "--page", "first-run", "--theme", theme)
            shot(gui, f"m3-states-{theme}", DEMO, "--page", "states", "--theme", theme, "--size", "1500x980")
        shot(gui, "m3-editor-stub", DEMO, "--page", "editor", "--theme", "dark")

    if want("search"):
        seen = visible(gui, DEMO, "--query", "下班")
        hits = {h["id"] for h in json.loads(run(meme, "search", "下班", "--json", "--limit", "1000", "--library", str(DEMO)))}
        stray = [i for i in seen if i not in hits]
        check("第 2 條 搜尋「下班」只剩命中", bool(seen) and not stray,
              f"畫面上 {len(seen)} 張、meme search 命中 {len(hits)} 張、畫面上不在命中裡的 {len(stray)} 張")
        shot(gui, "m3-search", DEMO, "--query", "下班", "--theme", "light")

    if want("tag"):
        fresh_work()
        first = visible(gui, WORK)[0]
        shot(gui, "m3-tag-set", WORK, "--page", "detail", "--theme", "light", "--do", "select=0", "--do", "tag=加班", "--do", "note=週五傍晚專用")
        shot(gui, "m3-tag-persist", WORK, "--page", "detail", "--theme", "light")
        tagged = {h["id"] for h in json.loads(run(meme, "search", "#加班", "--json", "--library", str(WORK)))}
        note = query(WORK, "SELECT note FROM memes WHERE id = ?", first)[0]
        check("第 5 條 加標籤與備註，重開還在", first in tagged and note == ("週五傍晚專用",),
              f"第一張 {first}：meme search #加班 {'有' if first in tagged else '沒有'}它，備註 {note}")

    if want("restore"):
        fresh_work()
        first = visible(gui, WORK)[0]
        shot(gui, "m3-deleted", WORK, "--page", "detail", "--theme", "light", "--do", "select=0", "--do", "delete")
        gone = first not in visible(gui, WORK)
        shot(gui, "m3-trash-light", WORK, "--page", "trash", "--theme", "light")
        shot(gui, "m3-trash-dark", WORK, "--page", "trash", "--theme", "dark")
        shot(gui, "m3-empty-trash-ask", WORK, "--page", "trash", "--theme", "light", "--do", "ask-empty-trash")
        back = visible(gui, WORK, "--do", "restore")
        shot(gui, "m3-restore", WORK, "--page", "wall", "--theme", "light")
        ops = [json.loads(r[0])["type"] for r in query(
            WORK, "SELECT op FROM changes WHERE json_extract(op, '$.id') = ? ORDER BY pos", first)]
        check("第 6 條 刪除再還原", gone and back[:1] == [first] and ops[-2:] == ["delete", "restore"],
              f"刪除後圖牆{'沒有' if gone else '還有'}它；還原後圖牆第一張 {back[:1]}；changes 這張的 op 依序 {ops}")

    if want("min"):
        shot(gui, "m3-min-size", DEMO, "--theme", "light", "--size", "680x520")
        shot(gui, "m3-min-size-detail", DEMO, "--page", "detail", "--theme", "dark", "--size", "680x520")
        shot(gui, "m3-min-size-settings", DEMO, "--page", "settings", "--theme", "light", "--size", "680x520")

    if want("drop"):
        fresh_work()
        src = OUT / "drop-src"
        subprocess.run([PY, str(ROOT / "tools" / "make_demo_library.py"), "--count", "5", "--out", str(src), "--seed", "99"], check=True, capture_output=True)
        files = sorted(str(p) for p in src.glob("demo-*.png"))[:5]
        before = query(WORK, "SELECT count(*) FROM memes")[0][0]
        out = run(gui, "--screenshot", str(OUT / "m3-drop.png"), "--dump-visible", "--demo", "--library", str(WORK),
                  "--theme", "light", "--do", "drop=" + ";".join(files))
        after = query(WORK, "SELECT count(*) FROM memes")[0][0]
        new_ids = {r[0] for r in query(WORK, "SELECT id FROM memes WHERE json_extract(facts, '$.source.type') = 'drop'")}
        shown = [l.strip() for l in out.splitlines() if len(l.strip()) == 26]
        check("第 3 條 拖 5 張進視窗", after - before == 5 and set(shown[:5]) == new_ids,
              f"庫 {before} → {after} 張；圖牆前 5 張是拖進來的：{set(shown[:5]) == new_ids}")

    if want("paste"):
        fresh_work()
        src = OUT / "paste-src"
        subprocess.run([PY, str(ROOT / "tools" / "make_demo_library.py"), "--count", "1", "--out", str(src), "--seed", "77"], check=True, capture_output=True)
        png = next(src.glob("demo-*.png"))
        out = run(gui, "--screenshot", str(OUT / "m3-paste.png"), "--dump-visible", "--demo", "--library", str(WORK),
                  "--theme", "light", "--do", f"paste={png}")
        pasted = query(WORK, "SELECT id FROM memes WHERE json_extract(facts, '$.source.type') = 'clipboard'")
        shown = [l.strip() for l in out.splitlines() if len(l.strip()) == 26]
        check("第 4 條 Ctrl+V 收圖（位元組直接餵進同一條路）", len(pasted) == 1 and shown[:1] == [pasted[0][0]],
              f"剪貼簿來源的圖 {len(pasted)} 張；圖牆第一張是它：{shown[:1] == [p[0] for p in pasted]}")

    fails = [r for r in results if r.startswith("FAIL")]
    results.append(f"總結：{len(results)} 項，失敗 {len(fails)} 項")
    (OUT / "m3-checks.txt").write_text("\n".join(results) + "\n", encoding="utf-8")
    print(results[-1])
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
