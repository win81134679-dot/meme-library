"""量 OCR 對 demo 圖的命中率：跑完 `meme ocr --pending` 之後，拿 make_demo_library.py 的 manifest.json 對庫裡的 OCR 文字。

    <office venv>\\python.exe tools\\ocr_accuracy.py --manifest out\\demo\\manifest.json --library out\\m2-lib

唯讀打開 library.sqlite（不寫、不呼叫 meme.exe）。每張圖三種算法：
  整張命中：manifest 記的每個詞都在 OCR 文字裡（PLAN 的通過條件，>= 170／200）
  至少一個詞命中：任何一個詞出現就算
  詞命中率：所有詞的出現比例
比對前兩邊都轉小寫、全形轉半形、拿掉所有空白。
"""
from __future__ import annotations

import argparse
import json
import sqlite3
import sys
import unicodedata
from pathlib import Path


def fold(text: str) -> str:
    out = []
    for ch in unicodedata.normalize("NFKC", text).lower():
        if not ch.isspace():
            out.append(ch)
    return "".join(out)


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    ap = argparse.ArgumentParser()
    ap.add_argument("--manifest", type=Path, required=True)
    ap.add_argument("--library", type=Path, required=True)
    ap.add_argument("--show-misses", type=int, default=15)
    args = ap.parse_args()

    manifest = json.loads(args.manifest.read_text(encoding="utf-8"))
    by_file = {m["file"]: m for m in manifest["memes"]} if "memes" in manifest else {m["file"]: m for m in manifest["images"]}

    uri = f"file:{(args.library / 'library.sqlite').as_posix()}?mode=ro"
    db = sqlite3.connect(uri, uri=True)
    rows = db.execute("SELECT json_extract(facts, '$.source.path'), ocr FROM memes WHERE facts IS NOT NULL").fetchall()

    total = whole = any_word = words_total = words_hit = empty = missing = 0
    misses = []
    for path, ocr_json in rows:
        if path is None:
            continue
        name = Path(path).name
        spec = by_file.get(name)
        if spec is None:
            continue
        ocr = json.loads(ocr_json)
        if ocr["state"] == "not_run":
            missing += 1
            continue
        text = fold("\n".join(line["text"] for line in ocr.get("lines", [])))
        if ocr["state"] == "empty":
            empty += 1
        total += 1
        hits = [fold(w) in text for w in spec["words"]]
        words_total += len(hits)
        words_hit += sum(hits)
        whole += all(hits)
        any_word += any(hits)
        if not all(hits):
            misses.append((name, spec["lines"], spec["words"], text))

    print(f"圖數 {total}（OCR 還沒跑的 {missing}，跑了沒字的 {empty}）")
    print(f"整張命中（每個詞都出現）：{whole}／{total} = {100 * whole / max(total, 1):.1f}%")
    print(f"至少一個詞命中：{any_word}／{total} = {100 * any_word / max(total, 1):.1f}%")
    print(f"詞命中率：{words_hit}／{words_total} = {100 * words_hit / max(words_total, 1):.1f}%")
    for name, lines, words, text in misses[: args.show_misses]:
        print(f"  沒全中 {name}：寫的 {lines}；詞 {words}；辨識到 {text!r}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
